//! Modais do Modo Streamer e Fonte OBS (`StreamerModeModal.tsx` & `ObsBrowserSourceModal.tsx`).

use egui::{vec2, Align, Color32, Layout, RichText, Rounding, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD,
    EMERALD_BRIGHT, GOLD, INDIGO, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub struct StreamerModeModState {
    pub open: bool,
    pub obs_url: Option<String>,
    pub obs_target: String,
    pub copied: bool,
}

impl StreamerModeModState {
    pub fn new() -> Self {
        Self {
            open: false,
            obs_url: None,
            obs_target: String::new(),
            copied: false,
        }
    }

    pub fn open_info(&mut self) {
        self.obs_url = None;
        self.obs_target.clear();
        self.copied = false;
        self.open = true;
    }

    pub fn open_obs(&mut self, target: String, url: String) {
        self.obs_target = target;
        self.obs_url = Some(url);
        self.copied = true;
        self.open = true;
    }
}

pub fn render_streamer_mode_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_MODO_STREAMER) {
        app.streamer_mod = None;
        return;
    }
    let is_open = app.streamer_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let is_obs = app
        .streamer_mod
        .as_ref()
        .is_some_and(|s| s.obs_url.is_some());
    let title = if is_obs {
        "Fonte OBS / Browser Source"
    } else {
        "Modo Streamer & Fonte OBS"
    };

    let logged_in = app.logged_account.is_some();
    let in_room = app.current_room.is_some();
    let is_mgr = app.is_room_manager();
    let mut streamer_on = app.config.streamer_mode;
    let mut streamer_toggled = false;

    let mut open = true;
    centered_movable_window(title, "golive_streamer_obs_modal", ctx, Vec2::new(470.0, 340.0))
        .open(&mut open)
        .resizable(false)
        .default_size(Vec2::new(470.0, 340.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(14.0))
                .inner_margin(egui::Margin::same(16.0)),
        )
        .show(ctx, |ui| {
            let Some(ref mut st) = app.streamer_mod else {
                return;
            };
            ui.spacing_mut().item_spacing.y = 10.0;

            if let Some(ref mut url) = st.obs_url {
                ui.label(
                    RichText::new(format!(
                        "Link autenticado para '{}' copiado para a área de transferência:",
                        st.obs_target
                    ))
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                egui::Frame::none()
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(url)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .font(egui::FontId::monospace(11.0)),
                        );
                    });
                ui.horizontal(|ui| {
                    let lbl = if st.copied { "Copiado!" } else { "Copiar link OBS" };
                    if ui.add(egui::Button::new(lbl).fill(EMERALD)).clicked() {
                        ctx.copy_text(url.clone());
                        st.copied = true;
                    }
                    ui.label(
                        RichText::new("Validade: 7 dias • O Modo Streamer precisa continuar ligado na sala.")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                });
                ui.separator();
                ui.label(RichText::new("Como usar no OBS Studio:").size(12.5).semibold().color(TEXT_PRIMARY));
                for step in [
                    "1. Adicione uma nova fonte do tipo 'Navegador' (Browser Source).",
                    "2. Cole o link acima na URL.",
                    "3. Recomendado: Largura 1920 e Altura 1080.",
                    "4. Marque 'Controlar áudio via OBS' se quiser mixar o áudio da transmissão.",
                ] {
                    ui.label(RichText::new(step).size(11.5).color(TEXT_SECONDARY));
                }
            } else {
                if ui
                    .checkbox(&mut streamer_on, "Ativar Modo Streamer")
                    .changed()
                {
                    streamer_toggled = true;
                }
                let (status_txt, status_col) = if !streamer_on {
                    ("Modo Streamer desligado — marque acima para ocultar o código da sala e exibir o botão 'OBS' nos vídeos.", TEXT_MUTED)
                } else if !logged_in {
                    ("Ativo! Faça login na conta para gerar links autenticados de OBS.", GOLD)
                } else if in_room && !is_mgr {
                    ("Ativo! Para gerar links de Browser Source na sala, você precisa ser o dono ou moderador da sala.", GOLD)
                } else {
                    ("Ativo e pronto! Passe o mouse sobre qualquer tela ou câmera na sala e clique no botão 'OBS'.", EMERALD_BRIGHT)
                };
                ui.label(RichText::new(status_txt).size(12.0).semibold().color(status_col));
                ui.label(
                    RichText::new("• Códigos de salas privadas ficam ocultos (••••••) na barra superior e no link de convite.")
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.label(
                    RichText::new("• O botão 'OBS' aparece sobre cada tela/câmera para gerar links autenticados de Browser Source (validade de 7 dias).")
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new("Fechar").fill(INDIGO).min_size(vec2(90.0, 28.0))).clicked() {
                        st.open = false;
                    }
                });
            }
        });

    if streamer_toggled {
        app.config.streamer_mode = streamer_on;
        app.config.save();
        if app.current_room.is_some() {
            app.send_ws_json(crate::net::obs_token::ws_streamer_mode(streamer_on));
        }
    }

    if let Some(ref mut st) = app.streamer_mod {
        if !open {
            st.open = false;
        }
    }
    let _ = Color32::WHITE;
}
