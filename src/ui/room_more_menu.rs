//! "Mais opções" da sala: o popover do botão "⋯" do header (`moreOptions` + `menuItems` do
//! `WatchRoom.tsx`, linhas com `MenuToggleRow`). É aqui que ficam as chaves das modificações que
//! o site põe nesse menu — antes elas eram ícones soltos no header do Lite. Cada linha só aparece
//! quando a modificação dela está instalada; o menu não guarda estado próprio (só `app.show_room_more_menu`).

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, Rounding, Sense, Stroke, Vec2};

use crate::app::{AppSystemTab, GoLiveLiteApp};
use crate::ui::svg_icon;
use crate::ui::theme::{BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, TEXT_PRIMARY, TEXT_SECONDARY};

const W: f32 = 320.0; // w-80
const ROW_H: f32 = 36.0; // px-2 py-2 text-sm
const TOGGLE_H: f32 = 48.0; // linha com a caixa h-8 w-8
const ZINC_300: Color32 = Color32::from_rgb(212, 212, 216);
const ZINC_500: Color32 = Color32::from_rgb(113, 113, 122);
const EMERALD_600: Color32 = Color32::from_rgb(5, 150, 105);
const RED_500: Color32 = Color32::from_rgb(239, 68, 68);
const SKY_500: Color32 = Color32::from_rgb(14, 165, 233);

type IconFn<'a> = &'a dyn Fn(&egui::Painter, egui::Pos2, Color32);

/// Botão de linha (`flex w-full items-center gap-2 rounded-lg px-2 py-2 text-sm font-medium`).
fn row(ui: &mut egui::Ui, label: &str, color: Color32, icon: Option<(IconFn, Color32)>, status: Option<(&str, Color32)>) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, Rounding::same(8.0), if color == RED_500 { Color32::from_rgba_unmultiplied(69, 10, 10, 100) } else { BG_ELEVATED });
    }
    let mut x = r.left() + 8.0;
    if let Some((paint, col)) = icon {
        paint(p, pos2(x + 8.0, r.center().y), col);
        x += 24.0;
    }
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), color);
    if let Some((txt, col)) = status {
        let g = p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, txt, FontId::proportional(12.0), col);
        p.circle_filled(pos2(g.left() - 7.0, r.center().y), 4.0, col);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// `MenuToggleRow`: rótulo à esquerda, caixa 32px à direita (verde ligado, cinza desligado).
fn toggle_row(ui: &mut egui::Ui, label: &str, active: bool, enabled: bool, hint: &str, icon: IconFn) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), TOGGLE_H), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let fade = if enabled { 1.0 } else { 0.5 };
    if resp.hovered() && enabled {
        p.rect_filled(r, Rounding::same(8.0), BG_ELEVATED);
    }
    p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), ZINC_300.gamma_multiply(fade));
    let b = Rect::from_center_size(pos2(r.right() - 8.0 - 16.0, r.center().y), Vec2::splat(32.0));
    p.rect_filled(b, Rounding::same(8.0), (if active { EMERALD_600 } else { ZINC_500 }).gamma_multiply(fade));
    icon(p, b.center(), Color32::WHITE.gamma_multiply(if active { fade } else { 0.5 * fade }));
    let resp = if hint.is_empty() { resp } else { resp.on_hover_text(hint) };
    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn divider(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, BORDER_SUBTLE));
    ui.add_space(5.0);
}

pub fn render_room_more_menu(app: &mut GoLiveLiteApp, ctx: &egui::Context, anchor: Rect, just_opened: bool) {
    let mut close = false;
    // placement="bottom-end": a borda direita do menu alinhada à do botão, 8px abaixo.
    let pos = pos2((anchor.right() - W).max(8.0), anchor.bottom() + 8.0);
    let area = egui::Area::new(egui::Id::new("room_more_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(12.0))
                .shadow(egui::epaint::Shadow { offset: vec2(0.0, 12.0), blur: 32.0, spread: 0.0, color: Color32::from_black_alpha(110) })
                .show(ui, |ui| {
                    ui.set_width(W - 24.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let max_h = (ctx.screen_rect().height() * 0.8 - 24.0).max(200.0);
                    egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                        menu_items(app, ui, &mut close);
                    });
                });
        });

    let clicked_outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p));
    if close || (!just_opened && clicked_outside) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.show_room_more_menu = false;
    }
}

#[allow(unused_variables, unused_mut)]
fn menu_items(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, close: &mut bool) {
    // "Reportar bug" — link do Discord, em vermelho.
    if row(ui, "Reportar bug", RED_500, None, None) {
        crate::ui::external_link::request("https://discord.gg/nemtudo");
        *close = true;
    }

    // "Tradução ao vivo" (em todas as larguras, como no site). Mora na janela da transcrição.
    #[cfg(feature = "mod_controle_remoto")]
    if app.has_modification(crate::config::MOD_CONTROLE_REMOTO) {
        let on = app
            .remote_ctrl_mod
            .as_ref()
            .is_some_and(|rc| rc.stt_enabled && !rc.translate_to.trim().is_empty());
        if row(
            ui,
            "Tradução ao vivo",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_translate", svg_icon::MD_TRANSLATE, c, 16.0, col), SKY_500)),
            on.then_some(("Ligada", SKY_500)),
        ) {
            let rc = app
                .remote_ctrl_mod
                .get_or_insert_with(|| Box::new(crate::ui::remote_ctrl_view::RemoteCtrlModState::new()));
            if rc.translate_to.trim().is_empty() {
                rc.translate_to = "en".to_string();
            }
            rc.open = true;
            *close = true;
        }
    }

    // "Modo Streamer" (`mod_modo_streamer`): destaque no topo do menu "⋯" quando o mod está ativo.
    #[cfg(feature = "mod_modo_streamer")]
    if app.has_modification(crate::config::MOD_MODO_STREAMER) {
        divider(ui);
        let on = app.config.streamer_mode;
        if toggle_row(
            ui,
            "Modo Streamer",
            on,
            true,
            "Oculta o código da sala e libera links autenticados para Browser Source do OBS.",
            &|p, c, col| svg_icon::paint(p, "md_videocam", svg_icon::MD_VIDEOCAM, c, 15.0, col),
        ) {
            app.config.streamer_mode = !on;
            app.config.save();
            app.send_ws_json(crate::net::obs_token::ws_streamer_mode(app.config.streamer_mode));
            if app.config.streamer_mode {
                let st = app.streamer_mod.get_or_insert_with(|| {
                    Box::new(crate::ui::streamer_mode_modal::StreamerModeModState::new())
                });
                st.open_info();
                *close = true;
            }
        }
        if row(
            ui,
            "Painel OBS e Modo Streamer",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_outline_settings", svg_icon::MD_OUTLINE_SETTINGS, c, 15.0, col), TEXT_SECONDARY)),
            None,
        ) {
            let st = app.streamer_mod.get_or_insert_with(|| {
                Box::new(crate::ui::streamer_mode_modal::StreamerModeModState::new())
            });
            st.open_info();
            *close = true;
        }
    }

    // "Usar o tema da sala" (`RoomThemeToggle`), entre divisórias, como o bloco de tema do site.
    #[cfg(feature = "mod_temas")]
    if app.has_modification(crate::config::MOD_TEMAS) {
        divider(ui);
        let opted_out = app.config.room_theme_opt_out;
        if toggle_row(
            ui,
            "Usar o tema da sala",
            !opted_out,
            true,
            if opted_out {
                "As salas nunca vão trocar o seu tema."
            } else {
                "Desligue para nunca ficar com o tema que a sala escolher."
            },
            &|p, c, col| svg_icon::paint(p, "md_palette", svg_icon::MD_PALETTE, c, 16.0, col),
        ) {
            app.config.room_theme_opt_out = !opted_out;
            app.config.save();
        }
    }

    let mut any_toggle = false;
    // "Ativar clipes" e "Gravação" (`clipsMode` / `recordingMode`): botões em cada tela e câmera.
    #[cfg(feature = "mod_gravacao")]
    if app.has_modification(crate::config::MOD_GRAVACAO) {
        divider(ui);
        any_toggle = true;
        let is_mgr = app.is_room_manager();
        let allows_clips = !app.room_capture_protected && (is_mgr || app.room_permissions.clips);
        let allows_rec = !app.room_capture_protected && (is_mgr || app.room_permissions.recording);
        if toggle_row(
            ui,
            "Ativar clipes",
            app.config.clips_buffer_enabled && allows_clips,
            allows_clips,
            if allows_clips {
                "Adiciona um botão em cada tela e câmera para salvar os últimos 30 segundos em vídeo."
            } else {
                "A administração desativou os clipes nesta sala."
            },
            &|p, c, col| svg_icon::paint(p, "md_content_cut", svg_icon::MD_CONTENT_CUT, c, 16.0, col),
        ) {
            app.config.clips_buffer_enabled = !app.config.clips_buffer_enabled;
            app.config.save();
        }
        if toggle_row(
            ui,
            "Gravação",
            app.config.tile_record_mode && allows_rec,
            allows_rec,
            if allows_rec {
                "Adiciona um botão em cada tela e câmera para gravar e baixar o vídeo."
            } else {
                "A administração desativou a gravação nesta sala."
            },
            &|p, c, col| svg_icon::paint(p, "md_fiber_manual_record", svg_icon::MD_FIBER_MANUAL_RECORD, c, 16.0, col),
        ) {
            app.config.tile_record_mode = !app.config.tile_record_mode;
            app.config.save();
        }
    }

    // "Permitir pedidos de controle remoto" (`remoteControlToggle`).
    #[cfg(feature = "mod_controle_remoto")]
    if app.has_modification(crate::config::MOD_CONTROLE_REMOTO) {
        if !any_toggle {
            divider(ui);
        }
        let on = app.remote_ctrl_mod.as_ref().map_or(true, |rc| rc.accepting_requests);
        if toggle_row(
            ui,
            "Permitir pedidos de controle remoto",
            on,
            true,
            "Quem está na sala pode pedir para controlar o mouse e o teclado da tela que você compartilha. Cada pedido é confirmado numa janela do app, e Ctrl+Alt+Esc para na hora.",
            &|p, c, col| svg_icon::paint(p, "md_mouse", svg_icon::MD_MOUSE, c, 16.0, col),
        ) {
            let rc = app
                .remote_ctrl_mod
                .get_or_insert_with(|| Box::new(crate::ui::remote_ctrl_view::RemoteCtrlModState::new()));
            rc.accepting_requests = !on;
            app.send_ws_json(crate::net::remote_ctrl::ws_remote_open(!on));
        }
    }

    // "Presentes / Resgatar código" (Core) e "Mensagens diretas" (quando `mod_mensagens` ativo).
    divider(ui);
    if row(
        ui,
        "Resgatar código / Presentes",
        ZINC_300,
        Some((&|p, c, col| svg_icon::paint(p, "md_card_giftcard", svg_icon::MD_CARD_GIFTCARD, c, 15.0, col), EMERALD_600)),
        None,
    ) {
        app.open_gift_claim(None, ui.ctx());
        *close = true;
    }
    #[cfg(feature = "mod_mensagens")]
    if app.has_modification(crate::config::MOD_MENSAGENS) && app.logged_account.is_some() {
        let unread = app.dm_mod.as_ref().map_or(0, |d| d.total_unread);
        let badge_txt = if unread > 0 { format!("{unread}") } else { String::new() };
        if row(
            ui,
            "Mensagens diretas",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_chat_bubble_outline", svg_icon::MD_CHAT_BUBBLE_OUTLINE, c, 15.0, col), SKY_500)),
            (!badge_txt.is_empty()).then_some((badge_txt.as_str(), EMERALD_600)),
        ) {
            app.open_dm_inbox_route(ui.ctx());
            *close = true;
        }
    }

    // "Efeitos sonoros" (`mod_efeitos_sonoros`) e "Atalhos de teclado" (`mod_atalhos`).
    #[cfg(feature = "mod_efeitos_sonoros")]
    if app.has_modification(crate::config::MOD_EFEITOS_SONOROS) {
        divider(ui);
        if toggle_row(
            ui,
            "Efeitos sonoros",
            app.config.sound_effects_enabled,
            true,
            "Toca sons suaves quando alguém entra/sai da sala, compartilha tela ou envia menção.",
            &|p, c, col| svg_icon::paint(p, "md_music_note", svg_icon::MD_MUSIC_NOTE, c, 15.0, col),
        ) {
            app.config.sound_effects_enabled = !app.config.sound_effects_enabled;
            app.config.save();
        }
    }
    #[cfg(feature = "mod_atalhos")]
    if app.has_modification(crate::config::MOD_ATALHOS) {
        if row(
            ui,
            "Atalhos de teclado",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_outline_settings", svg_icon::MD_OUTLINE_SETTINGS, c, 15.0, col), TEXT_SECONDARY)),
            None,
        ) {
            let st = app.shortcuts_mod.get_or_insert_with(|| {
                Box::new(crate::ui::shortcuts_modal::ShortcutsModState::new())
            });
            st.open = true;
            *close = true;
        }
    }

    // "Fundo virtual e efeitos" (`mod_efeitos_camera`) e "Câmera pelo celular (QR)" (`mod_camera_celular`).
    #[cfg(feature = "mod_efeitos_camera")]
    if app.has_modification(crate::config::MOD_EFEITOS_CAMERA) {
        if row(
            ui,
            "Fundo virtual e efeitos",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_videocam", svg_icon::MD_VIDEOCAM, c, 15.0, col), EMERALD_600)),
            None,
        ) {
            let fx = app.camera_effects_mod.get_or_insert_with(|| {
                Box::new(crate::ui::camera_effects_panel::CameraEffectsModState::new())
            });
            fx.open = true;
            *close = true;
        }
    }
    #[cfg(feature = "mod_camera_celular")]
    if app.has_modification(crate::config::MOD_CAMERA_CELULAR) {
        let on = app.phone_cam_mod.as_ref().is_some_and(|p| p.stream_active);
        if row(
            ui,
            "Câmera pelo celular (QR)",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_videocam", svg_icon::MD_VIDEOCAM, c, 15.0, col), SKY_500)),
            on.then_some(("ATIVA", EMERALD_600)),
        ) {
            let pc = app.phone_cam_mod.get_or_insert_with(|| {
                Box::new(crate::net::phone_camera::PhoneCamModState::new())
            });
            pc.open = true;
            *close = true;
        }
    }
    #[cfg(feature = "mod_telas_completas")]
    if app.has_modification(crate::config::MOD_TELAS_COMPLETAS) {
        if row(
            ui,
            "Central Go Live (Todas as Telas)",
            ZINC_300,
            Some((&|p, c, col| svg_icon::paint(p, "md_public", svg_icon::MD_PUBLIC, c, 15.0, col), EMERALD_600)),
            None,
        ) {
            let tok = app.config.account_token.clone();
            let np = app.native_pages_mod.get_or_insert_with(|| {
                Box::new(crate::ui::native_pages_view::NativePagesState::new())
            });
            np.open_screen(crate::net::native_pages::NativeScreen::AccountHub, tok.as_deref(), ui.ctx());
            *close = true;
        }
    }

    // Opções do Lite (bandeja, iniciar com o Windows, modificações, sobre): o "Configurações" daqui.
    divider(ui);
    if row(
        ui,
        "Opções do App",
        ZINC_300,
        Some((&|p, c, col| svg_icon::paint(p, "md_outline_settings", svg_icon::MD_OUTLINE_SETTINGS, c, 16.0, col), TEXT_SECONDARY)),
        None,
    ) {
        app.app_system_tab = AppSystemTab::System;
        app.show_app_system_modal = true;
        *close = true;
    }
    let _ = TEXT_PRIMARY;
}
