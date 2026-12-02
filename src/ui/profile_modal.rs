//! Perfil (modificacao `perfil`): copia do `UserProfileDialog` + `UserProfileCard` do site, no
//! formato de uma coluna do popup (tema escuro). Medidas das classes Tailwind de la:
//! cartao `max-w-2xl rounded-2xl border-zinc-800 bg-zinc-950`, banner `h-32` cheio,
//! avatar `h-24 w-24 border-4 -mt-12`, corpo `px-6 pb-6`, nome `text-2xl font-semibold`,
//! estatisticas `grid-cols-3 gap-3` com cartoes `rounded-xl border p-4`.

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::{GoLiveLiteApp, ProfileModActionEvent};
use crate::config::{signaling_ws_url, MOD_PERFIL};
use crate::net::protocol::{format_duration_pt, format_points_br, resolve_name_color_rgb, verified_badge_tone};
use crate::ui::participant_row::avatar_color_for;
use crate::ui::{icons, svg_icon};

const ZINC_950: Color32 = Color32::from_rgb(22, 27, 34);
const ZINC_900: Color32 = Color32::from_rgb(28, 34, 43);
const ZINC_800: Color32 = Color32::from_rgb(42, 49, 60);
const ZINC_700: Color32 = Color32::from_rgb(58, 66, 78);
const ZINC_600: Color32 = Color32::from_rgb(82, 82, 91);
const ZINC_500: Color32 = Color32::from_rgb(113, 113, 122);
const ZINC_400: Color32 = Color32::from_rgb(161, 161, 170);
const ZINC_300: Color32 = Color32::from_rgb(212, 212, 216);
const ZINC_50: Color32 = Color32::from_rgb(233, 233, 236);
const AMBER_400: Color32 = Color32::from_rgb(251, 191, 36);
const EMERALD_500: Color32 = Color32::from_rgb(16, 185, 129);
const EMERALD_400: Color32 = Color32::from_rgb(52, 211, 153);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileTarget {
    Account(String),
    Guest {
        name: String,
        avatar_url: Option<String>,
    },
}

fn medium(sz: f32) -> FontId {
    FontId::new(sz, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
}

/// Imagem preenchendo `rect` como `background-size: cover; background-position: center`, com cantos.
fn paint_cover(p: &egui::Painter, rect: Rect, tex: egui::TextureId, tex_size: Vec2, rounding: Rounding) {
    let (rw, rh) = (rect.width().max(1.0), rect.height().max(1.0));
    let (tw, th) = (tex_size.x.max(1.0), tex_size.y.max(1.0));
    let scale = (rw / tw).max(rh / th);
    let (u, v) = ((rw / scale) / tw, (rh / scale) / th);
    let uv = Rect::from_min_max(pos2((1.0 - u) / 2.0, (1.0 - v) / 2.0), pos2((1.0 + u) / 2.0, (1.0 + v) / 2.0));
    let mut shape = egui::epaint::RectShape::filled(rect, rounding, Color32::WHITE);
    shape.fill_texture_id = tex;
    shape.uv = uv;
    p.add(shape);
}

fn tex_size(ctx: &egui::Context, tex: egui::TextureId) -> Vec2 {
    ctx.tex_manager().read().meta(tex).map(|m| vec2(m.size[0] as f32, m.size[1] as f32)).unwrap_or(vec2(1.0, 1.0))
}

/// Disco `rounded-full bg-black/50 p-2 text-white hover:bg-black/70` com icone de 16 px.
fn dark_disc(ui: &mut egui::Ui, c: egui::Pos2, id: &str, icon: (&'static str, &'static [&'static str]), tip: &str) -> bool {
    let r = Rect::from_center_size(c, vec2(32.0, 32.0));
    let resp = ui.interact(r, egui::Id::new(id), Sense::click());
    ui.painter().circle_filled(c, 16.0, Color32::from_black_alpha(if resp.hovered() { 178 } else { 128 }));
    svg_icon::paint(ui.painter(), icon.0, icon.1, c, 16.0, Color32::WHITE);
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn render_profile_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(MOD_PERFIL) {
        return;
    }
    let mut need_refresh_me = false;
    let mut need_reload_uid: Option<String> = None;
    let mut restored_status: Option<String> = None;
    if let Some(ref mut prof) = app.profile_mod {
        while let Ok(ev) = prof.action_rx.try_recv() {
            match ev {
                ProfileModActionEvent::BadgesLoaded(Ok(list)) => {
                    prof.badges_catalog = list;
                }
                ProfileModActionEvent::BadgesLoaded(Err(_)) => {}
                ProfileModActionEvent::PrivacyLoaded(Ok(p)) => {
                    prof.comment_privacy = Some(p);
                }
                ProfileModActionEvent::PrivacyLoaded(Err(_)) => {}
                ProfileModActionEvent::Mutated { reload_uid, refresh_me, msg } => {
                    prof.action_busy = false;
                    prof.editing_self = false;
                    prof.action_status = Some(msg.clone());
                    if refresh_me {
                        need_refresh_me = true;
                    }
                    if let Some(uid) = reload_uid {
                        need_reload_uid = Some(uid);
                        restored_status = Some(msg);
                    }
                }
                ProfileModActionEvent::Err(e) => {
                    prof.action_busy = false;
                    prof.action_status = Some(format!("Erro: {e}"));
                }
            }
        }
    }
    if need_refresh_me {
        app.refresh_logged_account_and_ws(ctx);
    }
    if let Some(uid) = need_reload_uid {
        app.open_profile_account(uid);
        if let Some(ref mut prof) = app.profile_mod {
            prof.action_status = restored_status;
        }
    }

    let Some(target) = app.profile_mod.as_ref().and_then(|p| p.open_profile_target.clone()) else {
        return;
    };
    let screen = ctx.screen_rect();
    let mut close = false;
    let mut open_site: Option<String> = None;
    let mut join_room: Option<String> = None;

    // `golive-dialog-backdrop fixed inset-0 bg-black/60 p-4`: clique fora fecha.
    let backdrop = egui::Area::new(egui::Id::new("golive_profile_backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(153));
            resp.clicked()
        })
        .inner;

    // `relative w-full max-w-2xl`
    let w = (screen.width() - 32.0).min(672.0);
    let area = egui::Area::new(egui::Id::new("golive_profile_card"))
        .order(egui::Order::Tooltip)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(screen.center())
        .show(ctx, |ui| {
            ui.set_width(w);
            let max_h = screen.height() - 32.0;
            egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_width(w);
                match &target {
                    ProfileTarget::Guest { name, avatar_url } => {
                        let av = app.resolve_and_load_avatar(avatar_url.as_deref());
                        render_guest_card(ui, w, name, av, &mut close);
                    }
                    ProfileTarget::Account(uid) => {
                        render_account(app, ui, w, uid, &mut close, &mut open_site, &mut join_room);
                    }
                }
            });
        });
    if backdrop && !area.response.rect.contains(ctx.input(|i| i.pointer.interact_pos().unwrap_or_default())) {
        close = true;
    }
    if let Some(uid) = open_site {
        crate::ui::external_link::request(&format!("https://golive.nemtudo.me/user/{}", uid));
    }
    if let Some(room) = join_room {
        app.close_profile_modal();
        app.join_room_handle(room);
        return;
    }
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.close_profile_modal();
    }
}

/// O par de discos no canto do banner: "Abrir perfil em uma nova aba" e "Fechar".
fn window_controls(ui: &mut egui::Ui, banner: Rect, uid: Option<&str>, close: &mut bool, open_site: &mut Option<String>) {
    let close_c = pos2(banner.right() - 12.0 - 16.0, banner.top() + 12.0 + 16.0);
    if let Some(id) = uid {
        if dark_disc(ui, pos2(close_c.x - 32.0 - 6.0, close_c.y), "prof_open", ("md_open_in_new", svg_icon::MD_OPEN_IN_NEW), "Abrir perfil em uma nova aba") {
            *open_site = Some(id.to_string());
        }
    }
    if dark_disc(ui, close_c, "prof_close", ("md_close", svg_icon::MD_CLOSE), "Fechar") {
        *close = true;
    }
}

fn render_account(
    app: &mut GoLiveLiteApp,
    ui: &mut egui::Ui,
    w: f32,
    uid: &str,
    close: &mut bool,
    open_site: &mut Option<String>,
    join_room: &mut Option<String>,
) {
    let prof = app.profile_mod.as_ref().and_then(|p| p.profile_cache.get(uid).cloned());
    let loading = app.profile_mod.as_ref().is_some_and(|p| p.profile_loading_id.as_deref() == Some(uid));
    let Some(prof) = prof else {
        if loading {
            render_skeleton(ui, w, uid, close, open_site);
        } else {
            let err_detail = app.profile_mod.as_ref().and_then(|p| p.profile_error.clone());
            // `rounded-xl border p-6 text-center`, "Não foi possível encontrar esse perfil."
            card_frame(ui, Rounding::same(12.0), |ui| {
                ui.set_width(w - 2.0);
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Não foi possível encontrar esse perfil.").size(14.0).font(medium(14.0)).color(ZINC_300));
                    if let Some(ref err) = err_detail {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).size(11.5).color(ZINC_400));
                    }
                });
                ui.add_space(24.0);
            });
            let r = ui.min_rect();
            window_controls(ui, r, None, close, open_site);
        }
        return;
    };
    let acc = &prof.account;
    let av_tex = app.resolve_and_load_profile_banner(acc.avatar_url.as_deref());
    let banner_tex = app.resolve_and_load_profile_banner(acc.banner_url.as_deref());
    #[cfg(feature = "mod_loja")]
    let deco_tex = if app.has_modification(crate::config::MOD_LOJA) {
        acc.equipped_avatar_decoration
            .as_deref()
            .and_then(|u| app.resolve_and_load_image(u, 160))
    } else {
        None
    };
    #[cfg(not(feature = "mod_loja"))]
    let deco_tex: Option<egui::TextureId> = None;
    let square = acc.avatar_url.as_deref().is_some_and(|u| u.contains("shape=square"));
    #[cfg(feature = "mod_amigos")]
    let presence = app.amigos.as_ref().and_then(|s| s.presence.get(uid).map(|p| p.0.clone()));
    #[cfg(not(feature = "mod_amigos"))]
    let presence: Option<String> = None;
    let ctx = ui.ctx().clone();

    card_frame(ui, Rounding::same(16.0), |ui| {
        ui.set_width(w - 2.0);
        let inner_w = w - 2.0;
        // Banner `h-32` (sm), cheio: imagem > cor da loja > padrao verde.
        let (banner, _) = ui.allocate_exact_size(vec2(inner_w, 128.0), Sense::hover());
        let top_round = Rounding { nw: 15.0, ne: 15.0, sw: 0.0, se: 0.0 };
        if let Some(t) = banner_tex {
            paint_cover(ui.painter(), banner, t, tex_size(&ctx, t), top_round);
        } else if let Some((c1, c2, ang, end)) = acc.equipped_profile_color.as_deref().and_then(parse_css_gradient_banner) {
            paint_gradient(ui.painter(), banner, c1, c2, ang, end);
        } else if let Some(c) = acc
            .equipped_profile_color
            .as_deref()
            .and_then(|s| parse_hex_color(s).or_else(|| resolve_name_color_rgb(Some(s)).map(|[r, g, b]| Color32::from_rgb(r, g, b))))
        {
            ui.painter().rect_filled(banner, top_round, c);
        } else {
            // `linear-gradient(135deg, #18181b 0%, #10b981 140%)`
            paint_gradient(ui.painter(), banner, Color32::from_rgb(24, 24, 27), Color32::from_rgb(16, 185, 129), 135.0, 1.4);
        }
        window_controls(ui, banner, Some(uid), close, open_site);

        // Avatar `h-24 w-24 border-4 border-zinc-950 bg-zinc-900 shadow-md`, puxado `-mt-12`, `px-6`.
        let av_outer = Rect::from_min_size(pos2(banner.left() + 24.0, banner.bottom() - 48.0), vec2(96.0, 96.0));
        let round = if square { Rounding::same(96.0 * 0.18) } else { Rounding::same(48.0) };
        ui.painter().rect_filled(av_outer.translate(vec2(0.0, 2.0)), round, Color32::from_black_alpha(60));
        ui.painter().rect_filled(av_outer, round, ZINC_950);
        let av_in = av_outer.shrink(4.0);
        let in_round = if square { Rounding::same(88.0 * 0.18) } else { Rounding::same(44.0) };
        match av_tex.or_else(|| app.default_avatar_texture_id()) {
            Some(t) => icons::paint_avatar_shaped_and_decorated(ui.painter(), av_in, t, square, deco_tex, Stroke::NONE),
            None => {
                ui.painter().rect_filled(av_in, in_round, avatar_color_for(&acc.display_name));
            }
        }
        // PresenceDot 18 px no canto do avatar (no circulo, sobre a borda a 45 graus).
        if let Some(col) = presence.as_deref().and_then(presence_color) {
            let c = if square { pos2(av_outer.right() - 4.0, av_outer.bottom() - 4.0) } else { pos2(av_outer.right() - 14.0, av_outer.bottom() - 14.0) };
            ui.painter().circle_filled(c, 9.0 + 3.0, ZINC_950);
            ui.painter().circle_filled(c, 9.0, col);
        }
        // O espaco do avatar abaixo do banner (48 px) fica reservado pelo corpo.
        ui.add_space(48.0);

        // Corpo `px-6 pb-6`
        egui::Frame::none().inner_margin(egui::Margin { left: 24.0, right: 24.0, top: 0.0, bottom: 24.0 }).show(ui, |ui| {
            ui.set_width(inner_w - 48.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(12.0); // pt-3
            // Cabecalho: nome + @usuario a esquerda, pilula de pontos a direita (`items-end`).
            let pts = format!("{} {}", format_points_br(acc.points), if acc.points == 1 { "ponto" } else { "pontos" });
            let pill_font = medium(14.0);
            let pill_w = 12.0 + 16.0 + 6.0 + ui.fonts(|f| f.layout_no_wrap(pts.clone(), pill_font.clone(), AMBER_400).size().x) + 12.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let left_w = ui.available_width() - pill_w - 12.0;
                ui.allocate_ui_with_layout(vec2(left_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (job, _) = icons::styled_name_layout_job(
                            &acc.display_name,
                            medium(24.0),
                            acc.equipped_name_color.as_deref(),
                            ZINC_50,
                        );
                        ui.add(egui::Label::new(job).truncate());
                        if let Some(tone) = verified_badge_tone(&acc.flags) {
                            let (r, _) = ui.allocate_exact_size(vec2(24.0, 32.0), Sense::hover());
                            icons::paint_verified_seal(ui.painter(), r.center(), 10.0, tone);
                        }
                    });
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        ui.label(RichText::new(format!("@{}", acc.username)).size(14.0).color(ZINC_400));
                        if let Some(ref pron) = acc.pronouns.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                            ui.label(RichText::new(format!("· {pron}")).size(13.0).color(ZINC_500));
                        }
                        if acc.bot {
                            bot_tag(ui);
                        }
                    });
                    if !acc.badges.is_empty() {
                        ui.add_space(6.0);
                        let badges_cat = app
                            .profile_mod
                            .as_ref()
                            .map(|p| p.badges_catalog.clone())
                            .unwrap_or_default();
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            for bid in &acc.badges {
                                let info = badges_cat.iter().find(|b| &b.id == bid);
                                let bname = info.map(|b| b.name.as_str()).filter(|s| !s.is_empty()).unwrap_or(bid.as_str());
                                let bdesc = info.map(|b| b.description.as_str()).unwrap_or("");
                                let btex = info
                                    .and_then(|b| b.icon_url.as_deref())
                                    .and_then(|u| app.resolve_and_load_image(u, 36));
                                let tw = ui.fonts(|f| f.layout_no_wrap(bname.to_string(), medium(11.0), ZINC_300).size().x);
                                let bw = (if btex.is_some() { 18.0 } else { 0.0 }) + tw + 14.0;
                                let (br, bresp) = ui.allocate_exact_size(vec2(bw, 22.0), Sense::hover());
                                ui.painter().rect(br, Rounding::same(11.0), ZINC_900, Stroke::new(1.0_f32, ZINC_700));
                                let mut tx = br.left() + 7.0;
                                if let Some(bt) = btex {
                                    ui.painter().image(
                                        bt,
                                        Rect::from_center_size(pos2(tx + 7.0, br.center().y), vec2(14.0, 14.0)),
                                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                    tx += 18.0;
                                }
                                ui.painter().text(pos2(tx, br.center().y), Align2::LEFT_CENTER, bname, medium(11.0), ZINC_300);
                                if !bdesc.is_empty() {
                                    bresp.on_hover_text(format!("{bname}\n{bdesc}"));
                                }
                            }
                        });
                    }
                });
                // `rounded-full border border-amber-500/40 bg-amber-500/10 px-3 py-1.5 text-sm font-semibold text-amber-400`
                ui.add_space(12.0);
                let (pr, _) = ui.allocate_exact_size(vec2(pill_w, 34.0), Sense::hover());
                ui.painter().rect(
                    pr,
                    Rounding::same(17.0),
                    Color32::from_rgba_unmultiplied(245, 158, 11, 26),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 158, 11, 102)),
                );
                svg_icon::paint_vb(ui.painter(), "bs_coin", svg_icon::BS_COIN, (16.0, 16.0), pos2(pr.left() + 12.0 + 8.0, pr.center().y), 16.0, AMBER_400);
                ui.painter().text(pos2(pr.left() + 12.0 + 16.0 + 6.0, pr.center().y), Align2::LEFT_CENTER, &pts, pill_font, AMBER_400);
            });

            // Ao vivo: `mt-4 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-3 py-2.5 text-sm font-medium text-emerald-400`
            if let Some((ref room, ppl)) = prof.live_room {
                ui.add_space(16.0);
                let text = format!(
                    "Está numa sala pública agora — {} {}, entrar em \"{}\"",
                    ppl,
                    if ppl == 1 { "pessoa" } else { "pessoas" },
                    room
                );
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                let a = if resp.hovered() { 51 } else { 26 };
                ui.painter().rect(
                    r,
                    Rounding::same(8.0),
                    Color32::from_rgba_unmultiplied(16, 185, 129, a),
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(16, 185, 129, 102)),
                );
                // Bolinha `h-2 w-2 animate-pulse rounded-full bg-emerald-500`
                let t = ui.input(|i| i.time) as f32;
                let pulse = 0.5 + 0.5 * (t * std::f32::consts::PI).cos().abs();
                ui.painter().circle_filled(pos2(r.left() + 12.0 + 4.0, r.center().y), 4.0, EMERALD_500.gamma_multiply(pulse));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                ui.painter().text(pos2(r.left() + 12.0 + 8.0 + 8.0, r.center().y), Align2::LEFT_CENTER, text, medium(14.0), EMERALD_400);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    *join_room = Some(room.clone());
                }
            }

            // Bio `mt-4 whitespace-pre-line text-sm text-zinc-300`
            ui.add_space(16.0);
            let bio = acc.bio.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Sem descrição.");
            ui.add(egui::Label::new(RichText::new(bio).size(14.0).color(ZINC_300)).wrap());

            // Links (ProfileLinksRow): `mt-3 flex flex-wrap gap-2`, pilulas `rounded-full border px-2.5 py-1 text-xs`
            if !acc.profile_links.is_empty() {
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for link in &acc.profile_links {
                        let label = link
                            .name
                            .as_deref()
                            .or(link.auto_name.as_deref())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(&link.network);
                        let font = medium(12.0);
                        let tw = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), ZINC_300).size().x).min(220.0);
                        let (r, resp) = ui.allocate_exact_size(vec2(10.0 + 14.0 + 6.0 + tw + 10.0, 26.0), Sense::click());
                        ui.painter().rect(
                            r,
                            Rounding::same(13.0),
                            if resp.hovered() { ZINC_900 } else { Color32::from_rgba_unmultiplied(28, 34, 43, 178) },
                            Stroke::new(1.0_f32, ZINC_700),
                        );
                        icons::paint_link(ui.painter(), pos2(r.left() + 10.0 + 7.0, r.center().y), 13.0, ZINC_300);
                        ui.painter().text(pos2(r.left() + 10.0 + 14.0 + 6.0, r.center().y), Align2::LEFT_CENTER, label, font, ZINC_300);
                        if resp.on_hover_text(&link.url).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            crate::ui::external_link::request(&link.url);
                        }
                    }
                });
            }

            // Estatisticas `mt-5 grid grid-cols-3 gap-3`
            ui.add_space(20.0);
            let cw = (ui.available_width() - 24.0) / 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                stat_card(ui, cw, StatIcon::Clock, "Tempo em call", acc.call_seconds);
                stat_card(ui, cw, StatIcon::Mic, "Tempo com o mic aberto", acc.mic_seconds);
                stat_card(ui, cw, StatIcon::Screen, "Tempo compartilhando tela", acc.share_seconds);
            });

            // Musica do perfil (se configurada)
            if let Some(song) = acc.profile_song.as_ref().filter(|v| !v.is_null()) {
                let title = song
                    .get("title")
                    .or_else(|| song.get("name"))
                    .and_then(|x| x.as_str())
                    .or_else(|| song.as_str())
                    .unwrap_or("")
                    .trim();
                let artist = song.get("artist").and_then(|x| x.as_str()).unwrap_or("").trim();
                let url = song.get("url").and_then(|x| x.as_str()).map(str::trim).unwrap_or("");
                if !title.is_empty() {
                    ui.add_space(16.0);
                    egui::Frame::none()
                        .fill(ZINC_900)
                        .stroke(Stroke::new(1.0_f32, ZINC_800))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                svg_icon::paint(ui.painter(), "md_music_note", svg_icon::MD_MUSIC_NOTE, ui.cursor().min + vec2(8.0, 10.0), 16.0, EMERALD_400);
                                ui.add_space(20.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("Música do perfil").size(11.0).color(ZINC_400));
                                    let line = if artist.is_empty() { title.to_string() } else { format!("{title} · {artist}") };
                                    ui.label(RichText::new(line).size(13.0).font(medium(13.0)).color(ZINC_50));
                                });
                                if !url.is_empty() {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.button(RichText::new("Abrir").size(12.0)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                            crate::ui::external_link::request(url);
                                        }
                                    });
                                }
                            });
                        });
                }
            }

            // Grupo favorito no perfil (`profileGroup`)
            if let Some(ref pg) = prof.profile_group {
                ui.add_space(16.0);
                let pg_id = pg.id.clone();
                let pg_member = pg.member;
                egui::Frame::none()
                    .fill(ZINC_900)
                    .stroke(Stroke::new(1.0_f32, ZINC_800))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if let Some(icon) = pg.icon_url.as_deref().and_then(|u| app.resolve_and_load_image(u, 48)) {
                                let (ir, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                                paint_cover(ui.painter(), ir, icon, tex_size(&ctx, icon), Rounding::same(8.0));
                                ui.add_space(10.0);
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&pg.name).size(13.0).font(medium(13.0)).color(ZINC_50));
                                let sub = format!(
                                    "{} {}",
                                    pg.member_count,
                                    if pg.member_count == 1 { "membro" } else { "membros" }
                                );
                                ui.label(RichText::new(sub).size(11.0).color(ZINC_400));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if pg_member {
                                    ui.label(RichText::new("Membro").size(12.0).color(EMERALD_400));
                                } else if let Some(tok) = app.config.account_token.clone() {
                                    let busy = app.profile_mod.as_ref().is_some_and(|p| p.action_busy);
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(RichText::new("Entrar no grupo").size(12.0)))
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        if let Some(ref mut pm) = app.profile_mod {
                                            pm.action_busy = true;
                                            let tx = pm.action_tx.clone();
                                            let ws = signaling_ws_url();
                                            let uid_s = uid.to_string();
                                            let ctx_c = ctx.clone();
                                            let _ = &pg_id;
                                            std::thread::Builder::new()
                                                .name("golive-prof-join-grp".into())
                                                .spawn(move || {
                                                    let res = crate::net::auth::join_profile_group(&ws, &uid_s, &tok);
                                                    let _ = tx.send(match res {
                                                        Ok(()) => ProfileModActionEvent::Mutated {
                                                            reload_uid: Some(uid_s),
                                                            refresh_me: false,
                                                            msg: "Você entrou no grupo!".into(),
                                                        },
                                                        Err(e) => ProfileModActionEvent::Err(e),
                                                    });
                                                    ctx_c.request_repaint();
                                                });
                                        }
                                    }
                                }
                            });
                        });
                    });
            }

            // SocialActions `mt-5`: Mensagem, Ligar, a amizade e Bloquear, ou Editar perfil proprio.
            let me = app.logged_account.as_ref().map(|a| a.id.clone());
            let is_self = me.as_deref() == Some(uid);
            if !is_self {
                ui.add_space(20.0);
                render_social_actions(app, ui, uid, &acc.display_name);
            } else {
                ui.add_space(16.0);
                let toggle_edit = ui
                    .button(RichText::new(if app.profile_mod.as_ref().is_some_and(|p| p.editing_self) { "Fechar edição" } else { "Editar perfil" }).size(13.0))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked();
                if toggle_edit {
                    if let Some(ref mut pm) = app.profile_mod {
                        pm.editing_self = !pm.editing_self;
                        if pm.editing_self {
                            pm.edit_display_name = acc.display_name.clone();
                            pm.edit_username = acc.username.clone();
                            pm.edit_bio = acc.bio.clone().unwrap_or_default();
                            pm.edit_pronouns = acc.pronouns.clone().unwrap_or_default();
                            pm.edit_square = square;
                        }
                    }
                }
                if app.profile_mod.as_ref().is_some_and(|p| p.editing_self) {
                    ui.add_space(10.0);
                    egui::Frame::none()
                        .fill(ZINC_900)
                        .stroke(Stroke::new(1.0_f32, ZINC_800))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(12.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut save_edit = false;
                            if let Some(ref mut pm) = app.profile_mod {
                                ui.label(RichText::new("Nome de exibição").size(12.0).color(ZINC_400));
                                ui.add(egui::TextEdit::singleline(&mut pm.edit_display_name).desired_width(ui.available_width()));
                                ui.add_space(6.0);
                                ui.label(RichText::new("Usuário (@)").size(12.0).color(ZINC_400));
                                ui.add(egui::TextEdit::singleline(&mut pm.edit_username).desired_width(ui.available_width()));
                                ui.add_space(6.0);
                                ui.label(RichText::new("Pronomes").size(12.0).color(ZINC_400));
                                ui.add(egui::TextEdit::singleline(&mut pm.edit_pronouns).desired_width(ui.available_width()).hint_text("Ex: ele/dele"));
                                ui.add_space(6.0);
                                ui.label(RichText::new("Bio").size(12.0).color(ZINC_400));
                                ui.add(egui::TextEdit::multiline(&mut pm.edit_bio).desired_rows(2).desired_width(ui.available_width()));
                                ui.add_space(6.0);
                                ui.checkbox(&mut pm.edit_square, RichText::new("Avatar quadrado (Pro+)").size(12.0).color(ZINC_300));
                                ui.add_space(8.0);
                                if ui
                                    .add_enabled(!pm.action_busy, egui::Button::new(RichText::new("Salvar alterações").size(13.0)))
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    save_edit = true;
                                }
                            }
                            if save_edit {
                                if let Some(tok) = app.config.account_token.clone() {
                                    if let Some(ref mut pm) = app.profile_mod {
                                        pm.action_busy = true;
                                        let dname = pm.edit_display_name.clone();
                                        let uname = pm.edit_username.clone();
                                        let bio = pm.edit_bio.clone();
                                        let pron = pm.edit_pronouns.clone();
                                        let shape = if pm.edit_square { "square" } else { "circle" };
                                        let orig_uname = acc.username.clone();
                                        let uid_s = uid.to_string();
                                        let tx = pm.action_tx.clone();
                                        let ws = signaling_ws_url();
                                        let ctx_c = ctx.clone();
                                        std::thread::Builder::new()
                                            .name("golive-prof-save".into())
                                            .spawn(move || {
                                                let mut res = crate::net::auth::patch_self_profile(&ws, &dname, &bio, &pron, shape, &tok);
                                                if res.is_ok() && uname.trim().trim_start_matches('@') != orig_uname {
                                                    res = crate::net::auth::patch_self_username(&ws, &uname, &tok);
                                                }
                                                let _ = tx.send(match res {
                                                    Ok(()) => ProfileModActionEvent::Mutated {
                                                        reload_uid: Some(uid_s),
                                                        refresh_me: true,
                                                        msg: "Perfil atualizado!".into(),
                                                    },
                                                    Err(e) => ProfileModActionEvent::Err(e),
                                                });
                                                ctx_c.request_repaint();
                                            });
                                    }
                                }
                            }
                        });
                }
            }

            if let Some(ref msg) = app.profile_mod.as_ref().and_then(|p| p.action_status.clone()) {
                ui.add_space(10.0);
                ui.label(RichText::new(msg).size(12.0).color(if msg.starts_with("Erro:") { Color32::from_rgb(248, 113, 113) } else { EMERALD_400 }));
            }

            // Comentarios no perfil
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Comentários ({})", prof.comments.len())).size(14.0).font(medium(14.0)).color(ZINC_50));
                if is_self {
                    if let Some(tok) = app.config.account_token.clone() {
                        let cur_priv = app.profile_mod.as_ref().and_then(|p| p.comment_privacy.clone()).unwrap_or_else(|| "everyone".into());
                        let mut next_priv: Option<&'static str> = None;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            for (val, lbl) in [("nobody", "Ninguém"), ("friends", "Amigos"), ("everyone", "Todos")] {
                                if ui.selectable_label(cur_priv == val, RichText::new(lbl).size(11.0)).clicked() && cur_priv != val {
                                    next_priv = Some(val);
                                }
                            }
                            ui.label(RichText::new("Quem comenta:").size(11.0).color(ZINC_400));
                        });
                        if let Some(np) = next_priv {
                            if let Some(ref mut pm) = app.profile_mod {
                                pm.comment_privacy = Some(np.to_string());
                                let tx = pm.action_tx.clone();
                                let ws = signaling_ws_url();
                                let ctx_c = ctx.clone();
                                std::thread::Builder::new()
                                    .name("golive-prof-priv".into())
                                    .spawn(move || {
                                        let _ = tx.send(ProfileModActionEvent::PrivacyLoaded(crate::net::auth::set_profile_comment_privacy(&ws, np, &tok)));
                                        ctx_c.request_repaint();
                                    });
                            }
                        }
                    }
                }
            });
            ui.add_space(8.0);
            if let Some(tok) = app.config.account_token.clone() {
                let mut send_comment = false;
                ui.horizontal(|ui| {
                    let bw = 88.0;
                    if let Some(ref mut pm) = app.profile_mod {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut pm.comment_draft)
                                .desired_width((ui.available_width() - bw - 8.0).max(120.0))
                                .hint_text("Escreva um comentário no perfil..."),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            send_comment = true;
                        }
                    }
                    let can_send = app.profile_mod.as_ref().is_some_and(|p| !p.action_busy && !p.comment_draft.trim().is_empty());
                    if ui.add_enabled(can_send, egui::Button::new(RichText::new("Comentar").size(12.0))).clicked() {
                        send_comment = true;
                    }
                });
                if send_comment {
                    if let Some(ref mut pm) = app.profile_mod {
                        let txt = pm.comment_draft.trim().to_string();
                        if !txt.is_empty() && !pm.action_busy {
                            pm.action_busy = true;
                            pm.comment_draft.clear();
                            let tx = pm.action_tx.clone();
                            let ws = signaling_ws_url();
                            let uid_s = uid.to_string();
                            let ctx_c = ctx.clone();
                            std::thread::Builder::new()
                                .name("golive-prof-cmt".into())
                                .spawn(move || {
                                    let res = crate::net::auth::post_profile_comment(&ws, &uid_s, &txt, &tok);
                                    let _ = tx.send(match res {
                                        Ok(()) => ProfileModActionEvent::Mutated {
                                            reload_uid: Some(uid_s),
                                            refresh_me: false,
                                            msg: "Comentário enviado!".into(),
                                        },
                                        Err(e) => ProfileModActionEvent::Err(e),
                                    });
                                    ctx_c.request_repaint();
                                });
                        }
                    }
                }
                ui.add_space(8.0);
            }
            if prof.comments.is_empty() {
                ui.label(RichText::new("Ainda não há comentários neste perfil.").size(12.0).color(ZINC_500));
            } else {
                for c in &prof.comments {
                    ui.add_space(6.0);
                    egui::Frame::none()
                        .fill(ZINC_900)
                        .stroke(Stroke::new(1.0_f32, ZINC_800))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&c.author_name).size(12.0).font(medium(12.0)).color(ZINC_50));
                                if !c.author_username.is_empty() {
                                    ui.label(RichText::new(format!("@{}", c.author_username)).size(11.0).color(ZINC_500));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if let Some(tok) = app.config.account_token.clone() {
                                        let can_del = is_self || me.as_deref() == Some(c.author_id.as_str());
                                        if is_self && me.as_deref() != Some(c.author_id.as_str()) {
                                            if ui.small_button("Bloquear").on_hover_text("Impedir esta pessoa de comentar no seu perfil").clicked() {
                                                if let Some(ref mut pm) = app.profile_mod {
                                                    pm.action_busy = true;
                                                    let tx = pm.action_tx.clone();
                                                    let ws = signaling_ws_url();
                                                    let uid_s = uid.to_string();
                                                    let auth_id = c.author_id.clone();
                                                    let ctx_c = ctx.clone();
                                                    std::thread::Builder::new()
                                                        .name("golive-prof-blk".into())
                                                        .spawn(move || {
                                                            let res = crate::net::auth::block_profile_commenter(&ws, &auth_id, &tok);
                                                            let _ = tx.send(match res {
                                                                Ok(()) => ProfileModActionEvent::Mutated {
                                                                    reload_uid: Some(uid_s),
                                                                    refresh_me: false,
                                                                    msg: "Usuário bloqueado dos comentários.".into(),
                                                                },
                                                                Err(e) => ProfileModActionEvent::Err(e),
                                                            });
                                                            ctx_c.request_repaint();
                                                        });
                                                }
                                            }
                                        }
                                        if can_del {
                                            if ui.small_button("Excluir").clicked() {
                                                if let Some(ref mut pm) = app.profile_mod {
                                                    pm.action_busy = true;
                                                    let tx = pm.action_tx.clone();
                                                    let ws = signaling_ws_url();
                                                    let uid_s = uid.to_string();
                                                    let cid = c.id.clone();
                                                    let tok_d = app.config.account_token.clone().unwrap_or_default();
                                                    let ctx_c = ctx.clone();
                                                    std::thread::Builder::new()
                                                        .name("golive-prof-delc".into())
                                                        .spawn(move || {
                                                            let res = crate::net::auth::delete_profile_comment(&ws, &uid_s, &cid, &tok_d);
                                                            let _ = tx.send(match res {
                                                                Ok(()) => ProfileModActionEvent::Mutated {
                                                                    reload_uid: Some(uid_s),
                                                                    refresh_me: false,
                                                                    msg: "Comentário removido.".into(),
                                                                },
                                                                Err(e) => ProfileModActionEvent::Err(e),
                                                            });
                                                            ctx_c.request_repaint();
                                                        });
                                                }
                                            }
                                        }
                                        let heart_lbl = if c.likes > 0 { format!("❤ {}", c.likes) } else { "❤".into() };
                                        if ui.selectable_label(c.liked_by_me, RichText::new(heart_lbl).size(11.0)).clicked() {
                                            if let Some(ref mut pm) = app.profile_mod {
                                                let tx = pm.action_tx.clone();
                                                let ws = signaling_ws_url();
                                                let uid_s = uid.to_string();
                                                let cid = c.id.clone();
                                                let on = !c.liked_by_me;
                                                let tok_r = app.config.account_token.clone().unwrap_or_default();
                                                let ctx_c = ctx.clone();
                                                std::thread::Builder::new()
                                                    .name("golive-prof-react".into())
                                                    .spawn(move || {
                                                        let res = crate::net::auth::toggle_profile_comment_reaction(&ws, &uid_s, &cid, on, &tok_r);
                                                        let _ = tx.send(match res {
                                                            Ok(()) => ProfileModActionEvent::Mutated {
                                                                reload_uid: Some(uid_s),
                                                                refresh_me: false,
                                                                msg: String::new(),
                                                            },
                                                            Err(e) => ProfileModActionEvent::Err(e),
                                                        });
                                                        ctx_c.request_repaint();
                                                    });
                                            }
                                        }
                                    } else if c.likes > 0 {
                                        ui.label(RichText::new(format!("❤ {}", c.likes)).size(11.0).color(ZINC_400));
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(RichText::new(&c.text).size(13.0).color(ZINC_300)).wrap());
                        });
                }
            }

            // Rodape `mt-5 text-xs text-zinc-600`: "No Go Live desde ..." + "Copiar ID"
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("No Go Live desde {}.", member_since(acc.created_at))).size(12.0).color(ZINC_600));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    copy_id_button(ui, &acc.id);
                });
            });
        });
    });
}

fn card_frame(ui: &mut egui::Ui, rounding: Rounding, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(ZINC_950)
        .stroke(Stroke::new(1.0_f32, ZINC_800))
        .rounding(rounding)
        .shadow(egui::epaint::Shadow { offset: vec2(0.0, 20.0), blur: 40.0, spread: 0.0, color: Color32::from_black_alpha(90) })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            add(ui);
        });
}

/// `ProfileSkeleton`: o formato do perfil em blocos cinza enquanto ele chega.
fn render_skeleton(ui: &mut egui::Ui, w: f32, uid: &str, close: &mut bool, open_site: &mut Option<String>) {
    let t = ui.input(|i| i.time) as f32;
    let pulse = 0.65 + 0.35 * (t * 2.0).sin().abs();
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    let block = ZINC_800.gamma_multiply(0.8 * pulse);
    card_frame(ui, Rounding::same(16.0), |ui| {
        ui.set_width(w - 2.0);
        let (banner, _) = ui.allocate_exact_size(vec2(w - 2.0, 128.0), Sense::hover());
        ui.painter().rect_filled(banner, Rounding { nw: 15.0, ne: 15.0, sw: 0.0, se: 0.0 }, block);
        let av = Rect::from_min_size(pos2(banner.left() + 24.0, banner.bottom() - 48.0), vec2(96.0, 96.0));
        ui.painter().rect_filled(av, Rounding::same(16.0), ZINC_950);
        ui.painter().rect_filled(av.shrink(4.0), Rounding::same(12.0), block);
        window_controls(ui, banner, Some(uid), close, open_site);
        ui.add_space(48.0);
        egui::Frame::none().inner_margin(egui::Margin { left: 24.0, right: 24.0, top: 12.0, bottom: 24.0 }).show(ui, |ui| {
            let full = ui.available_width();
            let bar = |ui: &mut egui::Ui, w: f32, h: f32, r: f32| {
                let (rr, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                ui.painter().rect_filled(rr, Rounding::same(r), block);
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    bar(ui, 176.0, 28.0, 6.0);
                    ui.add_space(8.0);
                    bar(ui, 112.0, 16.0, 6.0);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| bar(ui, 112.0, 36.0, 18.0));
            });
            ui.add_space(20.0);
            bar(ui, full, 16.0, 6.0);
            ui.add_space(8.0);
            bar(ui, full * 2.0 / 3.0, 16.0, 6.0);
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let cw = (full - 24.0) / 3.0;
                for _ in 0..3 {
                    bar(ui, cw, 74.0, 12.0);
                }
            });
            ui.add_space(20.0);
            bar(ui, 160.0, 12.0, 6.0);
        });
    });
}

#[derive(Clone, Copy)]
enum StatIcon {
    Clock,
    Mic,
    Screen,
}

/// `StatCard`: `rounded-xl border border-zinc-800 bg-zinc-950 p-4`, rotulo `text-xs font-medium
/// text-zinc-400` com icone 14 px, valor `mt-1.5 text-lg font-semibold tabular-nums`.
fn stat_card(ui: &mut egui::Ui, w: f32, icon: StatIcon, label: &str, secs: u64) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 74.0), Sense::hover());
    let p = ui.painter();
    p.rect(r, Rounding::same(12.0), ZINC_950, Stroke::new(1.0_f32, ZINC_800));
    let ic = pos2(r.left() + 16.0 + 7.0, r.top() + 16.0 + 8.0);
    match icon {
        StatIcon::Clock => svg_icon::paint_vb(p, "bs_clock", svg_icon::BS_CLOCK, (16.0, 16.0), ic, 14.0, ZINC_400),
        StatIcon::Mic => icons::paint_mic(p, ic, 14.0, ZINC_400, false),
        StatIcon::Screen => icons::paint_screen(p, ic, 14.0, ZINC_400),
    }
    let max_w = r.width() - 32.0 - 20.0;
    let g = ui.fonts(|f| f.layout_no_wrap(label.to_string(), medium(12.0), ZINC_400));
    let label = if g.size().x > max_w { elide(ui, label, max_w) } else { label.to_string() };
    p.text(pos2(r.left() + 16.0 + 14.0 + 6.0, ic.y), Align2::LEFT_CENTER, label, medium(12.0), ZINC_400);
    p.text(pos2(r.left() + 16.0, r.top() + 16.0 + 16.0 + 6.0), Align2::LEFT_TOP, format_duration_pt(secs), medium(18.0), ZINC_50);
}

fn elide(ui: &egui::Ui, s: &str, max_w: f32) -> String {
    let mut out: String = s.to_string();
    while !out.is_empty() && ui.fonts(|f| f.layout_no_wrap(format!("{out}…"), medium(12.0), ZINC_400).size().x) > max_w {
        out.pop();
    }
    format!("{}…", out.trim_end())
}

/// A etiqueta BOT do site (`BotTag`).
fn bot_tag(ui: &mut egui::Ui) {
    let g = ui.painter().layout_no_wrap("BOT".into(), FontId::proportional(10.0), Color32::WHITE);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 8.0, 16.0), Sense::hover());
    ui.painter().rect_filled(r, Rounding::same(4.0), Color32::from_rgb(88, 101, 242));
    ui.painter().galley(pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
}

/// `CopyIdButton`: `rounded-md px-1.5 py-0.5 font-medium hover:bg-zinc-500/10`, icone 14 px.
fn copy_id_button(ui: &mut egui::Ui, id: &str) {
    let key = egui::Id::new(("prof_copy_id", id));
    let copied_at: Option<f64> = ui.ctx().data(|d| d.get_temp(key));
    let now = ui.input(|i| i.time);
    let copied = copied_at.is_some_and(|t| now - t < 1.5);
    let label = if copied { "ID copiado" } else { "Copiar ID" };
    let font = medium(12.0);
    let tw = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), ZINC_600).size().x);
    let (r, resp) = ui.allocate_exact_size(vec2(6.0 + 14.0 + 4.0 + tw + 6.0, 22.0), Sense::click());
    let col = if resp.hovered() { ZINC_500 } else { ZINC_600 };
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(6.0), Color32::from_rgba_unmultiplied(113, 113, 122, 26));
    }
    let ic = pos2(r.left() + 6.0 + 7.0, r.center().y);
    if copied {
        svg_icon::paint(ui.painter(), "md_check", svg_icon::MD_CHECK, ic, 14.0, col);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    } else {
        svg_icon::paint(ui.painter(), "md_content_copy", svg_icon::MD_CONTENT_COPY, ic, 14.0, col);
    }
    ui.painter().text(pos2(r.left() + 6.0 + 14.0 + 4.0, r.center().y), Align2::LEFT_CENTER, label, font, col);
    if resp.on_hover_text(id).on_hover_cursor(CursorIcon::PointingHand).clicked() {
        ui.ctx().copy_text(id.to_string());
        ui.ctx().data_mut(|d| d.insert_temp(key, now));
    }
}

/// `SocialActions` (variante "buttons"): Mensagem e Ligar (com a modificacao de mensagens),
/// depois a amizade e Bloquear (com Amigos). Sem conta: os tres botoes desligados, com o motivo.
fn render_social_actions(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, uid: &str, display_name: &str) {
    use crate::ui::theme::{social_button, SocialStyle};
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if app.logged_account.is_none() {
            for (label, icon) in [
                ("Mensagem", ("md_chat_bubble_outline", svg_icon::MD_CHAT_BUBBLE_OUTLINE)),
                ("Ligar", ("md_call", svg_icon::MD_CALL)),
                ("Adicionar", ("md_person_add", svg_icon::MD_PERSON_ADD)),
            ] {
                let _ = social_button(ui, label, icon, SocialStyle::Outline, true);
            }
            return;
        }
        #[cfg(feature = "mod_amigos")]
        let blocked = crate::ui::friends_view::is_blocked(app, uid);
        #[cfg(not(feature = "mod_amigos"))]
        let blocked = false;
        #[cfg(feature = "mod_mensagens")]
        if !blocked && app.has_modification(crate::config::MOD_MENSAGENS) {
            let tok = app.config.account_token.clone();
            if social_button(ui, "Mensagem", ("md_chat_bubble_outline", svg_icon::MD_CHAT_BUBBLE_OUTLINE), SocialStyle::Outline, false) {
                app.open_dm_thread_route(uid, display_name, &ctx);
            }
            if social_button(ui, "Ligar", ("md_call", svg_icon::MD_CALL), SocialStyle::Call, false) {
                let dm = app.dm_mod.get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
                dm.start_call_to(uid, display_name, tok, &ctx);
            }
        }
        #[cfg(feature = "mod_amigos")]
        if app.amigos.is_some() {
            crate::ui::friends_view::render_profile_friend_action(app, ui, uid);
        }
        let _ = (blocked, display_name, &ctx, uid);
    });
    if app.logged_account.is_none() {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new("Você precisa criar uma conta para mandar mensagem, ligar ou adicionar.").size(12.0).color(ZINC_400));
            let link = ui.add(egui::Label::new(RichText::new("Criar conta").size(12.0).font(medium(12.0)).underline().color(ZINC_400)).sense(Sense::click()));
            if link.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                app.open_signup();
            }
        });
    }
}

/// `GuestProfileCard`: faixa `h-20` cinza, avatar 80 px `ring-4 ring-zinc-950` a `-mt-10`,
/// nome `text-xl font-semibold`, etiqueta "Convidado", o aviso e as acoes desligadas.
fn render_guest_card(ui: &mut egui::Ui, w: f32, name: &str, av_tex: Option<egui::TextureId>, close: &mut bool) {
    card_frame(ui, Rounding::same(16.0), |ui| {
        ui.set_width(w - 2.0);
        let (band, _) = ui.allocate_exact_size(vec2(w - 2.0, 80.0), Sense::hover());
        paint_gradient(ui.painter(), band, ZINC_900, ZINC_800, 90.0, 1.0);
        let mut no_site = None;
        window_controls(ui, band, None, close, &mut no_site);
        let av = Rect::from_min_size(pos2(band.left() + 24.0, band.bottom() - 40.0), vec2(80.0, 80.0));
        ui.painter().circle_filled(av.center(), 44.0, ZINC_950);
        match av_tex {
            Some(t) => icons::paint_circular_avatar(ui.painter(), av, t, Stroke::NONE),
            None => {
                ui.painter().circle_filled(av.center(), 40.0, avatar_color_for(name));
                let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                ui.painter().text(av.center(), Align2::CENTER_CENTER, initial, FontId::proportional(32.0), Color32::WHITE);
            }
        }
        ui.add_space(40.0);
        egui::Frame::none().inner_margin(egui::Margin { left: 24.0, right: 24.0, top: 12.0, bottom: 24.0 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(egui::Label::new(RichText::new(name).font(medium(20.0)).color(ZINC_50)).truncate());
                // `rounded-full border border-zinc-700 px-2 py-0.5 text-xs font-medium text-zinc-400`
                let font = medium(12.0);
                let tw = ui.fonts(|f| f.layout_no_wrap("Convidado".into(), font.clone(), ZINC_400).size().x);
                let (r, _) = ui.allocate_exact_size(vec2(8.0 + 14.0 + 4.0 + tw + 8.0, 22.0), Sense::hover());
                ui.painter().rect_stroke(r, Rounding::same(11.0), Stroke::new(1.0_f32, ZINC_700));
                svg_icon::paint(ui.painter(), "md_person_outline", svg_icon::MD_PERSON_OUTLINE, pos2(r.left() + 8.0 + 7.0, r.center().y), 14.0, ZINC_400);
                ui.painter().text(pos2(r.left() + 8.0 + 14.0 + 4.0, r.center().y), Align2::LEFT_CENTER, "Convidado", font, ZINC_400);
            });
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new("Está na sala sem uma conta, então não tem perfil, histórico nem tempo registrado.").size(14.0).color(ZINC_400),
                )
                .wrap(),
            );
            ui.add_space(20.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                use crate::ui::theme::{social_button, SocialStyle};
                for (label, icon) in [
                    ("Mensagem", ("md_chat_bubble_outline", svg_icon::MD_CHAT_BUBBLE_OUTLINE)),
                    ("Ligar", ("md_call", svg_icon::MD_CALL)),
                    ("Adicionar", ("md_person_add", svg_icon::MD_PERSON_ADD)),
                ] {
                    let r = ui.scope(|ui| social_button(ui, label, icon, SocialStyle::Outline, true)).response;
                    r.on_hover_text(format!("{} precisa criar uma conta para isso", name));
                }
            });
        });
    });
}

/// "12 de março de 2025" (`toLocaleDateString` pt-BR, `day numeric, month long, year numeric`).
fn member_since(created_at: u64) -> String {
    if created_at == 0 {
        return "—".into();
    }
    let secs = if created_at > 100_000_000_000 { created_at / 1000 } else { created_at } as i64;
    // Dias desde 1970-01-01 -> data civil (algoritmo de Howard Hinnant), no fuso -03:00.
    let days = (secs - 3 * 3600).div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    const MONTHS: [&str; 12] = [
        "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro",
    ];
    format!("{} de {} de {}", d, MONTHS[(m - 1) as usize], y)
}

fn presence_color(state: &str) -> Option<Color32> {
    match state {
        "online" => Some(EMERALD_500),
        "away" => Some(Color32::from_rgb(14, 165, 233)),
        "background" => Some(AMBER_400),
        _ => None,
    }
}

fn parse_hex_color(s: &str) -> Option<Color32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        return Some(Color32::from_rgb(r, g, b));
    }
    if hex.len() == 3 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        return Some(Color32::from_rgb(r, g, b));
    }
    None
}

fn parse_css_gradient_banner(raw: &str) -> Option<(Color32, Color32, f32, f32)> {
    let t = raw.trim();
    if !t.to_ascii_lowercase().contains("linear-gradient(") {
        return None;
    }
    let inner = t.split_once('(')?.1.rsplit_once(')')?.0;
    let mut angle = 135.0_f32;
    let mut stops: Vec<(Color32, Option<f32>)> = Vec::new();
    for part in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let low = part.to_ascii_lowercase();
        if low.ends_with("deg") {
            if let Ok(deg) = low.trim_end_matches("deg").trim().parse::<f32>() {
                angle = deg;
            }
            continue;
        }
        if let Some(col) = part.split_whitespace().find(|tok| tok.starts_with('#')).and_then(parse_hex_color) {
            let pct = part
                .split_whitespace()
                .find(|tok| tok.ends_with('%'))
                .and_then(|tok| tok.trim_end_matches('%').parse::<f32>().ok())
                .map(|p| (p / 100.0).max(0.2));
            stops.push((col, pct));
        }
    }
    if stops.len() >= 2 {
        let end = stops.last().unwrap().1.unwrap_or(1.0);
        Some((stops[0].0, stops.last().unwrap().0, angle, end))
    } else {
        None
    }
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// `linear-gradient(<angle>deg, from 0%, to <end*100>%)` num retangulo (cantos de cima redondos
/// ficam por conta do recorte do cartao).
fn paint_gradient(p: &egui::Painter, rect: Rect, from: Color32, to: Color32, angle_deg: f32, end: f32) {
    let rad = angle_deg.to_radians();
    let (dx, dy) = (rad.sin(), -rad.cos());
    let half = (dx.abs() + dy.abs()) * 0.5;
    let span = (half * 2.0 * end.max(0.4)).max(0.1);
    let at = |nx: f32, ny: f32| lerp(from, to, ((nx - 0.5) * dx + (ny - 0.5) * dy + half) / span);
    let mut mesh = egui::Mesh::default();
    let uv = egui::epaint::WHITE_UV;
    for (pos, c) in [
        (rect.left_top(), at(0.0, 0.0)),
        (rect.right_top(), at(1.0, 0.0)),
        (rect.right_bottom(), at(1.0, 1.0)),
        (rect.left_bottom(), at(0.0, 1.0)),
    ] {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: c });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::{member_since, parse_css_gradient_banner};
    use egui::Color32;

    #[test]
    fn test_parse_css_gradient_banner_and_default_avatar_asset() {
        let parsed = parse_css_gradient_banner("linear-gradient(135deg, #18181b 0%, #10b981 140%)").expect("css gradient");
        assert_eq!(parsed.0, Color32::from_rgb(24, 24, 27));
        assert_eq!(parsed.1, Color32::from_rgb(16, 185, 129));
        assert!((parsed.2 - 135.0).abs() < 0.01);
        assert!((parsed.3 - 1.4).abs() < 0.01);

        let av_bytes = include_bytes!("../../assets/default_avatar_01.png");
        let (w, h, rgba) = crate::media::image_decode::decode_image_to_rgba(av_bytes, 128, 128).expect("default avatar png must decode via WIC");
        assert_eq!((w, h), (128, 128));
        assert_eq!(rgba.len(), 128 * 128 * 4);
    }

    #[test]
    fn member_since_like_the_site() {
        // 2025-03-12T15:00:00Z
        assert_eq!(member_since(1_741_791_600_000), "12 de março de 2025");
        assert_eq!(member_since(1_741_791_600), "12 de março de 2025");
        assert_eq!(member_since(0), "—");
    }
}
