//! Interface da modificacao "Midia da Sala (Musica e Fontes de Video)" (`mod_midia_sala`).

use egui::{vec2, Align, Layout, RichText, Rounding, Stroke, Vec2};
use serde_json::Value;

use crate::app::GoLiveLiteApp;
use crate::net::protocol::format_duration_pt;
use crate::net::room_media::{
    canonical_url, external_watch_url, extrapolate_position_seconds, parse_video_source_url,
    spawn_import_spotify_playlist, ws_music_clear, ws_music_control_mode,
    ws_music_queue_add_tracks, ws_music_queue_add_url, ws_music_queue_move, ws_music_queue_play,
    ws_music_queue_remove, ws_music_queue_shuffle, ws_music_set_queue, ws_music_set_with_mode,
    ws_music_state, ws_video_source_add, ws_video_source_remove, ws_video_source_state,
};
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BG_TILE, BORDER_SUBTLE,
    EMERALD, EMERALD_BRIGHT, GOLD, INDIGO, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

fn sync_watch_url(base: &str, pos_s: u64) -> String {
    if pos_s == 0 {
        return base.to_string();
    }
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}t={pos_s}s")
}

pub struct RoomMediaModState {
    pub open: bool,
    pub music_url_input: String,
    pub music_title_input: String,
    pub music_control_mode: &'static str,
    pub spotify_url_input: String,
    pub spotify_busy: bool,
    pub video_url_input: String,
    pub video_control_mode: &'static str,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    pub import_tx: std::sync::mpsc::Sender<Result<Vec<Value>, String>>,
    pub import_rx: std::sync::mpsc::Receiver<Result<Vec<Value>, String>>,
}

impl RoomMediaModState {
    pub fn new() -> Self {
        let (import_tx, import_rx) = std::sync::mpsc::channel();
        Self {
            open: false,
            music_url_input: String::new(),
            music_title_input: String::new(),
            music_control_mode: "owner",
            spotify_url_input: String::new(),
            spotify_busy: false,
            video_url_input: String::new(),
            video_control_mode: "anyone",
            status_msg: None,
            error_msg: None,
            import_tx,
            import_rx,
        }
    }
}

/// Barra compacta de Musica Sincronizada acima do palco quando `app.room_music` estiver ativa.
pub fn render_music_bar(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) {
    if !app.has_modification(crate::config::MOD_MIDIA_SALA) {
        return;
    }

    // Arquivos locais em modo "music" (seu ou de outro participante) tambem aparecem na barra superior
    let local_music_slots = app
        .local_media
        .as_ref()
        .map(|m| {
            m.snapshots()
                .into_iter()
                .filter(|s| s.mode == "music")
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut local_cmds: Vec<(String, crate::media::local_media_player::LocalFileCommand)> = Vec::new();
    let mut stop_slots: Vec<String> = Vec::new();
    for s in &local_music_slots {
        if s.playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, EMERALD))
            .rounding(Rounding::same(9.0))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("♫").size(14.0).color(EMERALD_BRIGHT));
                    ui.label(RichText::new(&s.name).size(12.5).semibold().color(TEXT_PRIMARY));
                    ui.label(
                        RichText::new(format!(
                            "Arquivo local • {} • {} / {}",
                            if s.playing { "Tocando" } else { "Pausado" },
                            format_duration_pt(s.position_seconds as u64),
                            format_duration_pt(s.duration as u64),
                        ))
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        use crate::media::local_media_player::LocalFileCommand;
                        if ui.small_button("Parar").clicked() {
                            stop_slots.push(s.channel.clone());
                        }
                        if s.count > 1 {
                            if ui.small_button("⏭").clicked() {
                                local_cmds.push((s.channel.clone(), LocalFileCommand::Next));
                            }
                            if ui.small_button("⏮").clicked() {
                                local_cmds.push((s.channel.clone(), LocalFileCommand::Previous));
                            }
                        }
                        if ui.small_button("+10s").clicked() {
                            local_cmds.push((
                                s.channel.clone(),
                                LocalFileCommand::Seek(s.position_seconds + 10.0),
                            ));
                        }
                        if ui.small_button("-10s").clicked() {
                            local_cmds.push((
                                s.channel.clone(),
                                LocalFileCommand::Seek((s.position_seconds - 10.0).max(0.0)),
                            ));
                        }
                        let lbl = if s.playing { "Pausar" } else { "Tocar" };
                        if ui.small_button(lbl).clicked() {
                            local_cmds.push((s.channel.clone(), LocalFileCommand::TogglePlay));
                        }
                    });
                });
            });
    }
    for (ch, c) in local_cmds {
        app.control_local_media(&ch, c);
    }
    for ch in stop_slots {
        app.stop_local_media_slot(&ch);
    }

    // Musica remota em modo "music" enviada por arquivo local de outro peer
    let remote_music_files: Vec<(String, String, crate::net::protocol::SharedFile)> = app
        .peers
        .iter()
        .flat_map(|p| {
            p.files
                .iter()
                .filter(|f| f.mode == "music")
                .map(|f| (p.id.clone(), p.name.clone(), f.clone()))
        })
        .collect();
    let is_mgr = app.is_room_manager();
    let mut remote_file_cmds: Vec<(String, String, &'static str, Option<f64>)> = Vec::new();
    for (pid, pname, f) in &remote_music_files {
        let can_ctrl = is_mgr || f.control_mode == "anyone";
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, INDIGO))
            .rounding(Rounding::same(9.0))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("♫").size(14.0).color(INDIGO));
                    ui.label(RichText::new(&f.name).size(12.5).semibold().color(TEXT_PRIMARY));
                    ui.label(
                        RichText::new(format!(
                            "por {pname} • {} • {}",
                            if f.playing { "Tocando" } else { "Pausado" },
                            format_duration_pt(f.position_seconds as u64)
                        ))
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                    );
                    if can_ctrl {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if f.count > 1 {
                                if ui.small_button("⏭").clicked() {
                                    remote_file_cmds.push((pid.clone(), f.channel.clone(), "next", None));
                                }
                                if ui.small_button("⏮").clicked() {
                                    remote_file_cmds.push((pid.clone(), f.channel.clone(), "previous", None));
                                }
                            }
                            if ui.small_button("+10s").clicked() {
                                remote_file_cmds.push((
                                    pid.clone(),
                                    f.channel.clone(),
                                    "seek",
                                    Some(f.position_seconds + 10.0),
                                ));
                            }
                            if ui.small_button("-10s").clicked() {
                                remote_file_cmds.push((
                                    pid.clone(),
                                    f.channel.clone(),
                                    "seek",
                                    Some((f.position_seconds - 10.0).max(0.0)),
                                ));
                            }
                            let lbl = if f.playing { "Pausar" } else { "Tocar" };
                            if ui.small_button(lbl).clicked() {
                                remote_file_cmds.push((pid.clone(), f.channel.clone(), "toggle", None));
                            }
                        });
                    }
                });
            });
    }
    for (pid, ch, act, secs) in remote_file_cmds {
        app.send_remote_file_control(&pid, &ch, act, secs, None);
    }

    let Some(music) = app.room_music.clone() else {
        return;
    };
    if music.playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }

    let is_mgr = app.is_room_manager();
    let my_id = app
        .self_id
        .as_deref()
        .or_else(|| app.logged_account.as_ref().map(|a| a.id.as_str()));
    let is_owner = is_mgr || (my_id.is_some() && music.added_by_id.as_deref() == my_id);
    let mode = music.control_mode.as_deref().unwrap_or("owner");
    let can_transport = is_mgr || (app.room_permissions.music && (mode == "anyone" || is_owner));

    let pos = extrapolate_position_seconds(
        music.position_seconds,
        music.playing,
        music.playback_rate,
        music.updated_at,
        app.server_clock_offset_ms,
    );
    let thumb_tex = music.video_id.as_deref().and_then(|vid| {
        if music.kind == "youtube" || !vid.is_empty() {
            let url = format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg");
            app.resolve_and_load_image(&url, 64)
        } else {
            None
        }
    });

    let ordered_ids: Vec<String> = if !music.order.is_empty() {
        music.order.clone()
    } else {
        music.queue.iter().map(|t| t.id.clone()).collect()
    };
    let cur_track_pos = if music.queue_index < ordered_ids.len() {
        music.queue_index
    } else {
        0
    };

    let mut cmd: Option<Value> = None;
    let mut open_queue = false;

    egui::Frame::none()
        .fill(BG_ELEVATED)
        .stroke(Stroke::new(1.0, INDIGO))
        .rounding(Rounding::same(9.0))
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(tex) = thumb_tex {
                    ui.add(
                        egui::Image::new((tex, vec2(38.0, 22.0)))
                            .rounding(Rounding::same(4.0)),
                    );
                } else {
                    ui.label(RichText::new("♫").size(14.0).color(INDIGO));
                }
                let title = music
                    .title
                    .as_deref()
                    .unwrap_or("Música sincronizada");
                ui.label(RichText::new(title).size(12.5).semibold().color(TEXT_PRIMARY));
                let by = music
                    .added_by_name
                    .as_deref()
                    .map(|n| format!(" • por {n}"))
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "{} • {}{}",
                        if music.playing { "Tocando" } else { "Pausado" },
                        format_duration_pt(pos as u64),
                        by
                    ))
                    .size(11.5)
                    .color(TEXT_SECONDARY),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // A fila (`MusicQueuePanel` do site) e as fontes de video ativas.
                    if ui.small_button("Fila").on_hover_text("Fila da sala").clicked() {
                        open_queue = true;
                    }
                    if can_transport && ui.small_button("Parar").clicked() {
                        cmd = Some(ws_music_clear());
                    }
                    if let Some(ref vid) = music.video_id {
                        if ui.small_button("Ouvir sincronizado").clicked() {
                            let url = sync_watch_url(&external_watch_url(&music.kind, vid), pos as u64);
                            crate::ui::external_link::request(&url);
                        }
                    }
                    if can_transport && ordered_ids.len() > 1 {
                        if ui.small_button("⏭").clicked() {
                            let next_i = (cur_track_pos + 1) % ordered_ids.len();
                            cmd = Some(ws_music_queue_play(&music.id, &ordered_ids[next_i]));
                        }
                        if ui.small_button("⏮").clicked() {
                            let prev_i = if cur_track_pos == 0 {
                                ordered_ids.len() - 1
                            } else {
                                cur_track_pos - 1
                            };
                            cmd = Some(ws_music_queue_play(&music.id, &ordered_ids[prev_i]));
                        }
                        let shuf_lbl = if music.shuffle { "🔀 On" } else { "🔀" };
                        if ui.small_button(shuf_lbl).clicked() {
                            cmd = Some(ws_music_queue_shuffle(!music.shuffle));
                        }
                    }
                    if can_transport && ui.small_button("+10s").clicked() {
                        cmd = Some(ws_music_state(&music.id, music.playing, pos + 10.0, 1.0));
                    }
                    if can_transport && ui.small_button("-10s").clicked() {
                        cmd = Some(ws_music_state(&music.id, music.playing, (pos - 10.0).max(0.0), 1.0));
                    }
                    if can_transport {
                        let lbl = if music.playing { "Pausar" } else { "Tocar" };
                        if ui.small_button(lbl).clicked() {
                            cmd = Some(ws_music_state(&music.id, !music.playing, pos, 1.0));
                        }
                    }
                });
            });
        });

    if let Some(v) = cmd {
        app.send_ws_json(v);
    }
    if open_queue {
        let rm = app.room_media_mod.get_or_insert_with(|| Box::new(RoomMediaModState::new()));
        rm.open = !rm.open;
    }
}

pub fn render_room_media_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_MIDIA_SALA) {
        return;
    }
    let is_open = app.room_media_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let in_room = app.current_room.is_some();
    let is_mgr = app.is_room_manager();
    let can_music = is_mgr || app.room_permissions.music;
    let can_video = is_mgr || app.room_permissions.video_source;
    let auth_token = app
        .config
        .account_token
        .clone()
        .or_else(|| app.config.guest_token.clone());
    let my_id = app
        .self_id
        .as_deref()
        .or_else(|| app.logged_account.as_ref().map(|a| a.id.as_str()))
        .map(str::to_string);
    let current_music = app.room_music.clone();
    let video_sources = app.video_sources.clone();
    let clock_offset = app.server_clock_offset_ms;
    let local_file_snaps = app
        .local_media
        .as_ref()
        .map(|m| m.snapshots())
        .unwrap_or_default();
    let remote_files: Vec<(String, String, crate::net::protocol::SharedFile)> = app
        .peers
        .iter()
        .flat_map(|p| {
            p.files
                .iter()
                .map(|f| (p.id.clone(), p.name.clone(), f.clone()))
        })
        .collect();
    let mut modal_local_cmds: Vec<(String, crate::media::local_media_player::LocalFileCommand)> = Vec::new();
    let mut modal_stop_slots: Vec<String> = Vec::new();
    let mut modal_remote_cmds: Vec<(String, String, &'static str, Option<f64>)> = Vec::new();

    // Pre-carrega miniaturas das fontes de video antes do borrow mutavel de room_media_mod.
    let vsrc_thumbs: Vec<Option<egui::TextureId>> = video_sources
        .iter()
        .map(|src| {
            if src.kind == "youtube" && !src.video_id.is_empty() {
                let url = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", src.video_id);
                app.resolve_and_load_image(&url, 64)
            } else {
                None
            }
        })
        .collect();

    let mut open = true;
    let mut close_modal = false;
    let mut cmds: Vec<Value> = Vec::new();
    let mut pending_embed: Option<crate::ui::embed_player::PendingEmbedWatch> = None;

    centered_movable_window(
        "Música e vídeos da sala",
        "golive_room_media_modal",
        ctx,
        Vec2::new(600.0, 540.0),
    )
    .open(&mut open)
    .resizable(true)
    .default_size(Vec2::new(600.0, 540.0))
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(14.0)),
    )
    .show(ctx, |ui| {
        let Some(ref mut st) = app.room_media_mod else {
            return;
        };

        while let Ok(res) = st.import_rx.try_recv() {
            st.spotify_busy = false;
            match res {
                Ok(tracks) => {
                    let count = tracks.len();
                    st.status_msg = Some(format!("{count} faixas importadas do Spotify!"));
                    st.error_msg = None;
                    if current_music.is_some() {
                        cmds.push(ws_music_queue_add_tracks(tracks));
                    } else {
                        cmds.push(ws_music_set_queue(tracks, st.music_control_mode));
                    }
                }
                Err(e) => {
                    st.error_msg = Some(e);
                }
            }
        }

        ui.spacing_mut().item_spacing.y = 8.0;

        if !in_room {
            ui.label(
                RichText::new("Entre em uma sala para controlar música e fontes de vídeo.")
                    .size(12.5)
                    .color(GOLD),
            );
            return;
        }
        if let Some(ref err) = st.error_msg {
            ui.label(RichText::new(err).size(11.5).color(RED));
        } else if let Some(ref ok) = st.status_msg {
            ui.label(RichText::new(ok).size(11.5).color(EMERALD_BRIGHT));
        }

        let is_music_owner = is_mgr
            || current_music.as_ref().is_some_and(|m| {
                my_id.as_deref().is_some() && m.added_by_id.as_deref() == my_id.as_deref()
            });
        let active_mode = current_music
            .as_ref()
            .and_then(|m| m.control_mode.as_deref())
            .unwrap_or(st.music_control_mode);
        let can_add_queue = can_music
            && (current_music.is_none() || active_mode != "owner" || is_music_owner);

        // Secao 1: Musica sincronizada & fila no servidor
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Música Sincronizada (YouTube / Fila da Sala)")
                        .size(13.0)
                        .semibold()
                        .color(TEXT_PRIMARY),
                );
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Controle:").size(11.5).color(TEXT_SECONDARY));
                    for (mode, lbl) in [
                        ("owner", "Só dono"),
                        ("add", "Adicionar à fila"),
                        ("anyone", "Todos controlam"),
                    ] {
                        let selected = active_mode == mode;
                        let can_switch = current_music.is_none() || is_music_owner;
                        if ui
                            .add_enabled(can_switch, egui::SelectableLabel::new(selected, lbl))
                            .clicked()
                        {
                            st.music_control_mode = mode;
                            if current_music.is_some() && is_music_owner {
                                cmds.push(ws_music_control_mode(mode));
                            }
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut st.music_url_input)
                            .desired_width(250.0)
                            .hint_text("Link do YouTube..."),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.music_title_input)
                            .desired_width(150.0)
                            .hint_text("Título (opcional)"),
                    );
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(can_music, egui::Button::new("Tocar agora").fill(EMERALD))
                        .clicked()
                    {
                        match parse_video_source_url(&st.music_url_input) {
                            Some(parsed) => {
                                let title = if st.music_title_input.trim().is_empty() {
                                    None
                                } else {
                                    Some(st.music_title_input.trim().to_string())
                                };
                                cmds.push(ws_music_set_with_mode(
                                    &parsed,
                                    title,
                                    st.music_control_mode,
                                ));
                                st.music_url_input.clear();
                                st.music_title_input.clear();
                                st.error_msg = None;
                            }
                            None => st.error_msg = Some("Link de YouTube inválido.".to_string()),
                        }
                    }
                    if ui
                        .add_enabled(can_add_queue, egui::Button::new("Adicionar à fila"))
                        .clicked()
                    {
                        match parse_video_source_url(&st.music_url_input) {
                            Some(parsed) => {
                                let title_opt = if st.music_title_input.trim().is_empty() {
                                    None
                                } else {
                                    Some(st.music_title_input.trim().to_string())
                                };
                                if current_music.is_some() {
                                    cmds.push(ws_music_queue_add_url(
                                        &canonical_url(&parsed),
                                        title_opt.as_deref(),
                                    ));
                                } else {
                                    cmds.push(ws_music_set_with_mode(
                                        &parsed,
                                        title_opt,
                                        st.music_control_mode,
                                    ));
                                }
                                st.music_url_input.clear();
                                st.music_title_input.clear();
                                st.error_msg = None;
                            }
                            None => st.error_msg = Some("Link inválido para a fila.".to_string()),
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut st.spotify_url_input)
                            .desired_width(290.0)
                            .hint_text("Link de playlist do Spotify..."),
                    );
                    let import_lbl = if st.spotify_busy {
                        "Importando..."
                    } else {
                        "Importar Spotify"
                    };
                    if ui
                        .add_enabled(
                            can_add_queue && !st.spotify_busy && !st.spotify_url_input.trim().is_empty(),
                            egui::Button::new(import_lbl),
                        )
                        .clicked()
                    {
                        st.spotify_busy = true;
                        st.error_msg = None;
                        spawn_import_spotify_playlist(
                            st.spotify_url_input.clone(),
                            auth_token.clone(),
                            st.import_tx.clone(),
                            ctx.clone(),
                        );
                        st.spotify_url_input.clear();
                    }
                });

                if let Some(ref music) = current_music {
                    if !music.queue.is_empty() {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Fila da sala ({})", music.queue.len()))
                                    .size(11.5)
                                    .semibold()
                                    .color(TEXT_SECONDARY),
                            );
                            if is_music_owner || active_mode == "anyone" {
                                let shuf = if music.shuffle {
                                    "Aleatório: Ligado"
                                } else {
                                    "Aleatório: Desligado"
                                };
                                if ui.small_button(shuf).clicked() {
                                    cmds.push(ws_music_queue_shuffle(!music.shuffle));
                                }
                            }
                        });
                        let order_ids: Vec<String> = if !music.order.is_empty() {
                            music.order.clone()
                        } else {
                            music.queue.iter().map(|t| t.id.clone()).collect()
                        };
                        let total = order_ids.len();
                        egui::ScrollArea::vertical()
                            .id_salt("room_music_queue_scroll")
                            .max_height(130.0)
                            .show(ui, |ui| {
                                for (idx, tid) in order_ids.iter().enumerate() {
                                    let Some(track) = music.queue.iter().find(|t| &t.id == tid) else {
                                        continue;
                                    };
                                    let is_cur = idx == music.queue_index;
                                    ui.horizontal(|ui| {
                                        let name = track
                                            .title
                                            .as_deref()
                                            .unwrap_or(track.video_id.as_str());
                                        let prefix = if is_cur { "▶" } else { "•" };
                                        ui.label(
                                            RichText::new(format!("{prefix} {}. {name}", idx + 1))
                                                .size(11.5)
                                                .color(if is_cur {
                                                    EMERALD_BRIGHT
                                                } else {
                                                    TEXT_SECONDARY
                                                }),
                                        );
                                        if let Some(ref by) = track.added_by_name {
                                            ui.label(
                                                RichText::new(format!("({by})"))
                                                    .size(10.5)
                                                    .color(TEXT_MUTED),
                                            );
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let can_edit_item = is_music_owner
                                                || active_mode == "anyone"
                                                || (my_id.as_deref().is_some()
                                                    && track.added_by_id.as_deref() == my_id.as_deref());
                                            if can_edit_item && ui.small_button("×").clicked() {
                                                cmds.push(ws_music_queue_remove(&track.id));
                                            }
                                            if can_edit_item && idx + 1 < total && ui.small_button("↓").clicked() {
                                                cmds.push(ws_music_queue_move(&track.id, idx + 1));
                                            }
                                            if can_edit_item && idx > 0 && ui.small_button("↑").clicked() {
                                                cmds.push(ws_music_queue_move(&track.id, idx - 1));
                                            }
                                            if (is_music_owner || active_mode == "anyone")
                                                && ui.small_button("Tocar").clicked()
                                            {
                                                cmds.push(ws_music_queue_play(&music.id, &track.id));
                                            }
                                        });
                                    });
                                }
                            });
                    }
                }
            });

        // Secao 2: Fontes de Video na Sala
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Fontes de Vídeo (YouTube, Twitch, Kick)")
                        .size(13.0)
                        .semibold()
                        .color(TEXT_PRIMARY),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut st.video_url_input)
                            .desired_width(300.0)
                            .hint_text("Cole link YouTube, Twitch ou Kick..."),
                    );
                    for (mode, lbl) in [("anyone", "Todos"), ("owner", "Só quem adicionou")] {
                        if ui
                            .selectable_label(st.video_control_mode == mode, lbl)
                            .clicked()
                        {
                            st.video_control_mode = mode;
                        }
                    }
                });
                if ui
                    .add_enabled(
                        can_video,
                        egui::Button::new("Adicionar fonte de vídeo").fill(EMERALD),
                    )
                    .clicked()
                {
                    match parse_video_source_url(&st.video_url_input) {
                        Some(parsed) => {
                            cmds.push(ws_video_source_add(&parsed, st.video_control_mode));
                            st.video_url_input.clear();
                            st.error_msg = None;
                        }
                        None => {
                            st.error_msg =
                                Some("Link inválido. Use YouTube, Twitch ou Kick.".to_string())
                        }
                    }
                }
            });

        ui.label(
            RichText::new(format!("Fontes ativas na sala ({}):", video_sources.len()))
                .size(12.5)
                .semibold()
                .color(TEXT_PRIMARY),
        );
        egui::ScrollArea::vertical()
            .id_salt("room_vsrc_scroll")
            .show(ui, |ui| {
                for (idx, src) in video_sources.iter().enumerate() {
                    let pos = extrapolate_position_seconds(
                        src.position_seconds,
                        src.playing,
                        src.playback_rate,
                        src.updated_at,
                        clock_offset,
                    );
                    egui::Frame::none()
                        .fill(BG_TILE)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(Some(tex)) = vsrc_thumbs.get(idx).copied() {
                                    ui.add(
                                        egui::Image::new((tex, vec2(48.0, 28.0)))
                                            .rounding(Rounding::same(4.0)),
                                    );
                                }
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "[{}] {}",
                                            src.kind.to_uppercase(),
                                            src.video_id
                                        ))
                                        .size(12.5)
                                        .semibold()
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "Por {} • {} • {}",
                                            src.added_by_name,
                                            if src.playing {
                                                "Reproduzindo"
                                            } else {
                                                "Pausado"
                                            },
                                            format_duration_pt(pos as u64)
                                        ))
                                        .size(11.0)
                                        .color(EMERALD_BRIGHT),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if can_video && ui.small_button("Remover").clicked() {
                                        cmds.push(ws_video_source_remove(&src.id));
                                    }
                                    if ui.small_button("Abrir embed").clicked() {
                                        let is_owner = my_id
                                            .as_deref()
                                            .is_some_and(|id| id == src.added_by_id);
                                        let can_ctrl = src.control_mode == "anyone" || is_mgr || is_owner;
                                        pending_embed = Some(crate::ui::embed_player::PendingEmbedWatch {
                                            source_id: src.id.clone(),
                                            title: format!(
                                                "[{}] {}",
                                                src.kind.to_uppercase(),
                                                src.video_id
                                            ),
                                            kind: src.kind.clone(),
                                            video_id: src.video_id.clone(),
                                            playlist_id: src.playlist_id.clone(),
                                            position_secs: src.position_seconds,
                                            playing: src.playing,
                                            playback_rate: src.playback_rate,
                                            playlist_index: src.playlist_index,
                                            updated_at_ms: src.updated_at,
                                            can_control: can_ctrl,
                                            is_sole_controller: is_owner && src.control_mode != "anyone",
                                            volume: 1.0,
                                            muted: false,
                                        });
                                        close_modal = true;
                                    }
                                    if can_video {
                                        if ui.small_button("+15s").clicked() {
                                            cmds.push(ws_video_source_state(
                                                &src.id,
                                                src.playing,
                                                pos + 15.0,
                                                1.0,
                                            ));
                                        }
                                        let lbl = if src.playing { "Pausar" } else { "Play" };
                                        if ui.small_button(lbl).clicked() {
                                            cmds.push(ws_video_source_state(
                                                &src.id,
                                                !src.playing,
                                                pos,
                                                1.0,
                                            ));
                                        }
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            });

        if !local_file_snaps.is_empty() || !remote_files.is_empty() {
            ui.separator();
            ui.label(
                RichText::new("Arquivos locais em reprodução (file1..file3)")
                    .size(13.0)
                    .semibold()
                    .color(TEXT_PRIMARY),
            );
            for s in &local_file_snaps {
                egui::Frame::none()
                    .fill(BG_TILE)
                    .stroke(Stroke::new(1.0_f32, EMERALD))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(format!("[{}] {}", s.channel.to_uppercase(), s.name)).size(12.0).semibold().color(TEXT_PRIMARY));
                                ui.label(
                                    RichText::new(format!(
                                        "{} • {} / {} ({}/{})",
                                        if s.playing { "Tocando" } else { "Pausado" },
                                        format_duration_pt(s.position_seconds as u64),
                                        format_duration_pt(s.duration as u64),
                                        s.index + 1,
                                        s.count.max(1)
                                    ))
                                    .size(11.0)
                                    .color(EMERALD_BRIGHT),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                use crate::media::local_media_player::LocalFileCommand;
                                if ui.small_button("Parar").clicked() {
                                    modal_stop_slots.push(s.channel.clone());
                                }
                                if s.count > 1 {
                                    if ui.small_button("⏭").clicked() {
                                        modal_local_cmds.push((s.channel.clone(), LocalFileCommand::Next));
                                    }
                                    if ui.small_button("⏮").clicked() {
                                        modal_local_cmds.push((s.channel.clone(), LocalFileCommand::Previous));
                                    }
                                }
                                if ui.small_button("+10s").clicked() {
                                    modal_local_cmds.push((s.channel.clone(), LocalFileCommand::Seek(s.position_seconds + 10.0)));
                                }
                                if ui.small_button("-10s").clicked() {
                                    modal_local_cmds.push((s.channel.clone(), LocalFileCommand::Seek((s.position_seconds - 10.0).max(0.0))));
                                }
                                if ui.small_button(if s.playing { "Pausar" } else { "Tocar" }).clicked() {
                                    modal_local_cmds.push((s.channel.clone(), LocalFileCommand::TogglePlay));
                                }
                            });
                        });
                    });
            }
            for (pid, pname, f) in &remote_files {
                let can_ctrl = is_mgr || f.control_mode == "anyone";
                egui::Frame::none()
                    .fill(BG_TILE)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(format!("[{}] {}", pname, f.name)).size(12.0).semibold().color(TEXT_PRIMARY));
                                ui.label(
                                    RichText::new(format!(
                                        "{} • {}",
                                        if f.playing { "Tocando" } else { "Pausado" },
                                        format_duration_pt(f.position_seconds as u64)
                                    ))
                                    .size(11.0)
                                    .color(TEXT_SECONDARY),
                                );
                            });
                            if can_ctrl {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if f.count > 1 {
                                        if ui.small_button("⏭").clicked() {
                                            modal_remote_cmds.push((pid.clone(), f.channel.clone(), "next", None));
                                        }
                                        if ui.small_button("⏮").clicked() {
                                            modal_remote_cmds.push((pid.clone(), f.channel.clone(), "previous", None));
                                        }
                                    }
                                    if ui.small_button("+10s").clicked() {
                                        modal_remote_cmds.push((pid.clone(), f.channel.clone(), "seek", Some(f.position_seconds + 10.0)));
                                    }
                                    if ui.small_button(if f.playing { "Pausar" } else { "Tocar" }).clicked() {
                                        modal_remote_cmds.push((pid.clone(), f.channel.clone(), "toggle", None));
                                    }
                                });
                            }
                        });
                    });
            }
        }
    });

    if let Some(req) = pending_embed {
        app.pending_embed_watch = Some(req);
    }
    if let Some(ref mut st) = app.room_media_mod {
        if !open || close_modal {
            st.open = false;
        }
    }
    for v in cmds {
        app.send_ws_json(v);
    }
    for (ch, c) in modal_local_cmds {
        app.control_local_media(&ch, c);
    }
    for ch in modal_stop_slots {
        app.stop_local_media_slot(&ch);
    }
    for (pid, ch, act, secs) in modal_remote_cmds {
        app.send_remote_file_control(&pid, &ch, act, secs, None);
    }
}
