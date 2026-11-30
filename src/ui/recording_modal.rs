//! Interface da modificacao "Gravacao e Clipes" (`mod_gravacao`).

use egui::{vec2, Align, Color32, Layout, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::media::recorder::recordings_dir;
use crate::net::protocol::{format_duration_pt, open_local_file};
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BG_TILE, BORDER_SUBTLE,
    EMERALD, EMERALD_BRIGHT, GOLD, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub fn render_recording_banner(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) {
    if !app.has_modification(crate::config::MOD_GRAVACAO) {
        return;
    }
    let (is_rec, dur, recorders) = match app.recording_mod {
        Some(ref st) => (
            st.is_recording(),
            st.active_duration_secs(),
            st.active_recorders.clone(),
        ),
        None => return,
    };
    if !is_rec && recorders.is_empty() {
        return;
    }

    egui::Frame::none()
        .fill(Color32::from_rgb(65, 22, 26))
        .stroke(Stroke::new(1.0, RED))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(10.0, 5.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if is_rec {
                    ui.label(
                        RichText::new(format!("● Gravando ({})", format_duration_pt(dur)))
                            .size(12.0)
                            .semibold()
                            .color(Color32::WHITE),
                    );
                }
                for r in &recorders {
                    ui.label(
                        RichText::new(format!(
                            "🔴 {} está gravando sua transmissão ({})",
                            r.name, r.channel
                        ))
                        .size(12.0)
                        .semibold()
                        .color(Color32::WHITE),
                    );
                }
            });
        });
}

pub fn render_recording_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_GRAVACAO) {
        return;
    }
    let is_open = app.recording_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let in_room = app.current_room.is_some();
    let is_mgr = app.is_room_manager();
    let allowed_rec = !app.room_capture_protected && (is_mgr || app.room_permissions.recording);
    let allowed_clips = !app.room_capture_protected && (is_mgr || app.room_permissions.clips);
    let protected = app.room_capture_protected;
    let clip_watermark = !app.has_feature("clip_no_watermark");
    let video_tiles: Vec<crate::app::MediaTileEntry> = app
        .collect_media_tiles()
        .into_iter()
        .filter(|t| t.tool_id.is_none() && !t.is_stopped_by_us)
        .collect();
    let peers: Vec<(String, String)> = app
        .peers
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();

    let mut open = true;
    let mut toggle_record = false;
    let mut save_clip_secs: Option<usize> = None;
    let mut trim_save: Option<(f32, f32)> = None;
    let mut discard_idx: Option<usize> = None;
    let mut ws_notices = Vec::new();

    centered_movable_window("Gravação e Clipes", "golive_recording_modal", ctx, Vec2::new(490.0, 450.0))
        .open(&mut open)
        .resizable(true)
        .default_size(Vec2::new(490.0, 450.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(14.0))
                .inner_margin(egui::Margin::same(14.0)),
        )
        .show(ctx, |ui| {
            let Some(ref mut st) = app.recording_mod else {
                return;
            };
            st.set_watermark_clips(clip_watermark);
            if let Some((first_j, last_j, dur)) = st.preview_pending.take() {
                if let Some(bytes) = first_j {
                    if let Ok((w, h, rgba)) =
                        crate::media::image_decode::decode_image_to_rgba(&bytes, 160, 90)
                    {
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba,
                        );
                        st.preview_first_tex = Some(ctx.load_texture(
                            "clip_prev_first",
                            img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                if let Some(bytes) = last_j {
                    if let Ok((w, h, rgba)) =
                        crate::media::image_decode::decode_image_to_rgba(&bytes, 160, 90)
                    {
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba,
                        );
                        st.preview_last_tex = Some(ctx.load_texture(
                            "clip_prev_last",
                            img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                st.preview_duration = dur.max(0.5);
                if st.trim_end_s <= 0.1 || st.trim_end_s > dur {
                    st.trim_end_s = dur.max(0.5);
                }
                st.trim_start_s = st.trim_start_s.clamp(0.0, (st.trim_end_s - 0.5).max(0.0));
            }
            ui.spacing_mut().item_spacing.y = 8.0;

            if protected {
                ui.label(
                    RichText::new("Sala com proteção anti-captura: gravação e clipes desativados.")
                        .size(12.0)
                        .color(GOLD),
                );
            } else if !in_room {
                ui.label(
                    RichText::new("Entre em uma sala para gravar chamadas ou transmissões.")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            }

            if let Some(ref err) = st.error_msg {
                ui.label(RichText::new(err).size(11.5).color(RED));
            } else if let Some(ref msg) = st.status_msg {
                ui.label(RichText::new(msg).size(11.5).color(EMERALD_BRIGHT));
            }

            ui.label(
                RichText::new("Alvo da gravação (MP4 de vídeo ou áudio da chamada):")
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
            egui::ComboBox::from_id_salt("rec_target_combo")
                .selected_text(&st.selected_target_label)
                .show_ui(ui, |ui| {
                    let is_call_audio =
                        st.selected_target_peer.is_none() && st.selected_channel == "audio";
                    if ui
                        .selectable_label(is_call_audio, "Áudio geral da chamada (.wav)")
                        .clicked()
                    {
                        st.selected_target_peer = None;
                        st.selected_target_label = "Áudio geral da chamada (.wav)".to_string();
                        st.selected_channel = "audio".to_string();
                    }
                    for mt in &video_tiles {
                        let ch = mt.channel.as_deref().unwrap_or("screen");
                        let sel = st.selected_target_peer == mt.peer_id
                            && st.selected_channel == ch;
                        let item_lbl = format!("Vídeo MP4 • {} ({})", mt.title, mt.badge);
                        if ui.selectable_label(sel, &item_lbl).clicked() {
                            st.selected_target_peer = mt.peer_id.clone();
                            st.selected_target_label = item_lbl;
                            st.selected_channel = ch.to_string();
                            st.clip_tile_id = Some(mt.tile_id.clone());
                        }
                    }
                    for (pid, pname) in &peers {
                        let already_listed =
                            video_tiles.iter().any(|mt| mt.peer_id.as_deref() == Some(pid.as_str()));
                        if already_listed {
                            continue;
                        }
                        let sel = st.selected_target_peer.as_deref() == Some(pid.as_str())
                            && st.selected_channel == "screen";
                        if ui
                            .selectable_label(sel, format!("Áudio de {pname} (.wav)"))
                            .clicked()
                        {
                            st.selected_target_peer = Some(pid.clone());
                            st.selected_target_label = format!("Áudio de {pname} (.wav)");
                            st.selected_channel = "screen".to_string();
                        }
                    }
                });

            ui.checkbox(
                &mut st.include_my_mic,
                "Incluir meu microfone na gravação e nos clipes",
            );

            ui.horizontal(|ui| {
                let rec_active = st.is_recording();
                let btn = if rec_active {
                    egui::Button::new(format!(
                        "Parar gravação ({})",
                        format_duration_pt(st.active_duration_secs())
                    ))
                    .fill(RED)
                } else {
                    egui::Button::new("Iniciar gravação").fill(EMERALD)
                };
                if ui.add_enabled(in_room && allowed_rec, btn).clicked() {
                    toggle_record = true;
                }
                if ui.button("Abrir pasta Vídeos").clicked() {
                    let dir = recordings_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = open_local_file(&dir);
                }
            });

            if st.is_recording() || (in_room && app.config.clips_buffer_enabled && allowed_clips) {
                let level = st.peak_level_ratio();
                let bytes_kb = st.active_written_bytes() / 1024;
                ui.horizontal(|ui| {
                    if st.is_recording() {
                        ui.label(
                            RichText::new(format!("● {} KB gravados", bytes_kb))
                                .size(11.0)
                                .color(EMERALD_BRIGHT),
                        );
                    }
                    let (bar_r, _) = ui.allocate_exact_size(vec2(140.0, 8.0), Sense::hover());
                    ui.painter().rect_filled(bar_r, Rounding::same(4.0), BG_ELEVATED);
                    let fill_r = egui::Rect::from_min_size(
                        bar_r.min,
                        vec2((bar_r.width() * level).max(2.0), bar_r.height()),
                    );
                    ui.painter().rect_filled(fill_r, Rounding::same(4.0), EMERALD);
                });
            }

            ui.separator();

            if ui
                .checkbox(
                    &mut app.config.clips_buffer_enabled,
                    "Buffer de clipes instantâneos em RAM (últimos 30s — 0 MB se desligado)",
                )
                .changed()
            {
                app.config.save();
            }

            let buf_secs = st.clip_buffer_secs();
            let can_clip = in_room
                && allowed_clips
                && app.config.clips_buffer_enabled
                && buf_secs >= 0.5;
            if app.config.clips_buffer_enabled {
                ui.label(
                    RichText::new(format!("Buffer em memória: {:.1}s / 30.0s", buf_secs))
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
                let wm_hint = if clip_watermark {
                    "Marca d'água 'GO LIVE - LITE' ativa nos clipes (sem marca d'água no Pro Max+)"
                } else {
                    "Clipes sem marca d'água ativos"
                };
                ui.label(RichText::new(wm_hint).size(10.5).color(TEXT_MUTED));
            }

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_clip, egui::Button::new("Salvar Clipe (15s)"))
                    .clicked()
                {
                    save_clip_secs = Some(15);
                }
                if ui
                    .add_enabled(can_clip, egui::Button::new("Salvar Clipe (30s)").fill(EMERALD))
                    .clicked()
                {
                    save_clip_secs = Some(30);
                }
            });

            if app.config.clips_buffer_enabled {
                egui::Frame::none()
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Revisão e Corte Rápido do Clipe")
                                    .size(12.0)
                                    .semibold()
                                    .color(TEXT_PRIMARY),
                            );
                            if ui
                                .add_enabled(can_clip, egui::Button::new("Atualizar prévia do buffer"))
                                .clicked()
                            {
                                st.request_clip_preview();
                                ctx.request_repaint_after(std::time::Duration::from_millis(120));
                            }
                        });
                        if st.preview_first_tex.is_some() || st.preview_last_tex.is_some() {
                            ui.horizontal(|ui| {
                                if let Some(ref tex) = st.preview_first_tex {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Início").size(10.5).color(TEXT_MUTED));
                                        ui.add(
                                            egui::Image::new((tex.id(), vec2(140.0, 78.0)))
                                                .rounding(Rounding::same(6.0)),
                                        );
                                    });
                                }
                                if let Some(ref tex) = st.preview_last_tex {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Fim").size(10.5).color(TEXT_MUTED));
                                        ui.add(
                                            egui::Image::new((tex.id(), vec2(140.0, 78.0)))
                                                .rounding(Rounding::same(6.0)),
                                        );
                                    });
                                }
                            });
                        }
                        let max_dur = st.preview_duration.max(buf_secs).max(0.5);
                        if st.trim_end_s > max_dur || st.trim_end_s <= 0.1 {
                            st.trim_end_s = max_dur;
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Início (s):").size(11.0).color(TEXT_SECONDARY));
                            ui.add(egui::Slider::new(&mut st.trim_start_s, 0.0..=max_dur).max_decimals(1));
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Fim (s):").size(11.0).color(TEXT_SECONDARY));
                            ui.add(egui::Slider::new(&mut st.trim_end_s, 0.0..=max_dur).max_decimals(1));
                        });
                        if st.trim_end_s < (st.trim_start_s + 0.5).min(max_dur) {
                            st.trim_end_s = (st.trim_start_s + 0.5).min(max_dur);
                        }
                        let can_trim = can_clip && st.trim_end_s > st.trim_start_s + 0.2;
                        if ui
                            .add_enabled(can_trim, egui::Button::new("Salvar trecho cortado"))
                            .clicked()
                        {
                            trim_save = Some((st.trim_start_s, st.trim_end_s));
                        }
                    });
            }

            ui.separator();
            ui.label(
                RichText::new("Arquivos gravados nesta sessão:")
                    .size(12.5)
                    .semibold()
                    .color(TEXT_PRIMARY),
            );
            egui::ScrollArea::vertical()
                .id_salt("rec_saved_scroll")
                .show(ui, |ui| {
                    if st.saved.is_empty() {
                        ui.label(
                            RichText::new("Nenhuma gravação salva ainda.")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    }
                    for (idx, item) in st.saved.iter().enumerate() {
                        egui::Frame::none()
                            .fill(BG_TILE)
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(&item.label)
                                                .size(12.5)
                                                .semibold()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{:.1}s • {} KB • {}",
                                                item.duration_secs,
                                                item.bytes / 1024,
                                                item.path
                                                    .file_name()
                                                    .and_then(|s| s.to_str())
                                                    .unwrap_or("")
                                            ))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Descartar").clicked() {
                                            discard_idx = Some(idx);
                                        }
                                        if ui.small_button("Abrir").clicked() {
                                            let _ = open_local_file(&item.path);
                                        }
                                    });
                                });
                            });
                        ui.add_space(3.0);
                    }
                });
        });

    if let Some(ref mut st) = app.recording_mod {
        if !open {
            st.open = false;
        }
        if st.open && (st.is_recording() || (in_room && app.config.clips_buffer_enabled && allowed_clips)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if toggle_record {
            if st.is_recording() {
                if let Some(msg) = st.stop() {
                    ws_notices.push(msg);
                }
            } else {
                let lbl = st.selected_target_label.clone();
                let peer = st.selected_target_peer.clone();
                let ch = st.selected_channel.clone();
                let matched_tile = if ch != "audio" {
                    video_tiles.iter().find(|mt| {
                        mt.peer_id == peer && mt.channel.as_deref() == Some(ch.as_str())
                    })
                } else {
                    None
                };
                if let Some(mt) = matched_tile {
                    if let Some(msg) = st.start_tile_recording(
                        mt.tile_id.clone(),
                        mt.title.clone(),
                        mt.peer_id.clone(),
                        ch,
                        protected,
                        allowed_rec,
                    ) {
                        ws_notices.push(msg);
                    }
                } else if let Some(msg) = st.start(lbl, peer, ch, protected, allowed_rec) {
                    ws_notices.push(msg);
                }
            }
        }
        if let Some(secs) = save_clip_secs {
            st.save_instant_clip_secs(secs, allowed_clips, protected);
        }
        if let Some((s0, s1)) = trim_save {
            st.save_instant_clip_range(s0, s1, allowed_clips, protected);
        }
        if let Some(idx) = discard_idx {
            if idx < st.saved.len() {
                let removed = st.saved.remove(idx);
                let _ = std::fs::remove_file(&removed.path);
                st.status_msg = Some("Arquivo descartado.".to_string());
            }
        }
    }

    for msg in ws_notices {
        app.send_ws_json(msg);
    }
}
