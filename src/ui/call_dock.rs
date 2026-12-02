//! A chamada encaixada (`components/RoomCallHost.tsx` do site, modificacao "Paginas do Go Live"):
//! quem sai da sala pela casinha continua na chamada — conectado e ouvindo — enquanto navega pelo
//! inicio, grupos, mensagens. No canto de baixo a esquerda fica a barra `rounded-xl border-zinc-800
//! bg-zinc-900 p-1`: o ponto verde, o alto-falante e o nome da sala (clique volta para a chamada),
//! os controles da sala (microfone, fones, desligar) e a seta que mostra os outros (tela, camera).

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Rounding, Sense, Stroke};

use crate::app::GoLiveLiteApp;
use crate::ui::icons;
use crate::ui::svg_icon;

const Z900: Color32 = Color32::from_rgb(28, 34, 43);
const Z800: Color32 = Color32::from_rgb(42, 49, 60);
const Z700: Color32 = Color32::from_rgb(58, 66, 78);
const Z500: Color32 = Color32::from_rgb(113, 113, 122);
const Z100: Color32 = Color32::from_rgb(244, 244, 245);
const EMERALD_500: Color32 = Color32::from_rgb(16, 185, 129);
const EMERALD_600: Color32 = Color32::from_rgb(5, 150, 105);
const RED_600: Color32 = Color32::from_rgb(220, 38, 38);
const RED_500: Color32 = Color32::from_rgb(239, 68, 68);

#[derive(Default)]
struct Clicks {
    back: bool,
    mic: bool,
    deafen: bool,
    hangup: bool,
    toggle: bool,
    screen: bool,
    camera: bool,
}

/// Um botao da barra (`rounded-lg p-2`, icone 20): neutro (zinc-800) ou vermelho quando desligado.
fn dock_button(
    ui: &mut egui::Ui,
    tip: &str,
    fill: Color32,
    hover: Color32,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(36.0, 32.0), Sense::click());
    ui.painter().rect_filled(r, Rounding::same(8.0), if resp.hovered() { hover } else { fill });
    paint(ui.painter(), r.center(), Color32::WHITE);
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn render_call_dock(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    // Os botões da chamada encaixada agora ficam no header superior (Home e shell de Grupos/DM)
    // e no palco 1:1 da DM, sem barra duplicada no canto inferior esquerdo.
    let _ = (app, ctx);
}

#[allow(dead_code)]
fn render_call_dock_legacy(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.room_docked {
        return;
    }
    #[cfg(feature = "mod_grupos")]
    if app
        .groups_mod
        .as_ref()
        .is_some_and(|g| g.overlay_open && g.show_dms)
    {
        return;
    }
    #[cfg(feature = "mod_mensagens")]
    if app
        .dm_mod
        .as_ref()
        .is_some_and(|d| d.open && d.fullscreen_open)
    {
        return;
    }
    #[cfg(feature = "mod_mensagens")]
    let is_dm_call = app
        .dm_mod
        .as_ref()
        .is_some_and(|d| d.ongoing_dm_call.is_some());
    #[cfg(not(feature = "mod_mensagens"))]
    let is_dm_call = false;
    let Some(room) = app.current_room.clone() else {
        app.room_docked = false;
        return;
    };
    let name = app
        .call_dock_label
        .clone()
        .unwrap_or_else(|| crate::net::protocol::split_private_room_handle(&room).map(|(n, _)| n.to_string()).unwrap_or_else(|| room.clone()));
    let mic_on = app.mic.state.enabled.load(std::sync::atomic::Ordering::Relaxed);
    let deafened = app.mixer.deafened.load(std::sync::atomic::Ordering::Relaxed);
    let sharing = !app.active_screen_slots.is_empty();
    let camera = app.camera_active;
    let expanded = app.call_dock_expanded;
    let mut c = Clicks::default();
    let screen = ctx.screen_rect();

    egui::Area::new(egui::Id::new("golive_call_dock"))
        .order(egui::Order::Foreground)
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(pos2(screen.left() + 12.0, screen.bottom() - 12.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(Z900)
                .stroke(Stroke::new(1.0_f32, Z800))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(4.0))
                .shadow(egui::epaint::Shadow { offset: vec2(0.0, 6.0), blur: 16.0, spread: -2.0, color: Color32::from_black_alpha(90) })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        // "Voltar para a chamada": ponto pulsando + alto-falante + nome.
                        let font = egui::FontId::new(14.0, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()));
                        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font, Z100);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(220.0);
                        let g = ui.fonts(|f| f.layout_job(job));
                        let w = 10.0 + 8.0 + 8.0 + 16.0 + 8.0 + g.size().x + 10.0;
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, Rounding::same(8.0), Z800);
                        }
                        let t = ui.input(|i| i.time);
                        let pulse = 0.55 + 0.45 * ((t * std::f64::consts::PI).cos() as f32).abs();
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                        ui.painter().circle_filled(pos2(r.left() + 14.0, r.center().y), 4.0, EMERALD_500.gamma_multiply(pulse));
                        svg_icon::paint(ui.painter(), "md_volume_up", svg_icon::MD_VOLUME_UP, pos2(r.left() + 34.0, r.center().y), 16.0, EMERALD_600);
                        ui.painter().galley(pos2(r.left() + 50.0, r.center().y - g.size().y / 2.0), g, Z100);
                        if resp.on_hover_text("Voltar para a chamada").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            c.back = true;
                        }

                        // Os controles da sala.
                        if dock_button(ui, if mic_on { "Desligar microfone" } else { "Ligar microfone" }, if mic_on { Z800 } else { RED_600 }, if mic_on { Z700 } else { RED_500 }, |p, ctr, col| {
                            icons::paint_mic(p, ctr, 18.0, col, !mic_on)
                        }) {
                            c.mic = true;
                        }
                        if dock_button(ui, if deafened { "Ativar áudio" } else { "Desativar áudio" }, if deafened { RED_600 } else { Z800 }, if deafened { RED_500 } else { Z700 }, |p, ctr, col| {
                            icons::paint_headphones(p, ctr, 18.0, col, deafened)
                        }) {
                            c.deafen = true;
                        }
                        if expanded {
                            if dock_button(ui, if sharing { "Parar de transmitir" } else { "Transmitir tela" }, if sharing { EMERALD_600 } else { Z800 }, if sharing { EMERALD_500 } else { Z700 }, |p, ctr, col| {
                                icons::paint_screen(p, ctr, 18.0, col)
                            }) {
                                c.screen = true;
                            }
                            if dock_button(ui, if camera { "Desligar câmera" } else { "Ligar câmera" }, if camera { EMERALD_600 } else { Z800 }, if camera { EMERALD_500 } else { Z700 }, |p, ctr, col| {
                                icons::paint_camera(p, ctr, 18.0, col)
                            }) {
                                c.camera = true;
                            }
                        }
                        if dock_button(ui, "Sair da sala", RED_600, RED_500, |p, ctr, col| icons::paint_hangup(p, ctr, 16.0, col)) {
                            c.hangup = true;
                        }

                        // A seta: "Mostrar todos os controles" / "Mostrar menos".
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 32.0), Sense::click());
                        let hov = resp.hovered();
                        if hov {
                            ui.painter().rect_filled(r, Rounding::same(8.0), Z800);
                        }
                        let key = if expanded { "md_chevron_left" } else { "md_chevron_right" };
                        let paths = if expanded { svg_icon::MD_CHEVRON_LEFT } else { svg_icon::MD_CHEVRON_RIGHT };
                        svg_icon::paint(ui.painter(), key, paths, r.center(), 20.0, if hov { Z100 } else { Z500 });
                        if resp
                            .on_hover_text(if expanded { "Mostrar menos" } else { "Mostrar todos os controles" })
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            c.toggle = true;
                        }
                    });
                });
        });

    if c.back {
        if is_dm_call {
            #[cfg(feature = "mod_mensagens")]
            app.reopen_ongoing_dm_call(ctx);
        } else {
            app.room_docked = false;
        }
    }
    if c.mic {
        app.toggle_mic();
    }
    if c.deafen {
        app.toggle_deafen();
    }
    if c.toggle {
        app.call_dock_expanded = !app.call_dock_expanded;
    }
    if c.camera {
        app.toggle_camera();
    }
    if c.screen {
        if sharing {
            app.stop_all_screen_shares();
        } else {
            if !is_dm_call {
                app.room_docked = false;
            }
            app.open_share_picker();
        }
    }
    if c.hangup {
        app.leave_room();
    }
}

