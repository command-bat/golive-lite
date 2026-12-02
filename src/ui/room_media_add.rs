//! Popups "Adicionar vídeo, playlist ou live" (`AddVideoSourceModal.tsx`) e "Colocar música na
//! sala" (`AddMusicSourceModal.tsx`) do site, abertos pelos botoes da barra da chamada
//! (modificacao `midia_sala`). O estado so existe enquanto um deles esta aberto.
//! "Arquivo"/"Do computador" do site nao entram: o Lite nao transmite arquivos locais.

use egui::{pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, RichText, Rounding, Sense, Stroke, Vec2};
use serde_json::Value;

use crate::app::GoLiveLiteApp;
use crate::net::room_media::{
    parse_video_source_url, spawn_import_spotify_playlist, ws_music_set_queue, ws_music_set_with_mode,
    ws_video_source_add,
};
use crate::ui::svg_icon;
use crate::ui::theme::{BG_ELEVATED, BG_SURFACE, BORDER_STRONG, BORDER_SUBTLE, EMERALD, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};

#[derive(Clone, Copy, PartialEq)]
pub enum AddMediaPopup {
    Video,
    Music,
}

pub struct AddMediaState {
    pub popup: AddMediaPopup,
    kind: &'static str,
    control: &'static str,
    link: String,
    error: Option<String>,
    busy: bool,
    tx: std::sync::mpsc::Sender<Result<Vec<Value>, String>>,
    rx: std::sync::mpsc::Receiver<Result<Vec<Value>, String>>,
}

impl AddMediaState {
    pub fn new(popup: AddMediaPopup, has_account: bool) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            popup,
            kind: "youtube",
            // Video: "so eu" para conta, "qualquer um" para convidado. Musica: so a administracao.
            control: if popup == AddMediaPopup::Music || has_account { "owner" } else { "anyone" },
            link: String::new(),
            error: None,
            busy: false,
            tx,
            rx,
        }
    }
}

const ZINC_50: Color32 = Color32::from_rgb(250, 250, 250);
const ZINC_950: Color32 = Color32::from_rgb(9, 9, 11);

fn small_label(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(TEXT_SECONDARY)).wrap());
}

/// Botao de plataforma (`rounded-lg border px-1 py-2 text-xs`, cor da marca quando escolhido).
fn origin_button(ui: &mut egui::Ui, w: f32, label: &str, selected: bool, accent: Color32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
    let p = ui.painter();
    let (fill, stroke, txt) = if selected {
        (accent.gamma_multiply(0.12), accent, accent)
    } else if resp.hovered() {
        (BG_ELEVATED, BORDER_STRONG, TEXT_PRIMARY)
    } else {
        (Color32::TRANSPARENT, BORDER_STRONG, TEXT_PRIMARY)
    };
    p.rect(r, Rounding::same(8.0), fill, Stroke::new(1.0_f32, stroke));
    let ic = pos2(r.center().x, r.top() + 18.0);
    match label {
        "YouTube" => svg_icon::paint_vb(p, "fa_youtube", svg_icon::FA_YOUTUBE, (576.0, 512.0), ic, 16.0, txt),
        "Twitch" => svg_icon::paint_vb(p, "fa_twitch", svg_icon::FA_TWITCH, (512.0, 512.0), ic, 16.0, txt),
        "Kick" => svg_icon::paint(p, "si_kick", svg_icon::SI_KICK, ic, 15.0, txt),
        "Arquivo" => svg_icon::paint(p, "md_folder", svg_icon::MD_OUTLINE_ONDEMAND_VIDEO, ic, 16.0, txt),
        _ => svg_icon::paint_vb(p, "fa_spotify", svg_icon::FA_SPOTIFY, (496.0, 512.0), ic, 16.0, txt),
    }
    p.text(pos2(r.center().x, r.bottom() - 14.0), Align2::CENTER_CENTER, label, FontId::proportional(12.0), txt);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn radio_row(ui: &mut egui::Ui, checked: bool, enabled: bool, label: &str) -> bool {
    ui.add_enabled(enabled, egui::RadioButton::new(checked, RichText::new(label).size(14.0).color(TEXT_PRIMARY)))
        .clicked()
}

pub fn render_add_media_popup(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_MIDIA_SALA) {
        app.room_media_add = None;
        return;
    }
    let mut start_local_files: Option<(bool, &'static str)> = None;
    let mut open = true;
    let mut cmds: Vec<Value> = Vec::new();
    {
        let has_account = app.logged_account.is_some();
        let replacing = app.room_music.is_some();
        let auth_token = app.config.account_token.clone().or_else(|| app.config.guest_token.clone());
        let Some(st) = app.room_media_add.as_mut() else {
            return;
        };
    let music = st.popup == AddMediaPopup::Music;

    while let Ok(res) = st.rx.try_recv() {
        st.busy = false;
        match res {
            Ok(tracks) => {
                cmds.push(ws_music_set_queue(tracks, st.control));
                open = false;
            }
            Err(e) => st.error = Some(e),
        }
    }

    egui::Window::new("")
        .id(egui::Id::new("golive_add_media_popup"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(vec2(288.0, 0.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::same(16.0)),
        )
        .show(ctx, |ui| {
            ui.set_width(288.0);
            ui.spacing_mut().item_spacing.y = 16.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if music {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    svg_icon::paint(ui.painter(), "md_music_note", svg_icon::MD_MUSIC_NOTE, r.center(), 16.0, EMERALD);
                }
                let title = match (music, replacing) {
                    (true, true) => "Trocar a música da sala",
                    (true, false) => "Colocar música na sala",
                    _ => "Adicionar vídeo, playlist ou live",
                };
                ui.label(RichText::new(title).size(14.0).strong().color(TEXT_PRIMARY));
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().circle_filled(r.center(), 14.0, Color32::from_white_alpha(25));
                    }
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, "×", FontId::proportional(18.0), TEXT_SECONDARY);
                    if resp.on_hover_text("Fechar").clicked() {
                        open = false;
                    }
                });
            });

            if music {
                ui.add(
                    egui::Label::new(
                        RichText::new(if replacing {
                            "A música toca para todo mundo na sala, numa barrinha acima do vídeo, e só o dono e os administradores controlam. Isso substitui a música que está tocando agora."
                        } else {
                            "A música toca para todo mundo na sala, numa barrinha acima do vídeo, e só o dono e os administradores controlam."
                        })
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    )
                    .wrap(),
                );
            }

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                small_label(ui, if music { "De onde" } else { "Plataforma" });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let opts: &[(&str, &'static str, Color32)] = if music {
                        &[
                            ("YouTube", "youtube", RED),
                            ("Spotify", "spotify", Color32::from_rgb(16, 185, 129)),
                            ("Arquivo", "file", EMERALD),
                        ]
                    } else {
                        &[
                            ("YouTube", "youtube", RED),
                            ("Twitch", "twitch", Color32::from_rgb(0x91, 0x46, 0xFF)),
                            ("Kick", "kick", Color32::from_rgb(0x53, 0xFC, 0x18)),
                            ("Arquivo", "file", EMERALD),
                        ]
                    };
                    let w = (288.0 - 8.0 * (opts.len() as f32 - 1.0)) / opts.len() as f32;
                    for (lbl, k, col) in opts {
                        if origin_button(ui, w, lbl, st.kind == *k, *col) {
                            st.kind = k;
                            st.error = None;
                            // As lives da Twitch/Kick sempre mostram os controles do player.
                            if !music && *k != "youtube" && *k != "file" {
                                st.control = "anyone";
                            }
                        }
                    }
                });
            });

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                small_label(ui, "Quem pode controlar");
                if music {
                    for (k, lbl) in [
                        ("owner", "Só o dono e os administradores"),
                        ("add", "Todos podem adicionar músicas (só a administração controla)"),
                        ("anyone", "Todos podem controlar"),
                    ] {
                        if radio_row(ui, st.control == k, true, lbl) {
                            st.control = k;
                        }
                    }
                } else {
                    let kept = has_account && st.kind == "youtube";
                    if radio_row(ui, st.control == "owner" && kept, kept, "Só eu posso controlar") {
                        st.control = "owner";
                    }
                    if !has_account {
                        ui.label(RichText::new("Utilize uma conta para controlar exclusivamente.").size(11.0).color(TEXT_MUTED));
                    }
                    if radio_row(ui, st.control == "anyone" || !kept, true, "Qualquer um pode controlar") {
                        st.control = "anyone";
                    }
                }
            });

            let spotify = music && st.kind == "spotify";
            let is_file = st.kind == "file";
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if is_file {
                    small_label(
                        ui,
                        if music {
                            "Selecione arquivos de áudio (.mp3, .wav, .ogg, .flac) do computador para tocar direto na chamada."
                        } else {
                            "Selecione um ou mais vídeos (.mp4, .mkv, .webm) ou áudios do computador para transmitir para a sala."
                        },
                    );
                    if let Some(ref e) = st.error {
                        ui.label(RichText::new(e).size(12.0).color(Color32::from_rgb(239, 68, 68)));
                    }
                    let btn_col = if music { EMERALD } else { ZINC_50 };
                    let txt_col = if music { Color32::WHITE } else { ZINC_950 };
                    if crate::ui::theme::centered_button(
                        ui,
                        vec2(288.0, 36.0),
                        "Escolher arquivo(s) do computador",
                        13.5,
                        btn_col,
                        txt_col,
                        Stroke::NONE,
                        8.0,
                        true,
                    ) {
                        let mode_ctrl = if st.control == "anyone" { "anyone" } else { "owner" };
                        start_local_files = Some((music, mode_ctrl));
                    }
                } else {
                small_label(
                    ui,
                    if !music {
                        "Link"
                    } else if spotify {
                        "Cole uma playlist ou álbum do Spotify:"
                    } else {
                        "Cole um vídeo ou, melhor ainda, uma playlist: aí a sala ganha uma fila em vez de uma faixa só."
                    },
                );
                let hint = match (music, st.kind) {
                    (true, "spotify") => "https://open.spotify.com/playlist/...",
                    (true, _) => "https://youtube.com/playlist?list=...",
                    (_, "twitch") => "https://twitch.tv/canal",
                    (_, "kick") => "https://kick.com/canal",
                    _ => "https://youtube.com/watch?v=... ou playlist",
                };
                let r = ui.add_enabled(
                    !st.busy,
                    egui::TextEdit::singleline(&mut st.link).hint_text(hint).margin(vec2(12.0, 8.0)).desired_width(f32::INFINITY),
                );
                if r.changed() {
                    st.error = None;
                }
                if let Some(ref e) = st.error {
                    ui.label(RichText::new(e).size(12.0).color(Color32::from_rgb(239, 68, 68)));
                } else if st.busy {
                    ui.label(RichText::new("Importando…").size(12.0).color(TEXT_SECONDARY));
                } else if spotify {
                    small_label(ui, "As músicas tocam pelo YouTube — o Spotify só dá 30 segundos para quem não tem Premium.");
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let label = match (music, st.busy, replacing) {
                    (true, true, _) => "Importando…",
                    (true, _, true) => "Trocar música",
                    (true, _, false) => "Colocar música",
                    _ => "Adicionar",
                };
                let (fill, txt) = if music { (EMERALD, Color32::WHITE) } else { (ZINC_50, ZINC_950) };
                let can = !st.link.trim().is_empty() && !st.busy;
                let go = crate::ui::theme::centered_button(ui, vec2(288.0, 36.0), label, 14.0, fill, txt, Stroke::NONE, 8.0, can)
                    || (enter && can);
                if go {
                    let raw = st.link.trim().to_string();
                    if spotify {
                        st.busy = true;
                        spawn_import_spotify_playlist(raw, auth_token.clone(), st.tx.clone(), ctx.clone());
                    } else {
                        // Twitch/Kick aceitam so o nome do canal, como no site.
                        let full = if !music && st.kind != "youtube" && !raw.contains('.') {
                            let host = if st.kind == "twitch" { "twitch.tv" } else { "kick.com" };
                            format!("https://{host}/{}", raw.trim_start_matches('@'))
                        } else {
                            raw
                        };
                        let want = if music { "youtube" } else { st.kind };
                        match parse_video_source_url(&full).filter(|p| p.kind == want) {
                            Some(parsed) if music => {
                                cmds.push(ws_music_set_with_mode(&parsed, None, st.control));
                                open = false;
                            }
                            Some(parsed) => {
                                cmds.push(ws_video_source_add(&parsed, st.control));
                                open = false;
                            }
                            None => {
                                st.error = Some(
                                    match (music, st.kind) {
                                        (true, _) => "Cole um link de vídeo ou playlist do YouTube.",
                                        (_, "twitch") => "Cole um link ou o nome de um canal da Twitch.",
                                        (_, "kick") => "Cole um link ou o nome de um canal da Kick.",
                                        _ => "Cole um link de vídeo, live ou playlist do YouTube.",
                                    }
                                    .to_string(),
                                );
                            }
                        }
                    }
                }
                }
            });
        });
    }

    if let Some((is_music, ctrl)) = start_local_files {
        let paths = crate::media::local_media_player::pick_local_media_files(is_music);
        if !paths.is_empty() {
            let mode = if is_music { "music" } else { "video" };
            match app.start_local_media_files(paths, mode, ctrl) {
                Ok(_) => {
                    open = false;
                }
                Err(e) => {
                    if let Some(ref mut st) = app.room_media_add {
                        st.error = Some(e);
                    }
                }
            }
        }
    }

    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.room_media_add = None;
    }
    for v in cmds {
        app.send_ws_json(v);
    }
}
