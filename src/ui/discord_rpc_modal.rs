//! Modal de configuração do Discord Rich Presence (`DiscordRpcSettingsModal.tsx`).

use egui::{vec2, Align, Layout, RichText, Rounding, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD_BRIGHT,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub fn render_discord_rpc_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_DISCORD_RPC) {
        return;
    }
    if !app.show_discord_rpc_modal {
        return;
    }

    let can_custom_id = app.logged_account.as_ref().is_some_and(|a| {
        a.flags
            .iter()
            .any(|f| f == "ADMIN" || f == "ADMIN_MASTER" || f == "DISCORD_RICH_PRESENCE_MANAGE")
    });

    let mut open = true;
    centered_movable_window(
        "Discord Rich Presence",
        "golive_discord_rpc_modal",
        ctx,
        Vec2::new(440.0, 400.0),
    )
    .open(&mut open)
    .resizable(false)
    .default_size(Vec2::new(440.0, 400.0))
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(16.0)),
    )
    .show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let s = &mut app.config.discord_rpc;
        let mut changed = false;

        ui.label(
            RichText::new("Exibe sua atividade do Go Live no seu perfil do Discord enquanto estiver aberto.")
                .size(12.0)
                .color(TEXT_SECONDARY),
        );

        changed |= ui
            .checkbox(&mut s.enabled, RichText::new("Ativar Discord Rich Presence").size(13.0).semibold().color(TEXT_PRIMARY))
            .changed();

        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.add_enabled_ui(s.enabled, |ui| {
                    changed |= ui.checkbox(&mut s.hide_private_details, "Ocultar salas e chamadas privadas").changed();
                    changed |= ui.checkbox(&mut s.show_public_room_name, "Mostrar o nome em chamada pública").changed();
                    changed |= ui.checkbox(&mut s.show_group_name, "Mostrar o nome em chamada em grupo").changed();
                    changed |= ui.checkbox(&mut s.show_join_button, "Botão para entrar").changed();
                    changed |= ui.checkbox(&mut s.show_private_counter, "Contador em salas privadas e chamadas diretas").changed();
                    changed |= ui.checkbox(&mut s.show_account_info, "Mostrar nome de usuário e perfil").changed();
                    changed |= ui.checkbox(&mut s.show_activity_stats, "Estatísticas de transmissão (tela, câmera, música)").changed();
                });
            });

        if can_custom_id {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Client ID customizado:").size(11.5).color(TEXT_MUTED));
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut s.custom_client_id)
                            .desired_width(190.0)
                            .hint_text(crate::net::discord_rpc::DEFAULT_DISCORD_CLIENT_ID),
                    )
                    .changed();
            });
        }

        let enabled_now = s.enabled;
        if changed {
            app.config.save();
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(egui::Button::new("Fechar").min_size(vec2(80.0, 28.0))).clicked() {
                app.show_discord_rpc_modal = false;
            }
            if enabled_now {
                ui.label(RichText::new("Conectado via pipe local do Discord").size(11.0).color(EMERALD_BRIGHT));
            }
        });
    });

    if !open {
        app.show_discord_rpc_modal = false;
    }
}
