//! Interface da modificacao "Loja de cosmeticos": Loja de Pontos (cores de nome,
//! banner e molduras com previa ao vivo e confirmacao em 2 cliques).

use std::collections::{HashMap, HashSet};

use egui::{
    vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, Mesh, Rect, RichText, Rounding,
    Sense, Shape, Stroke, Vec2,
};
use tokio::sync::mpsc;

use crate::app::GoLiveLiteApp;
use crate::net::protocol::format_points_br;
use crate::net::store::{
    extract_css_colors, rarity_label_and_rgb, shelf_title_pt, spawn_buy_cosmetic,
    spawn_equip_cosmetic, spawn_load_store, visible_in_store, CosmeticProduct, StoreEvent,
};
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BG_TILE, BORDER_SUBTLE,
    EMERALD, EMERALD_BRIGHT, GOLD, INDIGO, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreTab {
    NameColor,
    ProfileColor,
    AvatarDecoration,
}

impl StoreTab {
    fn kind_str(self) -> &'static str {
        match self {
            StoreTab::NameColor => "name_color",
            StoreTab::ProfileColor => "profile_color",
            StoreTab::AvatarDecoration => "avatar_decoration",
        }
    }
}

pub struct StoreState {
    pub open: bool,
    pub tab: StoreTab,
    pub owned_only: bool,
    pub selected_id: Option<String>,
    pub confirm_buy_id: Option<String>,
    pub catalog: Vec<CosmeticProduct>,
    pub owned: HashSet<String>,
    pub equipped_name: Option<String>,
    pub equipped_profile: Option<String>,
    pub equipped_deco: Option<String>,
    pub loading: bool,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    pub needs_account_sync: bool,
    tx: mpsc::UnboundedSender<StoreEvent>,
    rx: mpsc::UnboundedReceiver<StoreEvent>,
}

impl StoreState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            tab: StoreTab::NameColor,
            owned_only: false,
            selected_id: None,
            confirm_buy_id: None,
            catalog: Vec::new(),
            owned: HashSet::new(),
            equipped_name: None,
            equipped_profile: None,
            equipped_deco: None,
            loading: false,
            status_msg: None,
            error_msg: None,
            needs_account_sync: false,
            tx,
            rx,
        }
    }

    pub fn open_with_tab(&mut self, tab: StoreTab, token: Option<String>, ctx: &egui::Context) {
        self.open = true;
        self.tab = tab;
        self.confirm_buy_id = None;
        self.refresh(token, ctx);
    }

    pub fn refresh(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.loading = true;
        self.error_msg = None;
        spawn_load_store(token, self.tx.clone(), ctx.clone());
    }

    pub fn drain_events(&mut self, app: &mut GoLiveLiteApp) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                StoreEvent::CatalogLoaded(res) => {
                    self.loading = false;
                    match res {
                        Ok(data) => {
                            self.catalog = data.catalog;
                            self.owned = data.owned_cosmetics.into_iter().collect();
                            self.equipped_name = data.equipped_name_color;
                            self.equipped_profile = data.equipped_profile_color;
                            self.equipped_deco = data.equipped_avatar_decoration;
                        }
                        Err(e) => self.error_msg = Some(e),
                    }
                }
                StoreEvent::CosmeticBought { product_id, res } => {
                    self.loading = false;
                    self.confirm_buy_id = None;
                    match res {
                        Ok(bought) => {
                            self.owned = bought.owned_cosmetics.into_iter().collect();
                            self.owned.insert(product_id);
                            self.equipped_name = bought.equipped_name_color.clone();
                            self.equipped_profile = bought.equipped_profile_color.clone();
                            self.equipped_deco = bought.equipped_avatar_decoration.clone();
                            if let Some(ref mut acc) = app.logged_account {
                                acc.points = bought.points;
                                acc.equipped_name_color = bought.equipped_name_color;
                                acc.equipped_profile_color = bought.equipped_profile_color;
                                acc.equipped_avatar_decoration = bought.equipped_avatar_decoration;
                            }
                            self.needs_account_sync = true;
                            self.status_msg = Some("Cosmético comprado e equipado!".to_string());
                            self.error_msg = None;
                        }
                        Err(e) => self.error_msg = Some(e),
                    }
                }
                StoreEvent::CosmeticEquipped(res) => {
                    self.loading = false;
                    match res {
                        Ok((n, p, d)) => {
                            self.equipped_name = n.clone();
                            self.equipped_profile = p.clone();
                            self.equipped_deco = d.clone();
                            if let Some(ref mut acc) = app.logged_account {
                                acc.equipped_name_color = n;
                                acc.equipped_profile_color = p;
                                acc.equipped_avatar_decoration = d;
                            }
                            self.needs_account_sync = true;
                            self.status_msg = Some("Visual atualizado na conta e na sala!".to_string());
                            self.error_msg = None;
                        }
                        Err(e) => self.error_msg = Some(e),
                    }
                }
            }
        }
    }
}

fn color_or_first(raw: &str, fallback: Color32) -> Color32 {
    extract_css_colors(raw)
        .into_iter()
        .next()
        .map(|[r, g, b]| Color32::from_rgb(r, g, b))
        .unwrap_or(fallback)
}

fn paint_css_swatch(painter: &egui::Painter, rect: Rect, raw: &str, rounding: f32) {
    let cols = extract_css_colors(raw);
    if cols.len() >= 2 {
        let [r1, g1, b1] = cols[0];
        let [r2, g2, b2] = cols[cols.len() - 1];
        let c1 = Color32::from_rgb(r1, g1, b1);
        let c2 = Color32::from_rgb(r2, g2, b2);
        let mut mesh = Mesh::default();
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(rect.left_top(), c1);
        mesh.colored_vertex(rect.right_top(), c2);
        mesh.colored_vertex(rect.right_bottom(), c2);
        mesh.colored_vertex(rect.left_bottom(), c1);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
        painter.add(Shape::mesh(mesh));
        painter.rect_stroke(rect, Rounding::same(rounding), Stroke::new(1.0_f32, BORDER_SUBTLE));
    } else if let Some([r, g, b]) = cols.first().copied() {
        painter.rect_filled(rect, Rounding::same(rounding), Color32::from_rgb(r, g, b));
    } else {
        painter.rect_filled(rect, Rounding::same(rounding), INDIGO);
    }
}

pub fn render_store_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_LOJA) {
        return;
    }
    let is_open = app.store_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    if let Some(mut st) = app.store_mod.take() {
        st.drain_events(app);
        if st.needs_account_sync {
            st.needs_account_sync = false;
            app.refresh_account_and_ws();
            app.refresh_logged_account_and_ws(ctx);
        }
        app.store_mod = Some(st);
    }

    let token = app.config.account_token.clone();
    let logged_in = token.is_some();
    let display_name = app.effective_name().to_string();
    let self_av_raw = app.logged_account.as_ref().and_then(|a| a.avatar_url.clone());
    let (self_av_square, _) = crate::ui::icons::parse_avatar_fragments(self_av_raw.as_deref());
    let self_av_tex = app.resolve_and_load_avatar(self_av_raw.as_deref());
    let points = app
        .logged_account
        .as_ref()
        .map(|a| a.points)
        .unwrap_or(app.guest_points);

    // Pre-carrega texturas SVG/PNG de molduras antes de emprestar `store_mod` mutavelmente
    let mut deco_textures: HashMap<String, egui::TextureId> = HashMap::new();
    let deco_urls: Vec<String> = app
        .store_mod
        .as_ref()
        .map(|st| {
            let mut v: Vec<String> = st
                .catalog
                .iter()
                .filter(|c| c.kind == "avatar_decoration" && !c.value.trim().is_empty())
                .map(|c| c.value.clone())
                .collect();
            if let Some(ref eq) = st.equipped_deco {
                v.push(eq.clone());
            }
            v
        })
        .unwrap_or_default();
    for u in deco_urls {
        if !deco_textures.contains_key(&u) {
            if let Some(tid) = app.resolve_and_load_image(&u, 128) {
                deco_textures.insert(u, tid);
            }
        }
    }

    let mut open = true;
    let mut trigger_refresh = false;
    let mut open_pro_page = false;
    let mut buy_id: Option<String> = None;
    let mut equip_req: Option<(Option<String>, String)> = None;

    centered_movable_window("Loja de Cosméticos", "golive_store_modal", ctx, Vec2::new(780.0, 600.0))
        .open(&mut open)
        .resizable(true)
        .default_size(Vec2::new(780.0, 600.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(14.0))
                .inner_margin(egui::Margin::same(14.0)),
        )
        .show(ctx, |ui| {
            let Some(ref mut st) = app.store_mod else {
                return;
            };
            ui.spacing_mut().item_spacing.y = 8.0;

            // Barra superior: abas + pontos + Planos Pro + Atualizar
            ui.horizontal_wrapped(|ui| {
                for (tab, label) in [
                    (StoreTab::NameColor, "Cor do Nome"),
                    (StoreTab::ProfileColor, "Cor do Banner"),
                    (StoreTab::AvatarDecoration, "Molduras"),
                ] {
                    let sel = st.tab == tab;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(label)
                                    .size(12.0)
                                    .semibold()
                                    .color(if sel { Color32::WHITE } else { TEXT_SECONDARY }),
                            )
                            .fill(if sel { BG_ELEVATED } else { Color32::TRANSPARENT })
                            .stroke(if sel { Stroke::new(1.0_f32, BORDER_SUBTLE) } else { Stroke::NONE })
                            .rounding(Rounding::same(7.0))
                            .min_size(Vec2::new(104.0, 29.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        st.tab = tab;
                        st.selected_id = None;
                        st.confirm_buy_id = None;
                        st.error_msg = None;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Atualizar").clicked() {
                        trigger_refresh = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Planos Pro")
                                    .size(11.5)
                                    .semibold()
                                    .color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(37, 99, 235))
                            .rounding(Rounding::same(7.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_pro_page = true;
                    }
                    ui.label(
                        RichText::new(format!("{} pts", format_points_br(points)))
                            .size(12.5)
                            .semibold()
                            .color(GOLD),
                    );
                });
            });

            if let Some(ref err) = st.error_msg {
                ui.label(RichText::new(err).size(12.0).color(RED));
            } else if let Some(ref msg) = st.status_msg {
                ui.label(RichText::new(msg).size(12.0).color(EMERALD_BRIGHT));
            }

            if !logged_in {
                ui.label(
                    RichText::new("Entre na sua conta para comprar e equipar cosméticos com seus pontos.")
                        .size(12.0)
                        .color(GOLD),
                );
            }

            // Previa ao vivo real
            let kind = st.tab.kind_str();
            let selected_item = st
                .selected_id
                .as_deref()
                .and_then(|id| st.catalog.iter().find(|p| p.id == id && p.kind == kind))
                .cloned();
            let preview_banner = if st.tab == StoreTab::ProfileColor {
                selected_item
                    .as_ref()
                    .map(|p| p.value.as_str())
                    .or(st.equipped_profile.as_deref())
                    .unwrap_or("linear-gradient(135deg, #27272a 0%, #10b981 100%)")
            } else {
                st.equipped_profile
                    .as_deref()
                    .unwrap_or("linear-gradient(135deg, #27272a 0%, #10b981 100%)")
            };
            let preview_name_raw = if st.tab == StoreTab::NameColor {
                selected_item
                    .as_ref()
                    .map(|p| p.value.as_str())
                    .or(st.equipped_name.as_deref())
            } else {
                st.equipped_name.as_deref()
            };
            let deco_active = if st.tab == StoreTab::AvatarDecoration {
                selected_item.as_ref().map(|p| p.value.as_str()).or(st.equipped_deco.as_deref())
            } else {
                st.equipped_deco.as_deref()
            };
            let deco_tex = deco_active.and_then(|v| deco_textures.get(v).copied());
            let deco_col = deco_active
                .map(|v| color_or_first(v, EMERALD_BRIGHT))
                .unwrap_or(BORDER_SUBTLE);

            egui::Frame::none()
                .fill(BG_TILE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    let w = ui.available_width();
                    let (banner_rect, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
                    paint_css_swatch(ui.painter(), banner_rect, preview_banner, 10.0);

                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        let (av_r, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
                        if let Some(tid) = self_av_tex {
                            crate::ui::icons::paint_avatar_shaped_and_decorated(
                                ui.painter(),
                                av_r,
                                tid,
                                self_av_square,
                                deco_tex,
                                if deco_tex.is_some() { Stroke::NONE } else { Stroke::new(1.8_f32, deco_col) },
                            );
                        } else {
                            ui.painter().circle_filled(av_r.center(), 18.0, BG_ELEVATED);
                            ui.painter().circle_stroke(av_r.center(), 19.0, Stroke::new(2.0_f32, deco_col));
                            ui.painter().text(
                                av_r.center(),
                                Align2::CENTER_CENTER,
                                display_name.chars().next().unwrap_or('?').to_uppercase().to_string(),
                                FontId::proportional(15.0),
                                TEXT_PRIMARY,
                            );
                            if let Some(dt) = deco_tex {
                                let dr = Rect::from_center_size(av_r.center(), av_r.size() * 1.24);
                                ui.painter().image(dt, dr, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                            }
                        }
                        ui.vertical(|ui| {
                            let (job, glow) = crate::ui::icons::styled_name_layout_job(
                                &display_name,
                                FontId::new(15.0, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into())),
                                preview_name_raw,
                                TEXT_PRIMARY,
                            );
                            let g = ui.fonts(|f| f.layout_job(job));
                            let (nr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            if let Some(gc) = glow {
                                let sh = ui.fonts(|f| f.layout_no_wrap(display_name.clone(), FontId::new(15.0, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into())), Color32::from_rgba_unmultiplied(gc.r(), gc.g(), gc.b(), 72)));
                                ui.painter().galley(nr.min + vec2(0.0, 1.0), sh, gc);
                            }
                            ui.painter().galley(nr.min, g, TEXT_PRIMARY);

                            let subtitle = selected_item
                                .as_ref()
                                .map(|s| format!("Prévia: {}", s.label))
                                .unwrap_or_else(|| "Clique em um item abaixo para testar antes de comprar".to_string());
                            ui.label(RichText::new(subtitle).size(11.0).color(TEXT_MUTED));
                        });
                        if let Some(ref sel) = selected_item {
                            let (rarity, [rr, rg, rb]) = rarity_label_and_rgb(sel.price);
                            let rc = Color32::from_rgb(rr, rg, rb);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(10.0);
                                ui.label(RichText::new(format!("[{rarity}]")).size(11.5).semibold().color(rc));
                                if !st.owned.contains(&sel.id) && sel.price > 0 {
                                    let ratio = (points as f32 / sel.price as f32).clamp(0.0, 1.0);
                                    let (bar_r, _) = ui.allocate_exact_size(vec2(96.0, 8.0), Sense::hover());
                                    ui.painter().rect_filled(bar_r, Rounding::same(4.0), BG_ELEVATED);
                                    let fill_r = Rect::from_min_size(bar_r.min, vec2(bar_r.width() * ratio, bar_r.height()));
                                    ui.painter().rect_filled(fill_r, Rounding::same(4.0), if ratio >= 1.0 { EMERALD } else { GOLD });
                                }
                            });
                        }
                    });
                    ui.add_space(6.0);
                });

            let equipped_val = match st.tab {
                StoreTab::NameColor => st.equipped_name.as_deref(),
                StoreTab::ProfileColor => st.equipped_profile.as_deref(),
                StoreTab::AvatarDecoration => st.equipped_deco.as_deref(),
            };

            ui.horizontal(|ui| {
                if logged_in {
                    if ui.selectable_label(!st.owned_only, "Todos").clicked() {
                        st.owned_only = false;
                    }
                    if ui.selectable_label(st.owned_only, "Meus itens").clicked() {
                        st.owned_only = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if logged_in && equipped_val.is_some() && ui.small_button("Voltar ao padrão").clicked() {
                        equip_req = Some((None, kind.to_string()));
                    }
                });
            });

            ui.separator();

            // Prateleiras em ordem curada (fiel ao site)
            const SHELF_ORDER: &[&str] = &[
                "Aniversário & Especiais",
                "Animados",
                "Degradês",
                "Molduras",
                "Padrões",
                "Cores sólidas",
                "Coleção",
            ];
            let owned_snapshot = st.owned.clone();
            let filtered: Vec<CosmeticProduct> = st
                .catalog
                .iter()
                .filter(|c| c.kind == kind)
                .filter(|c| {
                    if st.owned_only {
                        owned_snapshot.contains(&c.id)
                    } else {
                        visible_in_store(c, &owned_snapshot)
                    }
                })
                .cloned()
                .collect();

            let mut shelves: Vec<(&'static str, Vec<CosmeticProduct>)> = Vec::new();
            for &lbl in SHELF_ORDER {
                let mut list: Vec<CosmeticProduct> = filtered
                    .iter()
                    .filter(|item| shelf_title_pt(kind, item.collection.as_deref().unwrap_or("")) == lbl)
                    .cloned()
                    .collect();
                if !list.is_empty() {
                    list.sort_by(|a, b| a.price.cmp(&b.price).then_with(|| a.label.cmp(&b.label)));
                    shelves.push((lbl, list));
                }
            }

            egui::ScrollArea::vertical()
                .id_salt("store_shop_scroll")
                .show(ui, |ui| {
                    if shelves.is_empty() {
                        ui.label(
                            RichText::new(if st.loading {
                                "Carregando catálogo..."
                            } else if st.owned_only {
                                "Você ainda não comprou nenhum item desta categoria."
                            } else {
                                "Nenhum cosmético disponível."
                            })
                            .size(12.5)
                            .color(TEXT_MUTED),
                        );
                        return;
                    }

                    let cols = if ui.available_width() >= 680.0 { 3 } else { 2 };
                    let gap = 8.0_f32;
                    let card_w = ((ui.available_width() - gap * (cols as f32 - 1.0) - 6.0) / cols as f32).max(160.0);

                    for (shelf_name, items) in shelves {
                        ui.label(
                            RichText::new(shelf_name.to_uppercase())
                                .size(10.5)
                                .semibold()
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);

                        for chunk in items.chunks(cols) {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for item in chunk {
                                    let is_owned = st.owned.contains(&item.id);
                                    let is_equipped = equipped_val == Some(item.value.as_str());
                                    let is_selected = st.selected_id.as_deref() == Some(item.id.as_str());
                                    let (rarity, [rr, rg, rb]) = rarity_label_and_rgb(item.price);
                                    let rarity_col = Color32::from_rgb(rr, rg, rb);

                                    egui::Frame::none()
                                        .fill(BG_TILE)
                                        .stroke(Stroke::new(
                                            if is_equipped || is_selected { 1.5_f32 } else { 1.0_f32 },
                                            if is_equipped {
                                                EMERALD
                                            } else if is_selected {
                                                Color32::from_rgb(59, 130, 246)
                                            } else {
                                                BORDER_SUBTLE
                                            },
                                        ))
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(egui::Margin::same(10.0))
                                        .show(ui, |ui| {
                                            ui.set_width(card_w - 22.0);
                                            ui.set_min_height(96.0);
                                            let prev_clicked = ui.horizontal(|ui| {
                                                let (sw_rect, sw_r) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                                                if item.kind == "profile_color" {
                                                    paint_css_swatch(ui.painter(), sw_rect, &item.value, 6.0);
                                                } else if item.kind == "avatar_decoration" {
                                                    ui.painter().circle_filled(sw_rect.center(), 14.0, BG_ELEVATED);
                                                    if let Some(&dtid) = deco_textures.get(&item.value) {
                                                        ui.painter().image(
                                                            dtid,
                                                            Rect::from_center_size(sw_rect.center(), vec2(38.0, 38.0)),
                                                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                                            Color32::WHITE,
                                                        );
                                                    } else {
                                                        ui.painter().circle_stroke(sw_rect.center(), 14.0, Stroke::new(2.0_f32, rarity_col));
                                                    }
                                                } else {
                                                    let sw_col = color_or_first(&item.value, INDIGO);
                                                    ui.painter().circle_filled(sw_rect.center(), 14.0, sw_col);
                                                    ui.painter().circle_stroke(sw_rect.center(), 14.0, Stroke::new(1.5_f32, rarity_col));
                                                }
                                                ui.vertical(|ui| {
                                                    if item.kind == "name_color" {
                                                        let (job, _) = crate::ui::icons::styled_name_layout_job(
                                                            &item.label,
                                                            FontId::new(12.5, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into())),
                                                            Some(&item.value),
                                                            TEXT_PRIMARY,
                                                        );
                                                        ui.add(egui::Label::new(job).truncate());
                                                    } else {
                                                        ui.add(egui::Label::new(RichText::new(&item.label).size(12.5).semibold().color(TEXT_PRIMARY)).truncate());
                                                    }
                                                    ui.label(RichText::new(format!("{rarity} • {} pts", format_points_br(item.price))).size(10.5).color(rarity_col));
                                                });
                                                sw_r.on_hover_cursor(CursorIcon::PointingHand).clicked()
                                            }).inner;
                                            if prev_clicked {
                                                st.selected_id = Some(item.id.clone());
                                                if st.confirm_buy_id.as_deref() != Some(item.id.as_str()) {
                                                    st.confirm_buy_id = None;
                                                }
                                            }
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                if ui.small_button("Testar").clicked() {
                                                    st.selected_id = Some(item.id.clone());
                                                    st.confirm_buy_id = None;
                                                }
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if is_equipped {
                                                        if ui.add_enabled(logged_in && !st.loading, egui::Button::new("Desequipar")).clicked() {
                                                            equip_req = Some((None, item.kind.clone()));
                                                        }
                                                    } else if is_owned {
                                                        if ui.add_enabled(logged_in && !st.loading, egui::Button::new("Equipar").fill(EMERALD)).clicked() {
                                                            equip_req = Some((Some(item.id.clone()), item.kind.clone()));
                                                        }
                                                    } else if item.for_sale {
                                                        let can_afford = logged_in && points >= item.price && !st.loading;
                                                        let confirming = st.confirm_buy_id.as_deref() == Some(item.id.as_str());
                                                        if confirming {
                                                            if ui.small_button("Cancelar").clicked() {
                                                                st.confirm_buy_id = None;
                                                            }
                                                            if ui.add_enabled(can_afford, egui::Button::new("Confirmar?").fill(EMERALD)).clicked() {
                                                                buy_id = Some(item.id.clone());
                                                            }
                                                        } else {
                                                            let lbl = format!("Comprar ({})", format_points_br(item.price));
                                                            if ui.add_enabled(can_afford, egui::Button::new(lbl)).clicked() {
                                                                st.selected_id = Some(item.id.clone());
                                                                st.confirm_buy_id = Some(item.id.clone());
                                                            }
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                }
                            });
                            ui.add_space(6.0);
                        }
                        ui.add_space(8.0);
                    }
                });
        });

    if let Some(ref mut st) = app.store_mod {
        if !open || open_pro_page {
            st.open = false;
        }
        if trigger_refresh {
            st.refresh(token.clone(), ctx);
        }
        if let (Some(pid), Some(tok)) = (buy_id, token.clone()) {
            st.loading = true;
            st.error_msg = None;
            st.status_msg = Some("Processando compra...".to_string());
            spawn_buy_cosmetic(pid, tok, st.tx.clone(), ctx.clone());
        }
        if let (Some((pid, ttype)), Some(tok)) = (equip_req, token) {
            st.loading = true;
            st.error_msg = None;
            st.status_msg = Some("Aplicando cosmético...".to_string());
            spawn_equip_cosmetic(pid, ttype, tok, st.tx.clone(), ctx.clone());
        }
    }

    if open_pro_page {
        app.open_pro_page(ctx);
    }
}
