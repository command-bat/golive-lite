//! "Gerenciar sala" (modificacao `permissoes_chamada`): copia do `ManageRoomModal.tsx` do site,
//! tema escuro da sala nova. Cada medida vem da classe Tailwind de la (comentada ao lado):
//! popup `w-80 p-4 gap-4`, linhas do menu `rounded-lg border border-zinc-700 px-3 py-2.5`,
//! botoes pequenos `rounded-md border px-2 py-1 text-xs`, chave `h-5 w-9`.

use crate::ui::theme::SemiBoldExt;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use std::collections::HashSet;

use crate::app::GoLiveLiteApp;
use crate::config::MOD_PERMISSOES_CHAMADA;
use crate::net::protocol::{resolve_name_color_rgb, verified_badge_tone, ROOM_PERMISSION_ROWS};
use crate::ui::theme::centered_movable_window;
use crate::ui::{icons, svg_icon};

// Paleta do `[data-room-redesign]` (globals.css do site).
const ZINC_950: Color32 = Color32::from_rgb(22, 27, 34);
const ZINC_900: Color32 = Color32::from_rgb(28, 34, 43);
const ZINC_800: Color32 = Color32::from_rgb(42, 49, 60);
const ZINC_700: Color32 = Color32::from_rgb(58, 66, 78);
const ZINC_600: Color32 = Color32::from_rgb(82, 82, 91);
const ZINC_500: Color32 = Color32::from_rgb(113, 113, 122);
const ZINC_400: Color32 = Color32::from_rgb(161, 161, 170);
const ZINC_300: Color32 = Color32::from_rgb(212, 212, 216);
const ZINC_50: Color32 = Color32::from_rgb(233, 233, 236);
const AMBER_500: Color32 = Color32::from_rgb(245, 158, 11);
const AMBER_400: Color32 = Color32::from_rgb(251, 191, 36);
const SKY_500: Color32 = Color32::from_rgb(14, 165, 233);
const VIOLET_500: Color32 = Color32::from_rgb(139, 92, 246);
const VIOLET_600: Color32 = Color32::from_rgb(124, 58, 237);
const VIOLET_700: Color32 = Color32::from_rgb(109, 40, 217);
const RED_500: Color32 = Color32::from_rgb(239, 68, 68);
const RED_400: Color32 = Color32::from_rgb(248, 113, 113);
const RED_900: Color32 = Color32::from_rgb(127, 29, 29);
const EMERALD_600: Color32 = Color32::from_rgb(5, 150, 105);
const EMERALD_700: Color32 = Color32::from_rgb(4, 120, 87);
const EMERALD_500: Color32 = Color32::from_rgb(16, 185, 129);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManageRoomView {
    Menu,
    Admins,
    Limit,
    Protection,
    Bans,
    Permissions,
}

fn text_w(ui: &egui::Ui, s: &str, font: &FontId) -> f32 {
    ui.fonts(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x)
}

fn medium(sz: f32) -> FontId {
    FontId::new(sz, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
}

/// Paragrafo `text-xs text-zinc-400` (ou a cor dada), quebrando na largura.
fn note(ui: &mut egui::Ui, text: &str, size: f32, col: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(col)).wrap());
}

/// Botao `rounded-md border px-2 py-1 text-xs font-medium` (Remover, Tornar admin, Desbanir).
fn small_button(ui: &mut egui::Ui, label: &str, danger: bool, enabled: bool) -> bool {
    let font = medium(12.0);
    let w = text_w(ui, label, &font) + 16.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let (border, text, hover_bg) = if danger {
        (RED_900, RED_400, Color32::from_rgba_unmultiplied(69, 10, 10, 102))
    } else {
        (ZINC_700, ZINC_50, ZINC_900)
    };
    let alpha = if enabled { 1.0 } else { 0.4 };
    if enabled && resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(6.0), hover_bg);
    }
    ui.painter().rect_stroke(r, Rounding::same(6.0), Stroke::new(1.0_f32, border.gamma_multiply(alpha)));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font, text.gamma_multiply(alpha));
    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Botao cheio `rounded-lg px-3 py-2 text-sm font-medium text-white` (Salvar, Ligar sala protegida).
fn solid_button(ui: &mut egui::Ui, w: f32, label: &str, fill: Color32, hover: Color32, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), if enabled { Sense::click() } else { Sense::hover() });
    let bg = if !enabled {
        fill.gamma_multiply(0.5)
    } else if resp.hovered() {
        hover
    } else {
        fill
    };
    ui.painter().rect_filled(r, Rounding::same(8.0), bg);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, medium(14.0), if enabled { Color32::WHITE } else { Color32::from_white_alpha(128) });
    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Botao contornado `rounded-lg border border-zinc-700 px-3 py-2 text-sm font-medium text-zinc-400`.
fn outline_button(ui: &mut egui::Ui, w: f32, label: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(8.0), ZINC_900);
    }
    ui.painter().rect_stroke(r, Rounding::same(8.0), Stroke::new(1.0_f32, ZINC_700));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, medium(14.0), ZINC_400);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A chave `relative h-5 w-9 rounded-full` com a bolinha `h-4 w-4 bg-white` (sem estado de hover).
fn paint_pill(p: &egui::Painter, r: Rect, on: bool) {
    p.rect_filled(r, Rounding::same(10.0), if on { EMERALD_600 } else { ZINC_700 });
    let x = if on { r.left() + 18.0 + 8.0 } else { r.left() + 2.0 + 8.0 };
    p.circle_filled(pos2(x, r.center().y), 8.0, Color32::WHITE);
}

pub fn render_manage_room_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(MOD_PERMISSOES_CHAMADA) || app.current_room.is_none() {
        return;
    }
    let Some(current_view) = app
        .manage_room_mod
        .as_ref()
        .filter(|m| m.show_manage_room_modal)
        .map(|m| m.manage_room_view)
    else {
        return;
    };

    let is_owner = app.is_room_owner();
    let is_mgr = app.is_room_manager();
    if !is_mgr {
        if let Some(ref mut m) = app.manage_room_mod {
            m.show_manage_room_modal = false;
        }
        return;
    }

    let mut open = true;
    let mut close_clicked = false;
    let mut go: Option<ManageRoomView> = None;
    let title = match current_view {
        ManageRoomView::Menu => "Gerenciar sala",
        ManageRoomView::Admins => "Gerenciar administradores",
        ManageRoomView::Limit => "Limite de participantes",
        ManageRoomView::Protection => "Sala protegida",
        ManageRoomView::Bans => "Banimentos",
        ManageRoomView::Permissions => "Gerenciar permissões",
    };

    // `w-80` = 320 px de largura total, com `p-4`.
    centered_movable_window(title, "manage_room_modal_window", ctx, Vec2::new(320.0, 420.0))
        .open(&mut open)
        .title_bar(false)
        .resizable(false)
        .default_width(320.0)
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(ZINC_950)
                .stroke(Stroke::new(1.0_f32, ZINC_800))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(16.0)),
        )
        .show(ctx, |ui| {
            ui.set_width(288.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

            // Cabecalho: [<-] [engrenagem] titulo .................. [x]
            let (hr, _) = ui.allocate_exact_size(vec2(288.0, 28.0), Sense::hover());
            let mut x = hr.left();
            if current_view != ManageRoomView::Menu {
                // `-ml-1 h-7 w-7 rounded-full opacity-60 hover:bg-white/10 hover:opacity-100`
                let br = Rect::from_min_size(pos2(x - 4.0, hr.top()), vec2(28.0, 28.0));
                let resp = ui.interact(br, egui::Id::new("mr_back"), Sense::click());
                if resp.hovered() {
                    ui.painter().circle_filled(br.center(), 14.0, Color32::from_white_alpha(26));
                }
                let col = ZINC_50.gamma_multiply(if resp.hovered() { 1.0 } else { 0.6 });
                svg_icon::paint(ui.painter(), "md_arrow_back", svg_icon::MD_ARROW_BACK, br.center(), 16.0, col);
                if resp.on_hover_text("Voltar").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    go = Some(ManageRoomView::Menu);
                }
                x = br.right() + 6.0 - 4.0;
            }
            // `text-sm font-semibold` com `BsGearFill h-3.5 w-3.5 opacity-70`
            svg_icon::paint_vb(ui.painter(), "bs_gear_fill", svg_icon::BS_GEAR_FILL, (16.0, 16.0), pos2(x + 7.0, hr.center().y), 14.0, ZINC_50.gamma_multiply(0.7));
            ui.painter().text(pos2(x + 20.0, hr.center().y), Align2::LEFT_CENTER, title, medium(14.0), ZINC_50);
            // `-mr-1 -mt-1 h-7 w-7 rounded-full text-lg opacity-60` com "x"
            let xr = Rect::from_min_size(pos2(hr.right() - 24.0, hr.top() - 4.0), vec2(28.0, 28.0));
            let xresp = ui.interact(xr, egui::Id::new("mr_close"), Sense::click());
            if xresp.hovered() {
                ui.painter().circle_filled(xr.center(), 14.0, Color32::from_white_alpha(26));
            }
            ui.painter().text(
                xr.center(),
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(18.0),
                ZINC_50.gamma_multiply(if xresp.hovered() { 1.0 } else { 0.6 }),
            );
            if xresp.on_hover_text("Fechar").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                close_clicked = true;
            }
            ui.add_space(16.0); // gap-4

            match current_view {
                ManageRoomView::Menu => render_menu_view(app, ui, is_owner, &mut go),
                ManageRoomView::Admins => render_admins_view(app, ui, is_owner),
                ManageRoomView::Limit => render_limit_view(app, ui),
                ManageRoomView::Protection => render_protection_view(app, ui),
                ManageRoomView::Bans => render_bans_view(app, ui),
                ManageRoomView::Permissions => render_permissions_view(app, ui, is_mgr),
            }
        });

    if let Some(v) = go {
        if v == ManageRoomView::Bans {
            app.request_room_bans();
        }
        let limit = app.room_member_limit.map(|n| n.to_string()).unwrap_or_default();
        if let Some(ref mut m) = app.manage_room_mod {
            if v == ManageRoomView::Limit {
                m.manage_room_limit_draft = limit;
            }
            m.manage_room_view = v;
        }
    }
    if !open || close_clicked {
        if let Some(ref mut m) = app.manage_room_mod {
            m.show_manage_room_modal = false;
        }
    }
}

/// Linha do menu: `flex items-center justify-between gap-2 rounded-lg border border-zinc-700
/// px-3 py-2.5 text-left text-sm font-medium hover:bg-zinc-900`, icone `h-4 w-4` e, a direita,
/// a dica `text-xs text-zinc-400` + `MdChevronRight h-4 w-4 opacity-50`.
fn menu_row(ui: &mut egui::Ui, id: &str, label: &str, hint: Option<&str>, icon: impl FnOnce(&egui::Painter, egui::Pos2)) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let _ = id;
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(8.0), ZINC_900);
    }
    ui.painter().rect_stroke(r, Rounding::same(8.0), Stroke::new(1.0_f32, ZINC_700));
    icon(ui.painter(), pos2(r.left() + 12.0 + 8.0, r.center().y));
    ui.painter().text(pos2(r.left() + 12.0 + 16.0 + 8.0, r.center().y), Align2::LEFT_CENTER, label, medium(14.0), ZINC_50);
    let chev = pos2(r.right() - 12.0 - 8.0, r.center().y);
    svg_icon::paint(ui.painter(), "md_chevron_right", svg_icon::MD_CHEVRON_RIGHT, chev, 16.0, ZINC_50.gamma_multiply(0.5));
    if let Some(h) = hint {
        ui.painter().text(pos2(chev.x - 8.0 - 4.0, r.center().y), Align2::RIGHT_CENTER, h, FontId::proportional(12.0), ZINC_400);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn render_menu_view(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, is_owner: bool, go: &mut Option<ManageRoomView>) {
    // `flex flex-col gap-2`
    if is_owner {
        if menu_row(ui, "admins", "Gerenciar administradores", None, |p, c| {
            svg_icon::paint_vb(p, "fa_crown", svg_icon::FA_CROWN, (640.0, 512.0), c, 16.0, AMBER_500)
        }) {
            *go = Some(ManageRoomView::Admins);
        }
        ui.add_space(8.0);
    }
    let limit_hint = app.room_member_limit.map(|n| n.to_string()).unwrap_or_else(|| "sem limite".into());
    if menu_row(ui, "limit", "Limite de participantes", Some(&limit_hint), |p, c| {
        svg_icon::paint(p, "md_groups", svg_icon::MD_GROUPS, c, 16.0, SKY_500)
    }) {
        *go = Some(ManageRoomView::Limit);
    }
    ui.add_space(8.0);
    let prot_hint = if app.room_capture_protected { "ligada" } else { "desligada" };
    if menu_row(ui, "protection", "Sala protegida", Some(prot_hint), |p, c| {
        svg_icon::paint(p, "md_lock_outline", svg_icon::MD_LOCK_OUTLINE, c, 16.0, VIOLET_500)
    }) {
        *go = Some(ManageRoomView::Protection);
    }
    ui.add_space(8.0);
    if is_owner {
        if menu_row(ui, "bans", "Banimentos", None, |p, c| svg_icon::paint(p, "md_gavel", svg_icon::MD_GAVEL, c, 16.0, RED_500)) {
            *go = Some(ManageRoomView::Bans);
        }
        ui.add_space(8.0);
    }
    if menu_row(ui, "perms", "Gerenciar permissões", None, |p, c| {
        svg_icon::paint_vb(p, "bs_gear_fill", svg_icon::BS_GEAR_FILL, (16.0, 16.0), c, 16.0, ZINC_50.gamma_multiply(0.7))
    }) {
        *go = Some(ManageRoomView::Permissions);
    }

    // O que o site oferece em outros botoes da sala; aqui, no mesmo formato de linha.
    #[cfg(feature = "mod_temas")]
    if app.has_modification(crate::config::MOD_TEMAS) {
        ui.add_space(8.0);
        if menu_row(ui, "theme", "Tema da sala", app.room_theme_id.as_deref(), |p, c| {
            svg_icon::paint(p, "md_palette", svg_icon::MD_PALETTE, c, 16.0, AMBER_500)
        }) {
            let tok = app.config.account_token.clone();
            let ctx = ui.ctx().clone();
            let th = app.themes_mod.get_or_insert_with(|| Box::new(crate::ui::themes_view::ThemesState::new()));
            th.hub_room_tab = true;
            th.open_hub(tok, &ctx);
            if let Some(ref mut m) = app.manage_room_mod {
                m.show_manage_room_modal = false;
            }
        }
    }

    #[cfg(feature = "mod_grupos")]
    if is_owner && app.has_modification(crate::config::MOD_GRUPOS) {
        ui.add_space(8.0);
        if menu_row(ui, "to_group", "Transformar sala em grupo", None, |p, c| {
            svg_icon::paint(p, "md_groups", svg_icon::MD_GROUPS, c, 16.0, SKY_500)
        }) {
            app.send_ws_json(serde_json::json!({ "type": "room-convert-to-group" }));
            if let Some(ref mut m) = app.manage_room_mod {
                m.show_manage_room_modal = false;
            }
        }
    }

    #[cfg(feature = "mod_paginas_golive")]
    if app.has_modification(crate::config::MOD_PAGINAS_GOLIVE) {
        ui.add_space(8.0);
        let pinned = app.room_location.is_some();
        if menu_row(
            ui,
            "map",
            if pinned { "Tirar do mapa" } else { "Definir local do mundo" },
            pinned.then_some("no mapa"),
            |p, c| svg_icon::paint(p, "md_outline_map", svg_icon::MD_OUTLINE_MAP, c, 16.0, SKY_500),
        ) {
            if pinned {
                app.send_ws_json(serde_json::json!({ "type": "room-location-set", "location": null }));
            } else {
                let tok = app.config.account_token.clone();
                let ctx_c = ui.ctx().clone();
                let pg = app.pages_mod.get_or_insert_with(|| Box::new(crate::ui::pages_view::PagesState::new()));
                pg.picking_room_location = true;
                pg.open_with_tab(crate::ui::pages_view::PagesTab::WorldMap, tok, &ctx_c);
                if let Some(ref mut m) = app.manage_room_mod {
                    m.show_manage_room_modal = false;
                }
            }
        }
    }

    if !is_owner {
        ui.add_space(8.0);
        note(ui, "Só o dono da sala pode adicionar ou remover administradores.", 12.0, ZINC_400);
    }
}

/// Nome como o `DisplayUserName` do site: cor do nome + selo de verificado.
fn display_name(ui: &mut egui::Ui, name: &str, color: Option<&str>, flags: Option<&[String]>) {
    let col = resolve_name_color_rgb(color).map(|[r, g, b]| Color32::from_rgb(r, g, b)).unwrap_or(ZINC_50);
    ui.label(RichText::new(name).size(14.0).semibold().color(col));
    if let Some(tone) = flags.and_then(verified_badge_tone) {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        icons::paint_verified_seal(ui.painter(), r.center(), 5.5, tone);
    }
}

fn render_admins_view(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, is_owner: bool) {
    if !is_owner {
        if let Some(ref mut m) = app.manage_room_mod {
            m.manage_room_view = ManageRoomView::Menu;
        }
        return;
    }
    let admins = app.room_admins.clone();
    // `text-xs font-medium text-zinc-400`
    ui.label(RichText::new(format!("Administradores ({})", admins.len())).size(12.0).semibold().color(ZINC_400));
    ui.add_space(6.0);
    let mut remove: Option<String> = None;
    if admins.is_empty() {
        note(ui, "Ninguém por enquanto. Um administrador pode mudar as permissões da sala e não é afetado por elas.", 12.0, ZINC_400);
    } else {
        for adm in &admins {
            let live = app.peers.iter().find(|p| p.user_id.as_deref() == Some(adm.id.as_str()));
            let name = live
                .map(|p| p.name.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| (!adm.name.is_empty()).then(|| adm.name.clone()))
                .unwrap_or_else(|| "Participante".into());
            // `rounded-lg bg-zinc-900 px-3 py-2 text-sm`
            egui::Frame::none()
                .fill(ZINC_900)
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (cr, _) = ui.allocate_exact_size(vec2(12.0, 26.0), Sense::hover());
                        svg_icon::paint_vb(ui.painter(), "fa_crown", svg_icon::FA_CROWN, (640.0, 512.0), cr.center(), 12.0, ZINC_500);
                        display_name(ui, &name, live.and_then(|p| p.name_color.as_deref()), live.and_then(|p| p.flags.as_deref()));
                        if live.is_none() {
                            ui.label(RichText::new("(fora da sala)").size(12.0).color(ZINC_500));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if small_button(ui, "Remover", true, true) {
                                remove = Some(adm.id.clone());
                            }
                        });
                    });
                });
            ui.add_space(4.0);
        }
    }
    if let Some(id) = remove {
        app.remove_room_admin(&id);
    }

    ui.add_space(12.0); // gap-4 entre os dois blocos
    ui.label(RichText::new("Participantes da sala").size(12.0).semibold().color(ZINC_400));
    ui.add_space(6.0);
    let admin_ids: HashSet<String> = admins.iter().map(|a| a.id.clone()).collect();
    let promotable: Vec<_> = app
        .peers
        .iter()
        .filter(|p| !p.is_obs() && !p.is_silent_moderator() && p.user_id.is_some() && !app.is_peer_owner(p.user_id.as_deref()))
        .cloned()
        .collect();
    let mut promote: Option<String> = None;
    if promotable.is_empty() {
        note(ui, "Não há mais ninguém na sala para promover.", 12.0, ZINC_400);
    } else {
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for p in promotable {
                let Some(uid) = p.user_id.clone() else { continue };
                let already = admin_ids.contains(&uid);
                // `rounded-lg px-3 py-2 text-sm`
                egui::Frame::none().inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        display_name(ui, &p.name, p.name_color.as_deref(), p.flags.as_deref());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if small_button(ui, if already { "Já é admin" } else { "Tornar admin" }, false, !already) {
                                promote = Some(uid.clone());
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        });
    }
    if let Some(uid) = promote {
        app.add_room_admin(&uid);
    }
}

fn render_limit_view(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) {
    // `flex flex-col gap-3`
    note(
        ui,
        "Quantas pessoas cabem na sala ao mesmo tempo. Quem chega depois de cheia vê um aviso e não entra. Você e os administradores nunca são barrados pelo próprio limite.",
        12.0,
        ZINC_400,
    );
    ui.add_space(12.0);
    let present = app.peers.iter().filter(|p| !p.is_obs() && !p.is_silent_moderator()).count() + 1;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new("Agora:").size(12.0).color(ZINC_400));
        ui.label(RichText::new(present.to_string()).size(12.0).semibold().color(ZINC_300));
        ui.label(RichText::new("na sala.").size(12.0).color(ZINC_400));
    });
    ui.add_space(12.0);

    let mut action: Option<Option<u32>> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // `w-28 rounded-lg border border-zinc-700 px-3 py-2 text-sm bg-zinc-900`
        let (ir, _) = ui.allocate_exact_size(vec2(112.0, 36.0), Sense::hover());
        let focus = ui.memory(|m| m.has_focus(egui::Id::new("mr_limit_input")));
        ui.painter().rect(ir, Rounding::same(8.0), ZINC_900, Stroke::new(1.0_f32, if focus { ZINC_500 } else { ZINC_700 }));
        if let Some(ref mut m) = app.manage_room_mod {
            let edit = Rect::from_min_max(pos2(ir.left() + 12.0, ir.top() + 4.0), pos2(ir.right() - 8.0, ir.bottom() - 4.0));
            ui.put(
                edit,
                egui::TextEdit::singleline(&mut m.manage_room_limit_draft)
                    .id(egui::Id::new("mr_limit_input"))
                    .frame(false)
                    .char_limit(3)
                    .font(FontId::proportional(14.0))
                    .text_color(ZINC_50)
                    .vertical_align(egui::Align::Center)
                    .hint_text(RichText::new("Sem limite").color(ZINC_500)),
            );
            m.manage_room_limit_draft.retain(|c| c.is_ascii_digit());
            let w = ui.available_width();
            if solid_button(ui, w, "Salvar", EMERALD_600, EMERALD_700, true) {
                let t = m.manage_room_limit_draft.trim();
                action = Some(if t.is_empty() { None } else { t.parse::<u32>().ok().map(|v| v.clamp(2, 200)) });
            }
        }
    });
    if let Some(lim) = action {
        app.set_room_member_limit(lim);
    }
    if app.room_member_limit.is_some() {
        ui.add_space(12.0);
        if outline_button(ui, ui.available_width(), "Tirar o limite") {
            if let Some(ref mut m) = app.manage_room_mod {
                m.manage_room_limit_draft.clear();
            }
            app.set_room_member_limit(None);
        }
    }
    ui.add_space(12.0);
    note(ui, "Entre 2 e 200. Baixar o limite não expulsa quem já está aqui — vale de agora em diante.", 11.0, ZINC_500);
}

fn render_protection_view(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) {
    let enabled = app.room_capture_protected;
    let watermark = app.room_capture_watermark;
    note(ui, "Numa sala protegida, a janela do Go Live fica bloqueada para prints e gravadores de tela.", 12.0, ZINC_400);
    ui.add_space(12.0);
    // `list-disc pl-4 text-xs`
    for line in [
        "Só dá para entrar pelo app do Go Live no Windows ou macOS. Pelo navegador, celular ou Linux, não.",
        "No Windows, Print Screen, Recorte, OBS, Discord e a Xbox Game Bar veem a janela preta. Gravação da chamada, clipes, janela flutuante e fonte do OBS ficam desligados.",
        "No macOS a proteção é parcial: alguns gravadores ainda conseguem capturar.",
        "Nada impede alguém de fotografar a tela com o celular. A marca d'água com o nome de cada pessoa (opcional, abaixo) ajuda a saber quem vazou.",
    ] {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (dr, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            ui.painter().circle_filled(pos2(dr.left() + 6.0, dr.center().y), 1.8, ZINC_400);
            note(ui, line, 12.0, ZINC_400);
        });
        ui.add_space(4.0);
    }
    ui.add_space(8.0);
    // O Lite e o app de Windows: pode ligar e desligar daqui (a API so aceita vindo do app).
    let (fill, hover, label) = if enabled {
        (Color32::from_rgb(82, 82, 91), Color32::from_rgb(63, 63, 70), "Desligar sala protegida")
    } else {
        (VIOLET_600, VIOLET_700, "Ligar sala protegida")
    };
    if solid_button(ui, ui.available_width(), label, fill, hover, true) {
        app.set_room_capture_protection(Some(!enabled), None);
    }
    ui.add_space(12.0);
    // MenuToggleRow: icone + rotulo + dica + chave.
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(8.0), ZINC_900);
    }
    let ic = pos2(r.left() + 8.0 + 8.0, r.top() + 14.0);
    if watermark {
        svg_icon::paint(ui.painter(), "md_branding_watermark", svg_icon::MD_BRANDING_WATERMARK, ic, 16.0, VIOLET_500);
    } else {
        svg_icon::paint(ui.painter(), "md_outline_branding_watermark", svg_icon::MD_OUTLINE_BRANDING_WATERMARK, ic, 16.0, ZINC_50.gamma_multiply(0.6));
    }
    let pill = Rect::from_min_size(pos2(r.right() - 8.0 - 36.0, r.top() + 4.0), vec2(36.0, 20.0));
    let text_w_max = pill.left() - 12.0 - (r.left() + 32.0);
    let g1 = ui.fonts(|f| f.layout(String::from("Marca d'água com o nome de cada um"), FontId::proportional(14.0), ZINC_50, text_w_max));
    let h1 = g1.size().y;
    ui.painter().galley(pos2(r.left() + 32.0, r.top() + 4.0), g1, ZINC_50);
    let g2 = ui.fonts(|f| {
        f.layout(
            String::from("Mostra o @ de cada pessoa por cima da sala, para que uma foto da tela diga quem a tirou."),
            FontId::proportional(11.0),
            ZINC_400,
            text_w_max,
        )
    });
    ui.painter().galley(pos2(r.left() + 32.0, r.top() + 4.0 + h1 + 2.0), g2, ZINC_400);
    paint_pill(ui.painter(), pill, watermark);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        app.set_room_capture_protection(None, Some(!watermark));
    }
    if !enabled {
        ui.add_space(12.0);
        note(ui, "Ao ligar, quem estiver na sala pelo navegador ou celular sai na hora.", 11.0, ZINC_500);
    }
    let _ = AMBER_400;
}

fn render_bans_view(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) {
    note(
        ui,
        "Quem foi banido não consegue entrar nesta sala. Banir é pelo botão direito na pessoa, na lista de participantes ou numa mensagem dela no chat. Só o dono desfaz.",
        12.0,
        ZINC_400,
    );
    ui.add_space(8.0);
    let bans = app.manage_room_mod.as_ref().map(|m| m.room_bans.clone()).unwrap_or_default();
    let mut unban: Option<String> = None;
    if bans.is_empty() {
        note(ui, "Ninguém banido desta sala.", 12.0, ZINC_400);
    } else {
        // `max-h-72 overflow-y-auto`
        egui::ScrollArea::vertical().max_height(288.0).show(ui, |ui| {
            for ban in &bans {
                egui::Frame::none().inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let lbl = if ban.name.is_empty() { &ban.id } else { &ban.name };
                        ui.label(RichText::new(lbl).size(14.0).semibold().color(ZINC_50));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if small_button(ui, "Desbanir", false, true) {
                                unban = Some(ban.id.clone());
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        });
    }
    if let Some(id) = unban {
        app.unban_member(&id);
    }
}

fn render_permissions_view(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, is_mgr: bool) {
    note(ui, "Ao desativar uma opção, só o dono e os administradores da sala continuam podendo fazer aquilo.", 12.0, ZINC_400);
    ui.add_space(8.0);
    // "Todos podem abrir ferramentas" so onde a sala tem ferramentas.
    let tools_offered = app.has_modification(crate::config::MOD_FERRAMENTAS);
    let mut flip: Option<(&'static str, bool)> = None;
    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
        for &(key, label) in ROOM_PERMISSION_ROWS {
            if key == "tools" && !tools_offered {
                continue;
            }
            let allowed = app.room_permissions.get(key);
            // `rounded-lg px-2 py-2 text-sm hover:bg-zinc-900`, `gap-3`
            let w = ui.available_width();
            let label_w = w - 8.0 - 16.0 - 8.0 - 12.0 - 36.0 - 8.0;
            let galley = ui.fonts(|f| f.layout(label.to_string(), FontId::proportional(14.0), ZINC_50, label_w));
            let h = (galley.size().y + 16.0).max(36.0);
            let (r, resp) = ui.allocate_exact_size(vec2(w, h), if is_mgr { Sense::click() } else { Sense::hover() });
            if is_mgr && resp.hovered() {
                ui.painter().rect_filled(r, Rounding::same(8.0), ZINC_900);
            }
            let alpha = if is_mgr { 1.0 } else { 0.6 };
            let icon_col = if allowed { EMERALD_500 } else { ZINC_600 };
            paint_permission_icon(ui.painter(), pos2(r.left() + 8.0 + 8.0, r.center().y), key, icon_col.gamma_multiply(alpha));
            ui.painter().galley(pos2(r.left() + 8.0 + 16.0 + 8.0, r.center().y - galley.size().y / 2.0), galley, ZINC_50);
            let pill = Rect::from_min_size(pos2(r.right() - 8.0 - 36.0, r.center().y - 10.0), vec2(36.0, 20.0));
            paint_pill(ui.painter(), pill, allowed);
            if is_mgr && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                flip = Some((key, !allowed));
            }
            ui.add_space(4.0); // gap-1
        }
    });
    if let Some((key, v)) = flip {
        app.set_room_permission(key, v);
    }
}

/// Os icones da lista `PERMISSION_ROWS` do site (MicIcon/ScreenIcon/CameraIcon sao os do app).
fn paint_permission_icon(p: &egui::Painter, c: egui::Pos2, key: &str, col: Color32) {
    match key {
        "mic" => icons::paint_mic(p, c, 16.0, col, false),
        "screen" => icons::paint_screen(p, c, 16.0, col),
        "camera" => icons::paint_camera(p, c, 16.0, col),
        "videoSource" => svg_icon::paint(p, "md_outline_ondemand_video", svg_icon::MD_OUTLINE_ONDEMAND_VIDEO, c, 16.0, col),
        "chat" => svg_icon::paint(p, "md_outline_chat", svg_icon::MD_OUTLINE_CHAT, c, 16.0, col),
        "gif" => svg_icon::paint(p, "md_gif", svg_icon::MD_GIF, c, 16.0, col),
        "image" => svg_icon::paint(p, "md_outline_image", svg_icon::MD_OUTLINE_IMAGE, c, 16.0, col),
        "theme" => svg_icon::paint(p, "md_palette", svg_icon::MD_PALETTE, c, 16.0, col),
        "tools" => svg_icon::paint(p, "md_build", svg_icon::MD_BUILD, c, 16.0, col),
        "music" => svg_icon::paint(p, "md_music_note", svg_icon::MD_MUSIC_NOTE, c, 16.0, col),
        "recording" => svg_icon::paint(p, "md_fiber_manual_record", svg_icon::MD_FIBER_MANUAL_RECORD, c, 16.0, col),
        "transcript" => svg_icon::paint(p, "md_subtitles", svg_icon::MD_SUBTITLES, c, 16.0, col),
        "clips" => svg_icon::paint(p, "md_content_cut", svg_icon::MD_CONTENT_CUT, c, 16.0, col),
        _ => svg_icon::paint_vb(p, "bs_gear_fill", svg_icon::BS_GEAR_FILL, (16.0, 16.0), c, 16.0, col),
    }
}
