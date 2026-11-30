//! Interface da modificacao "Temas": Oficina de Temas, Meus Temas, Editor ao vivo e Seletor da Sala.

use std::collections::HashMap;

use egui::{Rect, pos2, vec2, Align, Color32, CursorIcon, Layout, RichText, Rounding, Sense, Stroke, Vec2};
use tokio::sync::mpsc;

use crate::app::GoLiveLiteApp;
use crate::net::protocol::format_points_br;
use crate::net::themes::{
    parse_hex_color32, spawn_apply_personal_theme, spawn_buy_theme, spawn_delete_theme,
    spawn_fetch_mine_and_owned, spawn_fetch_theme_by_id, spawn_fetch_workshop, spawn_like_theme,
    spawn_save_theme, RoomTheme, RoomThemeBackground, RoomThemeGradient, RoomThemeSpec,
    ThemesEvent, WorkshopPriceFilter, WorkshopSort,
};
use crate::ui::theme::{
    apply_golive_theme, centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BG_TILE,
    BORDER_SUBTLE, EMERALD, EMERALD_BRIGHT, GOLD, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemesTab {
    Discover,
    Mine,
    Owned,
    Editor,
}

pub struct ThemesState {
    pub open: bool,
    pub tab: ThemesTab,
    pub sort: WorkshopSort,
    pub price_filter: WorkshopPriceFilter,
    pub search_query: String,
    pub workshop: Vec<RoomTheme>,
    pub mine: Vec<RoomTheme>,
    pub owned: Vec<RoomTheme>,
    pub cache: HashMap<String, RoomTheme>,
    pub active_spec: Option<RoomThemeSpec>,
    pub preview_spec: Option<RoomThemeSpec>,
    pub applied_theme_key: Option<String>,
    /// O id cuja paleta esta em `active_spec` (e o ultimo pedido a API, para nao repetir).
    pub active_id: Option<String>,
    pub requested_id: Option<String>,
    /// "Usar este tema" deu certo: o app copia para a conta (`roomThemeId`).
    pub applied_personal: Option<Option<String>>,
    /// O editor aberto (na sala, que mostra o tema ao vivo).
    pub editor_open: bool,
    /// "Visualizar tema": o tema e a sala aberta so para ve-lo.
    pub view_theme_id: Option<String>,
    pub view_room: Option<String>,
    /// O dialogo de temas na sala (`ThemeHubDialog`) e a pre-visualizacao (so para quem ve).
    pub hub_open: bool,
    pub hub_room_tab: bool,
    pub hub_mine: bool,
    pub hub_query: String,
    pub preview_id: Option<String>,
    pub loading: bool,
    pub bought_needs_refresh: bool,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,

    // Editor
    pub edit_id: Option<String>,
    pub edit_name: String,
    pub edit_desc: String,
    pub edit_spec: RoomThemeSpec,
    pub edit_published: bool,
    pub edit_price: String,

    tx: mpsc::UnboundedSender<ThemesEvent>,
    rx: mpsc::UnboundedReceiver<ThemesEvent>,
}

impl ThemesState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            tab: ThemesTab::Discover,
            sort: WorkshopSort::Trending,
            price_filter: WorkshopPriceFilter::All,
            search_query: String::new(),
            workshop: Vec::new(),
            mine: Vec::new(),
            owned: Vec::new(),
            cache: HashMap::new(),
            active_spec: None,
            preview_spec: None,
            applied_theme_key: None,
            active_id: None,
            requested_id: None,
            applied_personal: None,
            editor_open: false,
            view_theme_id: None,
            view_room: None,
            hub_open: false,
            hub_room_tab: false,
            hub_mine: false,
            hub_query: String::new(),
            preview_id: None,
            loading: false,
            bought_needs_refresh: false,
            status_msg: None,
            error_msg: None,
            edit_id: None,
            edit_name: String::new(),
            edit_desc: String::new(),
            edit_spec: RoomThemeSpec::default(),
            edit_published: false,
            edit_price: "0".to_string(),
            tx,
            rx,
        }
    }

    /// Abre o editor com um tema seu (ou vazio, para um novo).
    pub fn open_editor(&mut self, theme: Option<&RoomTheme>) {
        self.editor_open = true;
        self.status_msg = None;
        self.error_msg = None;
        match theme {
            Some(t) => {
                self.edit_id = Some(t.id.clone());
                self.edit_name = t.name.clone();
                self.edit_desc = t.description.clone();
                self.edit_spec = t.spec.clone();
                self.edit_published = t.published;
                self.edit_price = t.price.to_string();
            }
            None => {
                self.edit_id = None;
                self.edit_name.clear();
                self.edit_desc.clear();
                self.edit_spec = RoomThemeSpec::default();
                self.edit_published = false;
                self.edit_price = "0".to_string();
            }
        }
    }

    /// O botao de temas da sala: o dialogo por cima da sala.
    pub fn open_hub(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.hub_open = true;
        self.error_msg = None;
        self.refresh_all(token, ctx);
    }

    pub fn open_workshop(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.open = true;
        self.error_msg = None;
        self.refresh_all(token, ctx);
    }

    pub fn refresh_all(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.loading = true;
        spawn_fetch_workshop(
            self.sort,
            self.search_query.clone(),
            self.price_filter,
            token.clone(),
            self.tx.clone(),
            ctx.clone(),
        );
        if token.is_some() {
            spawn_fetch_mine_and_owned(token, self.tx.clone(), ctx.clone());
        }
    }



    pub fn clear_preview(&mut self) {
        self.preview_spec = None;
    }

    pub fn drain_and_apply(&mut self, app_config: &mut crate::config::AppConfig, ctx: &egui::Context, active_wanted_id: Option<&str>) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ThemesEvent::WorkshopLoaded(res) => {
                    self.loading = false;
                    match res {
                        Ok(list) => {
                            for t in &list {
                                self.cache.insert(t.id.clone(), t.clone());
                            }
                            self.workshop = list;
                        }
                        Err(e) => self.error_msg = Some(e),
                    }
                }
                ThemesEvent::MineLoaded(Ok(list)) => {
                    for t in &list {
                        self.cache.insert(t.id.clone(), t.clone());
                    }
                    self.mine = list;
                }
                ThemesEvent::MineLoaded(Err(_)) => {}
                ThemesEvent::OwnedLoaded(Ok(list)) => {
                    for t in &list {
                        self.cache.insert(t.id.clone(), t.clone());
                    }
                    self.owned = list;
                }
                ThemesEvent::OwnedLoaded(Err(_)) => {}
                ThemesEvent::ActiveThemeLoaded(Some(t)) => {
                    self.cache.insert(t.id.clone(), t.clone());
                    if active_wanted_id == Some(t.id.as_str()) {
                        self.active_id = Some(t.id.clone());
                        self.active_spec = Some(t.spec);
                    }
                }
                ThemesEvent::ActiveThemeLoaded(None) => {}
                ThemesEvent::AppliedPersonal(res) => match res {
                    Ok(tid) => {
                        app_config.worn_theme_id = tid.clone();
                        app_config.save();
                        self.applied_personal = Some(tid.clone());
                        self.active_spec = tid.as_deref().and_then(|id| self.cache.get(id).map(|t| t.spec.clone()));
                        self.status_msg = Some(if tid.is_some() {
                            "Tema aplicado para voce!".to_string()
                        } else {
                            "Tema restaurado para o padrao.".to_string()
                        });
                        self.error_msg = None;
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                ThemesEvent::Liked { id, res } => {
                    if let Ok((liked, count)) = res {
                        for list in [&mut self.workshop, &mut self.mine, &mut self.owned] {
                            if let Some(t) = list.iter_mut().find(|t| t.id == id) {
                                t.liked = liked;
                                t.likes = count;
                            }
                        }
                    }
                }
                ThemesEvent::Bought { id, res } => match res {
                    Ok(()) => {
                        for list in [&mut self.workshop, &mut self.mine, &mut self.owned] {
                            if let Some(t) = list.iter_mut().find(|t| t.id == id) {
                                t.owned = true;
                            }
                        }
                        self.status_msg = Some("Tema comprado com sucesso!".to_string());
                        self.error_msg = None;
                        self.bought_needs_refresh = true;
                        spawn_fetch_mine_and_owned(app_config.account_token.clone(), self.tx.clone(), ctx.clone());
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                ThemesEvent::Saved(res) => match res {
                    Ok(t) => {
                        self.cache.insert(t.id.clone(), t.clone());
                        self.edit_id = Some(t.id.clone());
                        self.status_msg = Some(format!("Tema '{}' salvo!", t.name));
                        self.error_msg = None;
                        spawn_fetch_mine_and_owned(app_config.account_token.clone(), self.tx.clone(), ctx.clone());
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                ThemesEvent::Deleted { id, res } => match res {
                    Ok(()) => {
                        self.mine.retain(|t| t.id != id);
                        self.cache.remove(&id);
                        if self.edit_id.as_deref() == Some(id.as_str()) {
                            self.edit_id = None;
                        }
                        self.status_msg = Some("Tema excluido.".to_string());
                    }
                    Err(e) => self.error_msg = Some(e),
                },
            }
        }

        let desired_spec = if self.open && self.tab == ThemesTab::Editor {
            Some(self.preview_spec.as_ref().unwrap_or(&self.edit_spec))
        } else if app_config.room_theme_opt_out {
            None
        } else {
            self.active_spec.as_ref()
        };

        let _ = desired_spec;
    }
}



/// O tema da tela (`useRoomTheme` do site): o da sala, a menos que a pessoa tenha desligado os
/// temas das salas; senao o que a conta esta usando (`roomThemeId`).
pub fn tick_and_sync(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let mine = app
        .logged_account
        .as_ref()
        .and_then(|a| a.room_theme_id.clone())
        .or_else(|| app.config.worn_theme_id.clone());
    let from_room = if app.config.room_theme_opt_out { None } else { app.room_theme_id.clone() };
    let tok = app.config.account_token.clone();
    let current_room = app.current_room.clone();
    let Some(ref mut st) = app.themes_mod else {
        return;
    };
    // A sala de "Visualizar tema" mostra aquele tema; saiu dela, acabou a visualizacao.
    if st.view_room.is_some() && st.view_room != current_room {
        st.view_room = None;
        st.view_theme_id = None;
    }
    let viewing = st.view_room.is_some().then(|| st.view_theme_id.clone()).flatten();
    let wanted = viewing.or(from_room).or(mine);
    match wanted.as_deref() {
        Some(tid) => {
            if st.active_id.as_deref() != Some(tid) {
                if let Some(t) = st.cache.get(tid) {
                    st.active_spec = Some(t.spec.clone());
                    st.active_id = Some(tid.to_string());
                } else if st.requested_id.as_deref() != Some(tid) {
                    st.requested_id = Some(tid.to_string());
                    spawn_fetch_theme_by_id(tid.to_string(), tok, st.tx.clone(), ctx.clone());
                }
            }
        }
        None => {
            st.active_spec = None;
            st.active_id = None;
        }
    }
    st.drain_and_apply(&mut app.config, ctx, wanted.as_deref());
    let need_acc_refresh = st.bought_needs_refresh;
    st.bought_needs_refresh = false;
    if let Some(applied) = st.applied_personal.take() {
        if let Some(acc) = app.logged_account.as_mut() {
            acc.room_theme_id = applied;
        }
    }
    if need_acc_refresh {
        app.refresh_logged_account_and_ws(ctx);
    }
}

// --- A Oficina (`app/(shell)/workshop/WorkshopPanel.tsx`) ---------------------------------------

const W_PAGE: Color32 = Color32::from_rgb(13, 17, 23);
const W_Z950: Color32 = Color32::from_rgb(22, 27, 34);
const W_Z900: Color32 = Color32::from_rgb(28, 34, 43);
const W_Z800: Color32 = Color32::from_rgb(42, 49, 60);
const W_Z700: Color32 = Color32::from_rgb(58, 66, 78);
const W_Z500: Color32 = Color32::from_rgb(113, 113, 122);
const W_Z400: Color32 = Color32::from_rgb(161, 161, 170);
const W_Z300: Color32 = Color32::from_rgb(212, 212, 216);
const W_Z100: Color32 = Color32::from_rgb(244, 244, 245);
const W_Z50: Color32 = Color32::from_rgb(250, 250, 250);
const W_INDIGO_500: Color32 = Color32::from_rgb(99, 102, 241);
const W_AMBER_500: Color32 = Color32::from_rgb(245, 158, 11);
const W_AMBER_600: Color32 = Color32::from_rgb(217, 119, 6);
const W_AMBER_400: Color32 = Color32::from_rgb(251, 191, 36);
const W_ROSE_400: Color32 = Color32::from_rgb(251, 113, 133);
const W_EMERALD_500: Color32 = Color32::from_rgb(16, 185, 129);

fn w_semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
}

fn w_regular(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

fn w_hex(h: &str, d: Color32) -> Color32 {
    parse_hex_color32(h).unwrap_or(d)
}

/// `isDarkTheme`: a pagina tem luminancia abaixo de 0.5.
fn is_dark_theme(spec: &RoomThemeSpec) -> bool {
    let c = w_hex(&spec.palette.page, Color32::BLACK);
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b()) < 0.5
}

#[derive(Default)]
struct WorkshopClicks {
    wear: Option<String>,
    buy: Option<String>,
    like: Option<(String, bool)>,
    view: Option<String>,
    edit: Option<RoomTheme>,
    author: Option<String>,
    copy: Option<String>,
    create: bool,
    sort: Option<WorkshopSort>,
    price_filter: Option<WorkshopPriceFilter>,
    search_changed: bool,
    close: bool,
}

/// `ThemePreview`: a pagina (ou o degrade) com a barra de superficie e as cinco amostras.
fn theme_preview(ui: &mut egui::Ui, theme: &RoomTheme, w: f32) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(w, 96.0), Sense::hover());
    let p = &theme.spec.palette;
    let page = w_hex(&p.page, W_PAGE);
    let border = w_hex(&p.border, W_Z800);
    if let Some(g) = theme.spec.gradient.as_ref() {
        // Degrade em faixas verticais (o angulo exato nao importa num cartao deste tamanho).
        let to = w_hex(&g.to, page);
        let steps = 24;
        for i in 0..steps {
            let t = i as f32 / (steps - 1) as f32;
            let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
            let col = Color32::from_rgb(lerp(page.r(), to.r()), lerp(page.g(), to.g()), lerp(page.b(), to.b()));
            let x0 = r.left() + r.width() * i as f32 / steps as f32;
            let x1 = r.left() + r.width() * (i + 1) as f32 / steps as f32 + 0.5;
            ui.painter().rect_filled(Rect::from_min_max(pos2(x0, r.top()), pos2(x1.min(r.right()), r.bottom())), Rounding::ZERO, col);
        }
        ui.painter().rect_stroke(r, Rounding::same(8.0), Stroke::new(1.0_f32, border));
    } else {
        ui.painter().rect(r, Rounding::same(8.0), page, Stroke::new(1.0_f32, border));
    }
    let surface = w_hex(&p.surface, W_Z950);
    let text = w_hex(&p.text, W_Z50);
    let accent = w_hex(&theme.spec.accent, W_INDIGO_500);
    // `rounded-md px-2 py-1` com o ponto de destaque e o nome
    let bar = Rect::from_min_size(pos2(r.left() + 10.0, r.top() + 10.0), vec2(r.width() - 20.0, 22.0));
    ui.painter().rect_filled(bar, Rounding::same(6.0), surface);
    ui.painter().circle_filled(pos2(bar.left() + 12.0, bar.center().y), 4.0, accent);
    let mut job = egui::text::LayoutJob::simple_singleline(theme.name.clone(), w_semibold(11.0), text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(bar.width() - 30.0);
    let g = ui.fonts(|f| f.layout_job(job));
    ui.painter().galley(pos2(bar.left() + 22.0, bar.center().y - g.size().y / 2.0), g, text);
    // As cinco amostras: superficie, elevado, borda, campo, destaque
    let cols = [surface, w_hex(&p.raised, W_Z900), border, w_hex(&p.input, W_Z700), accent];
    let sw_w = (r.width() - 20.0 - 4.0 * 4.0) / 5.0;
    for (i, c) in cols.iter().enumerate() {
        let x = r.left() + 10.0 + i as f32 * (sw_w + 4.0);
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, r.bottom() - 10.0 - 16.0), vec2(sw_w, 16.0)), Rounding::same(4.0), *c);
    }
    r
}

/// Um botao de texto do cartao: escuro (`bg-zinc-50 text-zinc-950`), contorno, ou ambar (comprar).
#[derive(Clone, Copy, PartialEq)]
enum WBtn {
    Solid,
    Outline,
    Amber,
}

fn w_button(ui: &mut egui::Ui, w: f32, label: &str, icon: Option<(&'static str, &[&str], (f32, f32))>, kind: WBtn, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let hov = resp.hovered() && enabled;
    let (fill, stroke, fg) = match kind {
        WBtn::Solid => (if hov { Color32::from_rgb(228, 228, 231) } else { W_Z50 }, Stroke::NONE, W_Z950),
        WBtn::Outline => (if hov { W_Z900 } else { Color32::TRANSPARENT }, Stroke::new(1.0_f32, W_Z700), W_Z300),
        WBtn::Amber => (if hov { W_AMBER_600 } else { W_AMBER_500 }, Stroke::NONE, Color32::WHITE),
    };
    let a = if enabled { 1.0 } else { 0.6 };
    ui.painter().rect(r, Rounding::same(8.0), fill.gamma_multiply(a), stroke);
    let g = ui.painter().layout_no_wrap(label.to_string(), w_semibold(12.0), fg);
    let iw = if icon.is_some() { 14.0 + 6.0 } else { 0.0 };
    let x0 = r.center().x - (iw + g.size().x) / 2.0;
    if let Some((key, paths, vb)) = icon {
        crate::ui::svg_icon::paint_vb(ui.painter(), key, paths, vb, pos2(x0 + 7.0, r.center().y), 14.0, fg);
    }
    ui.painter().galley(pos2(x0 + iw, r.center().y - g.size().y / 2.0), g, fg);
    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// `ThemeCard`: previa com o coracao, nome + claro/escuro + preco, descricao, autor, "Usar tema" /
/// "Comprar por" + "Visualizar tema", "Editar" (so os seus) e a linha de quantos usam.
#[allow(clippy::too_many_arguments)]
fn theme_card(
    ui: &mut egui::Ui,
    theme: &RoomTheme,
    worn: bool,
    busy: bool,
    can_edit: bool,
    author_tex: Option<egui::TextureId>,
    w: f32,
    c: &mut WorkshopClicks,
) {
    egui::Frame::none()
        .fill(W_Z950)
        .stroke(Stroke::new(1.0_f32, W_Z800))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            let inner = w - 24.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 12.0;
            let prev = theme_preview(ui, theme, inner);
            // Coracao sobre a previa: `rounded-full bg-black/50 px-2.5 py-1.5 text-xs font-semibold`
            let likes = theme.likes.to_string();
            let g = ui.painter().layout_no_wrap(likes, w_semibold(12.0), Color32::WHITE);
            let hw = 10.0 + 16.0 + 6.0 + g.size().x + 10.0;
            let heart = Rect::from_min_size(pos2(prev.right() - 8.0 - hw, prev.top() + 8.0), vec2(hw, 28.0));
            let enabled = !busy && theme.published;
            let hresp = ui.interact(heart, ui.id().with(("w_like", &theme.id)), if enabled { Sense::click() } else { Sense::hover() });
            ui.painter().rect_filled(heart, Rounding::same(14.0), Color32::from_black_alpha(if hresp.hovered() && enabled { 179 } else { 128 }));
            let (key, paths, col) = if theme.liked {
                ("md_favorite", crate::ui::svg_icon::MD_FAVORITE, W_ROSE_400)
            } else {
                ("md_favorite_border", crate::ui::svg_icon::MD_FAVORITE_BORDER, Color32::WHITE)
            };
            crate::ui::svg_icon::paint(ui.painter(), key, paths, pos2(heart.left() + 18.0, heart.center().y), 16.0, col);
            ui.painter().galley(pos2(heart.left() + 32.0, heart.center().y - g.size().y / 2.0), g, Color32::WHITE);
            if hresp
                .on_hover_text(if theme.liked { "Remover curtida" } else { "Curtir tema" })
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
                && enabled
            {
                c.like = Some((theme.id.clone(), !theme.liked));
            }

            // Nome + "escuro"/"claro" + preco
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(egui::Label::new(RichText::new(&theme.name).size(14.0).semibold().color(W_Z100)).truncate());
                    let pill = |ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32, coin: bool| {
                        let g = ui.painter().layout_no_wrap(text.to_string(), w_semibold(10.0), fg);
                        let cw = if coin { 12.0 } else { 0.0 };
                        let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 12.0 + cw, 18.0), Sense::hover());
                        ui.painter().rect_filled(r, Rounding::same(9.0), bg);
                        if coin {
                            crate::ui::svg_icon::paint_vb(ui.painter(), "bs_coin", crate::ui::svg_icon::BS_COIN, (16.0, 16.0), pos2(r.left() + 10.0, r.center().y), 10.0, fg);
                        }
                        ui.painter().galley(pos2(r.left() + 6.0 + cw, r.center().y - g.size().y / 2.0), g, fg);
                    };
                    pill(ui, if is_dark_theme(&theme.spec) { "escuro" } else { "claro" }, W_Z900, W_Z400, false);
                    if theme.price > 0 {
                        pill(ui, &format_points_br(theme.price), Color32::from_rgba_unmultiplied(245, 158, 11, 38), W_AMBER_400, true);
                    }
                });
                if !theme.description.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&theme.description).size(12.0).color(W_Z400)).wrap());
                }
            });

            // Autor (foto 20 + nome), abre o perfil
            if let Some(a) = theme.author.as_ref() {
                let (r, resp) = ui.allocate_exact_size(vec2(inner, 20.0), Sense::click());
                let av = Rect::from_min_size(r.min, vec2(20.0, 20.0));
                if let Some(t) = author_tex {
                    crate::ui::icons::paint_circular_avatar(ui.painter(), av, t, Stroke::NONE);
                } else {
                    ui.painter().circle_filled(av.center(), 10.0, W_Z800);
                }
                let col = if resp.hovered() { W_Z100 } else { W_Z400 };
                let mut job = egui::text::LayoutJob::simple_singleline(a.display_name.clone(), w_regular(12.0), col);
                job.wrap = egui::text::TextWrapping::truncate_at_width(inner - 28.0);
                let g = ui.fonts(|f| f.layout_job(job));
                ui.painter().galley(pos2(av.right() + 8.0, r.center().y - g.size().y / 2.0), g, col);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    c.author = Some(a.id.clone());
                }
            }

            // Usar/Comprar + Visualizar
            let half = (inner - 8.0) / 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if theme.owned {
                    if w_button(ui, half, if worn { "Em uso — remover" } else { "Usar tema" }, None, if worn { WBtn::Outline } else { WBtn::Solid }, !busy) {
                        c.wear = Some(theme.id.clone());
                    }
                } else if w_button(
                    ui,
                    half,
                    &format!("Comprar por {}", format_points_br(theme.price)),
                    Some(("bs_coin", crate::ui::svg_icon::BS_COIN, (16.0, 16.0))),
                    WBtn::Amber,
                    !busy,
                ) {
                    c.buy = Some(theme.id.clone());
                }
                if w_button(ui, half, "Visualizar tema", Some(("md_visibility", crate::ui::svg_icon::MD_VISIBILITY, (24.0, 24.0))), WBtn::Outline, true) {
                    c.view = Some(theme.id.clone());
                }
            });
            if can_edit && w_button(ui, inner, "Editar", None, WBtn::Outline, true) {
                c.edit = Some(theme.clone());
            }

            // Quantos usam + copiar link / "privado"
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                crate::ui::svg_icon::paint(ui.painter(), "md_people", crate::ui::svg_icon::MD_PEOPLE, r.center(), 16.0, W_Z400);
                ui.label(RichText::new(theme.uses.to_string()).size(12.0).color(W_Z400));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme.published {
                        let copied_id = egui::Id::new(("w_copied", &theme.id));
                        let now = ui.input(|i| i.time);
                        let copied = ui.ctx().data(|d| d.get_temp::<f64>(copied_id)).is_some_and(|t| now - t < 1.8);
                        let label = if copied { "Copiado!" } else { "Copiar link" };
                        let resp = ui.add(egui::Label::new(RichText::new(label).size(12.0).semibold().color(W_Z400)).sense(Sense::click()));
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            c.copy = Some(theme.id.clone());
                            ui.ctx().data_mut(|d| d.insert_temp(copied_id, now));
                        }
                        if copied {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                        }
                    } else {
                        let g = ui.painter().layout_no_wrap("privado".into(), w_semibold(10.0), W_Z400);
                        let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 16.0, 18.0), Sense::hover());
                        ui.painter().rect_filled(r, Rounding::same(9.0), W_Z900);
                        ui.painter().galley(r.center() - g.size() / 2.0, g, W_Z400);
                    }
                });
            });
        });
}

pub fn render_themes_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_TEMAS) {
        return;
    }
    render_theme_editor(app, ctx);
    if !app.themes_mod.as_ref().is_some_and(|s| s.open) {
        return;
    }
    let tok = app.config.account_token.clone();
    let logged_in = tok.is_some() && app.logged_account.is_some();
    let flags = app.logged_account.as_ref().map(|a| a.flags.clone()).unwrap_or_default();
    let banned = flags.iter().any(|f| f == "THEME_BANNED");
    let can_create = logged_in && app.has_feature("room_theme") && !banned;
    let my_id = app.logged_account.as_ref().map(|a| a.id.clone()).unwrap_or_default();
    let worn = app.logged_account.as_ref().and_then(|a| a.room_theme_id.clone()).or_else(|| app.config.worn_theme_id.clone());

    // Fotos dos autores
    let mut avatars: HashMap<String, egui::TextureId> = HashMap::new();
    let wanted: Vec<(String, Option<String>)> = app
        .themes_mod
        .as_ref()
        .map(|st| {
            st.workshop
                .iter()
                .chain(st.mine.iter())
                .filter_map(|t| t.author.as_ref().map(|a| (a.id.clone(), a.avatar_url.clone())))
                .collect()
        })
        .unwrap_or_default();
    for (id, url) in wanted {
        if !avatars.contains_key(&id) {
            if let Some(t) = app.resolve_and_load_avatar(url.as_deref()) {
                avatars.insert(id, t);
            }
        }
    }

    let Some(st) = app.themes_mod.as_mut() else { return };
    let mut c = WorkshopClicks::default();
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("golive_workshop_page"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (full, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(full, Rounding::ZERO, W_PAGE);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full));
            egui::ScrollArea::vertical().id_salt("workshop_scroll").auto_shrink([false, false]).show(&mut ui, |ui| {
                // `mx-auto max-w-5xl px-4 py-10`
                let w = (full.width() - 32.0).min(1024.0 - 32.0);
                let pad = ((full.width() - w) / 2.0).max(16.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(24.0);
                        // Voltar (o Lite nao tem barra de endereco) + titulo + "Criar tema"
                        ui.horizontal(|ui| {
                            let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, Rounding::same(8.0), W_Z900);
                            }
                            crate::ui::svg_icon::paint(ui.painter(), "md_arrow_back", crate::ui::svg_icon::MD_ARROW_BACK, r.center(), 20.0, W_Z300);
                            if resp.on_hover_text("Voltar").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                c.close = true;
                            }
                            ui.add_space(4.0);
                            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                            crate::ui::svg_icon::paint(ui.painter(), "md_palette", crate::ui::svg_icon::MD_PALETTE, r.center(), 24.0, W_INDIGO_500);
                            ui.add_space(4.0);
                            ui.label(RichText::new("Descobrir temas").size(24.0).semibold().color(W_Z50));
                            if can_create {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let g = ui.painter().layout_no_wrap("Criar tema".into(), w_semibold(14.0), W_Z950);
                                    let (r, resp) = ui.allocate_exact_size(vec2(16.0 + 16.0 + 6.0 + g.size().x + 16.0, 36.0), Sense::click());
                                    ui.painter().rect_filled(r, Rounding::same(8.0), if resp.hovered() { Color32::from_rgb(228, 228, 231) } else { W_Z50 });
                                    crate::ui::svg_icon::paint(ui.painter(), "md_add", crate::ui::svg_icon::MD_ADD, pos2(r.left() + 24.0, r.center().y), 16.0, W_Z950);
                                    ui.painter().galley(pos2(r.left() + 38.0, r.center().y - g.size().y / 2.0), g, W_Z950);
                                    if resp
                                        .on_hover_text("Abre uma sala para você ver o tema enquanto monta")
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        c.create = true;
                                    }
                                });
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Temas feitos pela comunidade para deixar as salas com outra cara. Usar é grátis para qualquer conta.")
                                .size(14.0)
                                .color(W_Z400),
                        );
                        let notice = |ui: &mut egui::Ui, text: &str, fill: Color32, border: Color32, fg: Color32| {
                            ui.add_space(16.0);
                            egui::Frame::none()
                                .fill(fill)
                                .stroke(Stroke::new(1.0_f32, border))
                                .rounding(Rounding::same(12.0))
                                .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(egui::Label::new(RichText::new(text).size(14.0).color(fg)).wrap());
                                });
                        };
                        if banned {
                            notice(
                                ui,
                                "Sua conta está impedida de criar ou publicar temas. Fale com a moderação se achar que é engano.",
                                Color32::from_rgba_unmultiplied(69, 10, 10, 102),
                                Color32::from_rgb(127, 29, 29),
                                Color32::from_rgb(252, 165, 165),
                            );
                        } else if !can_create {
                            notice(ui, "Criar seus próprios temas é do Pro. Publicar no Descobrir, do Pro Max.", W_Z950, W_Z800, W_Z400);
                        }

                        let cols = if w >= 1000.0 - 64.0 { 3 } else if w >= 600.0 { 2 } else { 1 };
                        let card_w = (w - 12.0 * (cols as f32 - 1.0)) / cols as f32;
                        let grid = |ui: &mut egui::Ui, list: &[RoomTheme], c: &mut WorkshopClicks| {
                            for row in list.chunks(cols) {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    for t in row {
                                        ui.allocate_ui_with_layout(vec2(card_w, 0.0), Layout::top_down(Align::Min), |ui| {
                                            theme_card(
                                                ui,
                                                t,
                                                worn.as_deref() == Some(t.id.as_str()),
                                                false,
                                                !my_id.is_empty() && t.author_id == my_id,
                                                t.author.as_ref().and_then(|a| avatars.get(&a.id).copied()),
                                                card_w,
                                                c,
                                            );
                                        });
                                    }
                                });
                                ui.add_space(12.0);
                            }
                        };

                        if logged_in && !st.mine.is_empty() {
                            ui.add_space(32.0);
                            ui.label(RichText::new("Seus temas").size(14.0).semibold().color(W_Z300));
                            ui.add_space(12.0);
                            let mine = st.mine.clone();
                            grid(ui, &mine, &mut c);
                        }

                        ui.add_space(32.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Da comunidade").size(14.0).semibold().color(W_Z300));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // `inline-flex rounded-xl border p-1`, abas `rounded-lg px-3 py-1.5 text-xs`
                                let sorts = [
                                    (WorkshopSort::Recent, "Recentes"),
                                    (WorkshopSort::Liked, "Mais curtidos"),
                                    (WorkshopSort::Popular, "Mais usados"),
                                    (WorkshopSort::Trending, "Em alta"),
                                ];
                                let widths: Vec<f32> = sorts
                                    .iter()
                                    .map(|(_, l)| ui.fonts(|f| f.layout_no_wrap(l.to_string(), w_semibold(12.0), W_Z50).size().x) + 24.0)
                                    .collect();
                                let total: f32 = widths.iter().sum::<f32>() + 8.0;
                                let (box_r, _) = ui.allocate_exact_size(vec2(total, 36.0), Sense::hover());
                                ui.painter().rect_stroke(box_r, Rounding::same(12.0), Stroke::new(1.0_f32, W_Z800));
                                let mut x = box_r.left() + 4.0;
                                for ((s, l), bw) in sorts.iter().rev().zip(widths.iter().rev()) {
                                    let r = Rect::from_min_size(pos2(x, box_r.top() + 4.0), vec2(*bw, 28.0));
                                    x += bw;
                                    let on = st.sort == *s;
                                    let resp = ui.interact(r, ui.id().with(("w_sort", l)), Sense::click());
                                    if on {
                                        ui.painter().rect_filled(r, Rounding::same(8.0), W_Z100);
                                    }
                                    let fg = if on { W_Z900 } else if resp.hovered() { W_Z100 } else { W_Z400 };
                                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, *l, w_semibold(12.0), fg);
                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
                                        c.sort = Some(*s);
                                    }
                                }
                            });
                        });
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let sw = (ui.available_width() - 260.0).max(160.0);
                            let sr = egui::Frame::none()
                                .fill(W_Z950)
                                .stroke(Stroke::new(1.0_f32, W_Z800))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 6.0));
                            sr.show(ui, |ui| {
                                ui.set_width(sw - 22.0);
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut st.search_query)
                                        .frame(false)
                                        .font(w_regular(13.0))
                                        .text_color(W_Z50)
                                        .hint_text(RichText::new("Buscar temas por nome, autor ou descrição...").color(W_Z500))
                                        .desired_width(sw - 26.0),
                                );
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    c.search_changed = true;
                                }
                            });
                            if w_button(ui, 64.0, "Buscar", None, WBtn::Outline, !st.loading) {
                                c.search_changed = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                for pf in [WorkshopPriceFilter::Paid, WorkshopPriceFilter::Free, WorkshopPriceFilter::All] {
                                    let on = st.price_filter == pf;
                                    if ui.selectable_label(on, RichText::new(pf.label()).size(12.0).color(if on { W_Z50 } else { W_Z400 })).clicked() && !on {
                                        c.price_filter = Some(pf);
                                    }
                                }
                            });
                        });
                        ui.add_space(12.0);
                        if st.loading && st.workshop.is_empty() {
                            ui.label(RichText::new("Carregando…").size(14.0).color(W_Z400));
                        } else if st.workshop.is_empty() {
                            ui.label(
                                RichText::new(if can_create { "Ainda não há temas publicados. Seja o primeiro." } else { "Ainda não há temas publicados." })
                                    .size(14.0)
                                    .color(W_Z400),
                            );
                        } else {
                            let list = st.workshop.clone();
                            grid(ui, &list, &mut c);
                        }
                        if let Some(err) = st.error_msg.clone() {
                            ui.add_space(16.0);
                            ui.label(RichText::new(err).size(14.0).color(Color32::from_rgb(248, 113, 113)));
                        }
                        if worn.is_some() {
                            ui.add_space(32.0);
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                crate::ui::svg_icon::paint(ui.painter(), "md_check", crate::ui::svg_icon::MD_CHECK, r.center(), 16.0, W_EMERALD_500);
                                ui.label(RichText::new("Seu tema aparece nas salas que não têm um tema próprio definido.").size(12.0).color(W_Z400));
                            });
                        }
                        ui.add_space(40.0);
                    });
                });
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !st.editor_open {
        c.close = true;
    }

    // --- Efeitos ---
    if let Some(s) = c.sort {
        st.sort = s;
        st.refresh_all(tok.clone(), ctx);
    }
    if let Some(pf) = c.price_filter {
        st.price_filter = pf;
        st.refresh_all(tok.clone(), ctx);
    }
    if c.search_changed {
        st.refresh_all(tok.clone(), ctx);
    }
    if let (Some((id, liked)), Some(t)) = (c.like.clone(), tok.clone()) {
        for list in [&mut st.workshop, &mut st.mine] {
            if let Some(th) = list.iter_mut().find(|th| th.id == id) {
                th.liked = liked;
                th.likes = if liked { th.likes + 1 } else { th.likes.saturating_sub(1) };
            }
        }
        spawn_like_theme(id, liked, Some(t), st.tx.clone(), ctx.clone());
    }
    if let (Some(id), Some(t)) = (c.buy.clone(), tok.clone()) {
        spawn_buy_theme(id, Some(t), st.tx.clone(), ctx.clone());
    }
    if let (Some(id), Some(t)) = (c.wear.clone(), tok.clone()) {
        let next = if worn.as_deref() == Some(id.as_str()) { None } else { Some(id) };
        spawn_apply_personal_theme(next, Some(t), st.tx.clone(), ctx.clone());
    }
    if let Some(theme) = c.edit {
        st.open_editor(Some(&theme));
    }
    if let Some(id) = c.copy {
        ctx.copy_text(format!("https://golive.nemtudo.me/theme/{id}"));
    }
    if c.close {
        st.open = false;
    }
    let view = c.view;
    let create = c.create;
    let author = c.author;
    if let Some(id) = view {
        // "Visualizar tema": uma sala privada nova so para ver o tema (`themeViewRoomLink`).
        st.view_theme_id = Some(id);
        st.open = false;
        let handle = crate::net::protocol::to_private_room_handle("theme-view", &random_room_code());
        app.join_room_by_handle(&handle);
        if let Some(st) = app.themes_mod.as_mut() {
            st.view_room = app.current_room.clone();
        }
    }
    if create {
        // "Criar tema": uma sala privada nova com o editor aberto (`themeCreationRoomLink`).
        if let Some(st) = app.themes_mod.as_mut() {
            st.open = false;
            st.open_editor(None);
        }
        let handle = crate::net::protocol::to_private_room_handle("theme-creation", &random_room_code());
        app.join_room_by_handle(&handle);
    }
    if let Some(uid) = author {
        #[cfg(feature = "mod_perfil")]
        if app.has_modification(crate::config::MOD_PERFIL) {
            app.open_profile_account(uid);
        }
        #[cfg(not(feature = "mod_perfil"))]
        let _ = uid;
    }
}

/// Seis digitos aleatorios (`generateRoomCode`).
fn random_room_code() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mixed = (nanos ^ (nanos >> 17) ^ (std::process::id() as u128) << 7).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    format!("{:06}", (mixed % 1_000_000) as u32)
}

/// O editor (`ThemeEditorDialog`): nome, descricao, as cores da paleta, publicar e preco. Aberto
/// numa sala, a sala ja mostra o tema enquanto ele e montado.
fn render_theme_editor(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let tok = app.config.account_token.clone();
    let can_publish = app.current_plan_tier().is_pro_max_or_ultra();
    let Some(st) = app.themes_mod.as_mut() else { return };
    if !st.editor_open {
        return;
    }
    let screen = ctx.screen_rect();
    let mut close = false;
    let mut save = false;
    let mut delete_id: Option<String> = None;
    let w = (screen.width() - 32.0).min(448.0);
    egui::Area::new(egui::Id::new("golive_theme_editor"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(pos2(screen.right() - 16.0, screen.top() + 64.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(W_Z950)
                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
                .rounding(Rounding::same(16.0))
                .inner_margin(egui::Margin::same(20.0))
                .shadow(egui::epaint::Shadow { offset: vec2(0.0, 20.0), blur: 40.0, spread: -10.0, color: Color32::from_black_alpha(110) })
                .show(ui, |ui| {
                    ui.set_width(w - 40.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if st.edit_id.is_some() { "Editar tema" } else { "Criar tema" })
                                .size(18.0)
                                .semibold()
                                .color(W_Z50),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, Rounding::same(8.0), W_Z900);
                            }
                            crate::ui::svg_icon::paint(ui.painter(), "md_close", crate::ui::svg_icon::MD_CLOSE, r.center(), 20.0, W_Z400);
                            if resp.on_hover_text("Fechar").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new("A sala atrás já mostra o tema enquanto você monta.").size(12.0).color(W_Z400));
                    let field = |ui: &mut egui::Ui, label: &str, text: &mut String, limit: usize| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(label).size(14.0).semibold().color(W_Z100));
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(W_Z950)
                            .stroke(Stroke::new(1.0_f32, W_Z700))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(text)
                                        .frame(false)
                                        .char_limit(limit)
                                        .font(w_regular(14.0))
                                        .text_color(W_Z50)
                                        .desired_width(ui.available_width()),
                                );
                            });
                    };
                    field(ui, "Nome", &mut st.edit_name, 40);
                    field(ui, "Descrição", &mut st.edit_desc, 140);
                    ui.add_space(14.0);
                    ui.label(RichText::new("Cores").size(14.0).semibold().color(W_Z100));
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height((screen.height() * 0.42).max(160.0)).show(ui, |ui| {
                        let rows: [(&str, &mut String); 10] = [
                            ("Página", &mut st.edit_spec.palette.page),
                            ("Painéis", &mut st.edit_spec.palette.surface),
                            ("Botões e destaques", &mut st.edit_spec.palette.raised),
                            ("Bordas", &mut st.edit_spec.palette.border),
                            ("Campos", &mut st.edit_spec.palette.input),
                            ("Texto", &mut st.edit_spec.palette.text),
                            ("Texto suave", &mut st.edit_spec.palette.text_soft),
                            ("Texto apagado", &mut st.edit_spec.palette.muted),
                            ("Destaque", &mut st.edit_spec.accent),
                            ("Texto sobre destaque", &mut st.edit_spec.accent_text),
                        ];
                        for (label, value) in rows {
                            ui.horizontal(|ui| {
                                let mut col = parse_hex_color32(value).unwrap_or(Color32::BLACK);
                                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed() {
                                    *value = format!("#{:02x}{:02x}{:02x}", col.r(), col.g(), col.b());
                                }
                                ui.label(RichText::new(label).size(13.0).color(W_Z300));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(value)
                                            .desired_width(84.0)
                                            .font(egui::FontId::monospace(12.0))
                                            .char_limit(9),
                                    );
                                });
                            });
                            ui.add_space(6.0);
                        }
                        ui.add_space(6.0);
                        let mut has_grad = st.edit_spec.gradient.is_some();
                        if ui.checkbox(&mut has_grad, RichText::new("Degradê de fundo").size(13.0).color(W_Z100)).changed() {
                            if has_grad {
                                st.edit_spec.gradient = Some(RoomThemeGradient {
                                    to: "#1e1b4b".to_string(),
                                    angle: 135.0,
                                });
                            } else {
                                st.edit_spec.gradient = None;
                            }
                        }
                        if let Some(ref mut g) = st.edit_spec.gradient {
                            ui.horizontal(|ui| {
                                let mut col = parse_hex_color32(&g.to).unwrap_or(Color32::BLACK);
                                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed() {
                                    g.to = format!("#{:02x}{:02x}{:02x}", col.r(), col.g(), col.b());
                                }
                                ui.label(RichText::new("Cor destino").size(12.0).color(W_Z300));
                                ui.add(egui::TextEdit::singleline(&mut g.to).desired_width(84.0).font(egui::FontId::monospace(12.0)).char_limit(9));
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                for deg in [0.0_f32, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0] {
                                    let on = (g.angle - deg).abs() < 1.0;
                                    if ui.selectable_label(on, RichText::new(format!("{}°", deg as i32)).size(11.0)).clicked() {
                                        g.angle = deg;
                                    }
                                }
                            });
                        }
                        ui.add_space(6.0);
                        let mut has_bg = st.edit_spec.background.is_some();
                        if ui.checkbox(&mut has_bg, RichText::new("Imagem de fundo").size(13.0).color(W_Z100)).changed() {
                            if has_bg {
                                st.edit_spec.background = Some(RoomThemeBackground {
                                    url: String::new(),
                                    dim: 0.45,
                                    blur: 0.0,
                                });
                            } else {
                                st.edit_spec.background = None;
                            }
                        }
                        if let Some(ref mut bg) = st.edit_spec.background {
                            ui.add(
                                egui::TextEdit::singleline(&mut bg.url)
                                    .desired_width(ui.available_width())
                                    .hint_text("https://... URL da imagem"),
                            );
                            ui.add(egui::Slider::new(&mut bg.dim, 0.0..=0.95).text("Escurecer"));
                        }
                    });
                    if can_publish {
                        ui.add_space(8.0);
                        ui.checkbox(&mut st.edit_published, RichText::new("Publicar no Descobrir").size(14.0).color(W_Z100));
                        if st.edit_published {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Preço em pontos (0 = grátis)").size(13.0).color(W_Z300));
                                ui.add(egui::TextEdit::singleline(&mut st.edit_price).desired_width(80.0));
                            });
                            let parsed_price = st.edit_price.trim().parse::<u64>().unwrap_or(0);
                            if parsed_price > 0 {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("Você recebe 85% do valor de cada venda na sua conta.")
                                        .size(11.0)
                                        .color(W_Z400),
                                );
                            }
                        }
                    }
                    if let Some(err) = st.error_msg.clone() {
                        ui.add_space(10.0);
                        ui.label(RichText::new(err).size(13.0).color(Color32::from_rgb(248, 113, 113)));
                    } else if let Some(msg) = st.status_msg.clone() {
                        ui.add_space(10.0);
                        ui.label(RichText::new(msg).size(13.0).color(W_EMERALD_500));
                    }
                    ui.add_space(16.0);
                    let ok = !st.edit_name.trim().is_empty();
                    if let Some(ref eid) = st.edit_id.clone() {
                        let avail = ui.available_width();
                        ui.horizontal(|ui| {
                            if w_button(ui, (avail - 108.0).max(120.0), "Salvar tema", None, WBtn::Solid, ok) {
                                save = true;
                            }
                            if w_button(ui, 100.0, "Excluir tema", None, WBtn::Outline, true) {
                                delete_id = Some(eid.clone());
                            }
                        });
                    } else if w_button(ui, ui.available_width(), "Salvar tema", None, WBtn::Solid, ok) {
                        save = true;
                    }
                });
        });
    if save {
        let price = st.edit_price.trim().parse::<u64>().unwrap_or(0);
        spawn_save_theme(
            st.edit_id.clone(),
            st.edit_name.clone(),
            st.edit_desc.clone(),
            st.edit_spec.clone(),
            st.edit_published,
            price,
            tok.clone(),
            st.tx.clone(),
            ctx.clone(),
        );
    }
    if let Some(id) = delete_id {
        spawn_delete_theme(id, tok, st.tx.clone(), ctx.clone());
    }
    if close {
        st.editor_open = false;
        st.status_msg = None;
        st.error_msg = None;
    }
}


// --- Temas dentro da sala (`ThemeHubDialog` + `ThemeBrowser` do site) ----------------------------
//
// Por cima da sala, que continua visivel: clicar na imagem de um tema o mostra na sala so para
// voce ("Pre-visualizando"); "Usar tema" veste o tema na sua conta; quem pode mudar o tema da sala
// tem a aba "Tema da sala" com "Aplicar na sala".

#[derive(Default)]
struct HubClicks {
    close: bool,
    preview: Option<String>,
    end_preview: bool,
    wear: Option<Option<String>>,
    room: Option<Option<String>>,
    buy: Option<String>,
    workshop: bool,
}

fn hub_card(ui: &mut egui::Ui, theme: &RoomTheme, w: f32, current: bool, room_target: bool, c: &mut HubClicks) {
    let border = if current { W_EMERALD_500 } else { W_Z800 };
    let (outer, _) = ui.allocate_exact_size(vec2(w, w * 10.0 / 16.0 + 74.0), Sense::hover());
    ui.painter().rect(outer, Rounding::same(12.0), W_Z950, Stroke::new(if current { 2.0 } else { 1.0 }, border));
    // A imagem: a previa do tema, e o jeito de experimentar
    let img = Rect::from_min_size(outer.min + vec2(1.0, 1.0), vec2(w - 2.0, w * 10.0 / 16.0));
    let resp = ui.interact(img, ui.id().with(("hub_prev", &theme.id)), Sense::click());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(img));
    theme_preview(&mut child, theme, img.width());
    if resp.hovered() {
        ui.painter().rect_filled(img, Rounding { nw: 11.0, ne: 11.0, sw: 0.0, se: 0.0 }, Color32::from_black_alpha(90));
        let g = ui.painter().layout_no_wrap("Pré-visualizar".into(), w_semibold(12.0), Color32::WHITE);
        let pill = Rect::from_center_size(img.center(), vec2(g.size().x + 16.0 + 22.0, 28.0));
        ui.painter().rect_filled(pill, Rounding::same(14.0), Color32::from_black_alpha(179));
        crate::ui::svg_icon::paint(ui.painter(), "md_visibility", crate::ui::svg_icon::MD_VISIBILITY, pos2(pill.left() + 18.0, pill.center().y), 16.0, Color32::WHITE);
        ui.painter().galley(pos2(pill.left() + 30.0, pill.center().y - g.size().y / 2.0), g, Color32::WHITE);
    }
    if resp.on_hover_text(format!("Pré-visualizar {} na sala", theme.name)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
        c.preview = Some(theme.id.clone());
    }
    // Nome + autor
    let tx = outer.left() + 10.0;
    let y = img.bottom() + 8.0;
    let mut job = egui::text::LayoutJob::simple_singleline(theme.name.clone(), w_semibold(13.0), W_Z100);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 20.0);
    let g = ui.fonts(|f| f.layout_job(job));
    ui.painter().galley(pos2(tx, y), g, W_Z100);
    if let Some(a) = theme.author.as_ref() {
        let mut job = egui::text::LayoutJob::simple_singleline(a.display_name.clone(), w_regular(11.0), W_Z400);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w - 20.0);
        let g = ui.fonts(|f| f.layout_job(job));
        ui.painter().galley(pos2(tx, y + 18.0), g, W_Z400);
    }
    // O verbo: comprar / usar / aplicar na sala
    let br = Rect::from_min_size(pos2(tx, outer.bottom() - 10.0 - 28.0), vec2(w - 20.0, 28.0));
    let (label, kind, enabled) = if !theme.owned {
        (format!("Comprar · {}", format_points_br(theme.price)), WBtn::Amber, true)
    } else if room_target {
        if current {
            ("Na sala".to_string(), WBtn::Outline, false)
        } else {
            ("Aplicar na sala".to_string(), WBtn::Solid, true)
        }
    } else if current {
        ("Em uso — remover".to_string(), WBtn::Outline, true)
    } else {
        ("Usar tema".to_string(), WBtn::Solid, true)
    };
    let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(br));
    if w_button(&mut bui, br.width(), &label, None, kind, enabled) {
        if !theme.owned {
            c.buy = Some(theme.id.clone());
        } else if room_target {
            c.room = Some(Some(theme.id.clone()));
        } else {
            c.wear = Some(if current { None } else { Some(theme.id.clone()) });
        }
    }
}

pub fn render_theme_hub(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_TEMAS) || app.current_room.is_none() {
        if let Some(st) = app.themes_mod.as_mut() {
            st.hub_open = false;
            st.preview_id = None;
        }
        return;
    }
    let tok = app.config.account_token.clone();
    let logged_in = tok.is_some() && app.logged_account.is_some();
    let can_room = (app.is_room_manager() || app.room_permissions.theme) && app.current_plan_tier().is_pro_max_or_ultra();
    let worn = app.logged_account.as_ref().and_then(|a| a.room_theme_id.clone()).or_else(|| app.config.worn_theme_id.clone());
    let room_theme = app.room_theme_id.clone();
    let mut opt_out = app.config.room_theme_opt_out;
    let Some(st) = app.themes_mod.as_mut() else { return };
    let mut c = HubClicks::default();
    let screen = ctx.screen_rect();

    // A faixa de "Pre-visualizando" no alto da sala (fica ate sair dela).
    if let Some(pid) = st.preview_id.clone() {
        let name = st.cache.get(&pid).map(|t| t.name.clone()).unwrap_or_default();
        egui::Area::new(egui::Id::new("golive_theme_preview_bar"))
            .order(egui::Order::Tooltip)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(pos2(screen.center().x, screen.top() + 56.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(W_Z900)
                    .stroke(Stroke::new(1.0_f32, W_Z700))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            crate::ui::svg_icon::paint(ui.painter(), "md_visibility", crate::ui::svg_icon::MD_VISIBILITY, r.center(), 16.0, W_Z300);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new(format!("Pré-visualizando {name}")).size(13.0).semibold().color(W_Z100));
                                ui.label(RichText::new("Só você está vendo. Nada foi aplicado ainda.").size(11.0).color(W_Z400));
                            });
                            ui.add_space(8.0);
                            if w_button(ui, 170.0, "Sair da pré-visualização", None, WBtn::Outline, true) {
                                c.end_preview = true;
                            }
                        });
                    });
            });
    }

    if st.hub_open {
        let bd = egui::Area::new(egui::Id::new("golive_theme_hub_bd"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                // Mais leve que um modal comum: a sala atras e o que se esta julgando.
                ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(60));
                resp.clicked()
            })
            .inner;
        if bd || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            c.close = true;
        }
        let w = (screen.width() - 32.0).min(992.0);
        let h = (screen.height() - 40.0).min(832.0);
        let room_target = st.hub_room_tab && can_room;
        egui::Area::new(egui::Id::new("golive_theme_hub"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(screen.center())
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                ui.painter().rect(rect, Rounding::same(16.0), W_Z950, Stroke::new(1.0_f32, Color32::from_white_alpha(26)));
                // Cabecalho: paleta + "Temas" + fechar
                let hdr = Rect::from_min_size(rect.min, vec2(w, 52.0));
                ui.painter().hline(hdr.x_range(), hdr.bottom(), Stroke::new(1.0_f32, W_Z800));
                crate::ui::svg_icon::paint(ui.painter(), "md_palette", crate::ui::svg_icon::MD_PALETTE, pos2(hdr.left() + 30.0, hdr.center().y), 20.0, W_INDIGO_500);
                ui.painter().text(pos2(hdr.left() + 46.0, hdr.center().y), egui::Align2::LEFT_CENTER, "Temas", w_semibold(16.0), W_Z50);
                let x = Rect::from_center_size(pos2(hdr.right() - 26.0, hdr.center().y), vec2(28.0, 28.0));
                let xr = ui.interact(x, ui.id().with("hub_close"), Sense::click());
                if xr.hovered() {
                    ui.painter().rect_filled(x, Rounding::same(8.0), W_Z900);
                }
                crate::ui::svg_icon::paint(ui.painter(), "md_close", crate::ui::svg_icon::MD_CLOSE, x.center(), 20.0, W_Z400);
                if xr.on_hover_text("Fechar").clicked() {
                    c.close = true;
                }
                // Abas: "Seu tema" e (para quem pode) "Tema da sala"
                let tabs = Rect::from_min_size(pos2(rect.left(), hdr.bottom()), vec2(w, 38.0));
                ui.painter().hline(tabs.x_range(), tabs.bottom(), Stroke::new(1.0_f32, W_Z800));
                let mut tx = tabs.left() + 12.0;
                let entries: Vec<(&str, bool)> = if can_room { vec![("Seu tema", false), ("Tema da sala", true)] } else { vec![("Seu tema", false)] };
                for (label, is_room) in entries {
                    let g = ui.painter().layout_no_wrap(label.to_string(), w_semibold(12.0), W_Z50);
                    let tr = Rect::from_min_size(pos2(tx, tabs.top()), vec2(g.size().x + 20.0, tabs.height()));
                    let on = st.hub_room_tab == is_room;
                    let resp = ui.interact(tr, ui.id().with(("hub_tab", label)), Sense::click());
                    let fg = if on { W_Z50 } else if resp.hovered() { W_Z100 } else { W_Z400 };
                    ui.painter().galley(pos2(tr.left() + 10.0, tr.center().y - g.size().y / 2.0), g, fg);
                    if on {
                        ui.painter().hline(tr.x_range(), tr.bottom() - 1.0, Stroke::new(2.0_f32, W_Z50));
                    }
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        st.hub_room_tab = is_room;
                    }
                    tx = tr.right() + 4.0;
                }
                let opt_r = Rect::from_min_max(pos2(tx.max(tabs.right() - 220.0), tabs.top()), pos2(tabs.right() - 12.0, tabs.bottom()));
                let mut oui = ui.new_child(egui::UiBuilder::new().max_rect(opt_r).layout(Layout::right_to_left(Align::Center)));
                oui.checkbox(&mut opt_out, RichText::new("Ignorar tema desta sala").size(12.0).color(W_Z300));
                // Filtros: Descobrir / Seus temas + pesquisa
                let filt = Rect::from_min_size(pos2(rect.left(), tabs.bottom()), vec2(w, 56.0));
                ui.painter().hline(filt.x_range(), filt.bottom(), Stroke::new(1.0_f32, W_Z800));
                let seg = Rect::from_min_size(pos2(filt.left() + 20.0, filt.center().y - 16.0), vec2(200.0, 32.0));
                ui.painter().rect_filled(seg, Rounding::same(8.0), W_Z900);
                for (i, (label, mine)) in [("Descobrir", false), ("Seus temas", true)].into_iter().enumerate() {
                    let r = Rect::from_min_size(pos2(seg.left() + 2.0 + i as f32 * 98.0, seg.top() + 2.0), vec2(98.0, 28.0));
                    let on = st.hub_mine == mine;
                    let resp = ui.interact(r, ui.id().with(("hub_scope", label)), Sense::click());
                    if on {
                        ui.painter().rect_filled(r, Rounding::same(6.0), W_Z800);
                    }
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, w_semibold(12.0), if on { W_Z50 } else { W_Z400 });
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        st.hub_mine = mine;
                    }
                }
                let search = Rect::from_min_max(pos2(seg.right() + 12.0, seg.top()), pos2(filt.right() - 20.0, seg.bottom()));
                ui.painter().rect(search, Rounding::same(8.0), W_Z900, Stroke::new(1.0_f32, W_Z700));
                crate::ui::svg_icon::paint(ui.painter(), "md_search", crate::ui::svg_icon::MD_SEARCH, pos2(search.left() + 18.0, search.center().y), 16.0, W_Z400);
                let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(search.left() + 32.0, search.top()), pos2(search.right() - 8.0, search.bottom()))).layout(Layout::left_to_right(Align::Center)));
                sui.add(
                    egui::TextEdit::singleline(&mut st.hub_query)
                        .frame(false)
                        .font(w_regular(13.0))
                        .text_color(W_Z50)
                        .hint_text(RichText::new("Pesquisar por nome, descrição ou autor").color(W_Z500))
                        .desired_width(search.width() - 40.0),
                );
                // Rodape: a dica da previa + "Abrir pagina de temas"
                let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 40.0), rect.max);
                ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0_f32, W_Z800));
                crate::ui::svg_icon::paint(ui.painter(), "md_visibility", crate::ui::svg_icon::MD_VISIBILITY, pos2(foot.left() + 28.0, foot.center().y), 14.0, W_Z400);
                ui.painter().text(
                    pos2(foot.left() + 42.0, foot.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Clique na imagem de um tema para vê-lo na sala antes de usar ou comprar — só você vê.",
                    w_regular(11.0),
                    W_Z400,
                );
                let lg = ui.painter().layout_no_wrap("Abrir página de temas".into(), w_semibold(11.0), W_Z400);
                let lr = Rect::from_min_size(pos2(foot.right() - 20.0 - lg.size().x, foot.center().y - lg.size().y / 2.0), lg.size());
                let lresp = ui.interact(lr, ui.id().with("hub_ws"), Sense::click());
                ui.painter().galley(lr.min, lg, if lresp.hovered() { W_Z100 } else { W_Z400 });
                if lresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    c.workshop = true;
                }

                // A lista
                let body = Rect::from_min_max(pos2(rect.left() + 20.0, filt.bottom() + 16.0), pos2(rect.right() - 20.0, foot.top() - 8.0));
                let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
                egui::ScrollArea::vertical().id_salt("hub_scroll").auto_shrink([false, false]).show(&mut bui, |ui| {
                    let bw = body.width() - 4.0;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // O que esta valendo agora, e o jeito de tirar
                    let current_id = if room_target { room_theme.clone() } else { worn.clone() };
                    let current = current_id.as_ref().and_then(|id| st.cache.get(id)).cloned();
                    let (row, _) = ui.allocate_exact_size(vec2(bw, 70.0), Sense::hover());
                    ui.painter().rect(row, Rounding::same(12.0), W_Z900.gamma_multiply(0.4), Stroke::new(1.0_f32, W_Z800));
                    let mini = Rect::from_min_size(pos2(row.left() + 10.0, row.top() + 10.0), vec2(80.0, 50.0));
                    if let Some(t) = current.as_ref() {
                        let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(mini));
                        let r = theme_preview(&mut mui, t, 80.0);
                        let _ = r;
                    } else {
                        ui.painter().rect(mini, Rounding::same(8.0), W_PAGE, Stroke::new(1.0_f32, W_Z800));
                    }
                    let tx = mini.right() + 12.0;
                    ui.painter().text(pos2(tx, row.top() + 16.0), egui::Align2::LEFT_CENTER, if room_target { "TEMA DA SALA" } else { "SEU TEMA" }, w_semibold(11.0), W_Z400);
                    ui.painter().text(
                        pos2(tx, row.top() + 34.0),
                        egui::Align2::LEFT_CENTER,
                        current.as_ref().map(|t| t.name.clone()).unwrap_or_else(|| if current_id.is_some() { "Carregando…".into() } else { "Sem tema".into() }),
                        w_semibold(14.0),
                        W_Z100,
                    );
                    let sub = if !room_target {
                        "Vale nas salas que não têm um tema próprio."
                    } else if current_id.is_some() {
                        "Todo mundo na sala vai ver o tema escolhido."
                    } else {
                        "Cada um vê o tema que escolheu para si"
                    };
                    ui.painter().text(pos2(tx, row.top() + 52.0), egui::Align2::LEFT_CENTER, sub, w_regular(11.0), W_Z400);
                    if current_id.is_some() {
                        let rb = Rect::from_min_size(pos2(row.right() - 10.0 - 120.0, row.center().y - 15.0), vec2(120.0, 30.0));
                        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(rb));
                        if w_button(&mut rui, 120.0, "Remover tema", None, WBtn::Outline, true) {
                            if room_target {
                                c.room = Some(None);
                            } else {
                                c.wear = Some(None);
                            }
                        }
                    }
                    ui.add_space(16.0);

                    let q = st.hub_query.trim().to_lowercase();
                    let source = if st.hub_mine { st.mine.iter().chain(st.owned.iter()).cloned().collect::<Vec<_>>() } else { st.workshop.clone() };
                    let mut seen = std::collections::HashSet::new();
                    let list: Vec<RoomTheme> = source
                        .into_iter()
                        .filter(|t| seen.insert(t.id.clone()))
                        .filter(|t| {
                            q.is_empty()
                                || t.name.to_lowercase().contains(&q)
                                || t.description.to_lowercase().contains(&q)
                                || t.author.as_ref().is_some_and(|a| a.display_name.to_lowercase().contains(&q))
                        })
                        .collect();
                    if st.hub_mine && !logged_in {
                        ui.label(RichText::new("Entre em uma conta para ver os temas que você criou ou comprou.").size(13.0).color(W_Z400));
                        return;
                    }
                    if list.is_empty() {
                        let msg = if st.loading {
                            "Carregando…".to_string()
                        } else if !q.is_empty() {
                            format!("Nenhum tema encontrado para “{}”.", st.hub_query.trim())
                        } else if st.hub_mine {
                            "Você ainda não tem temas. Os que você criar ou comprar aparecem aqui.".to_string()
                        } else {
                            "Ainda não há temas publicados.".to_string()
                        };
                        ui.label(RichText::new(msg).size(13.0).color(W_Z400));
                        return;
                    }
                    let cols = ((bw / 200.0).floor() as usize).clamp(1, 5);
                    let cw = (bw - 12.0 * (cols as f32 - 1.0)) / cols as f32;
                    for row in list.chunks(cols) {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            for t in row {
                                let cur = current_id.as_deref() == Some(t.id.as_str());
                                ui.allocate_ui_with_layout(vec2(cw, 0.0), Layout::top_down(Align::Min), |ui| {
                                    hub_card(ui, t, cw, cur, room_target, &mut c);
                                });
                            }
                        });
                        ui.add_space(12.0);
                    }
                });
            });
    }

    // --- Efeitos ---
    if c.close {
        st.hub_open = false;
    }
    if c.end_preview {
        st.preview_id = None;
    }
    if let Some(id) = c.preview {
        st.preview_id = Some(id);
        // A sala atras e o que se julga: fecha para mostrar.
        st.hub_open = false;
    }
    if let (Some(next), Some(t)) = (c.wear, tok.clone()) {
        st.preview_id = None;
        spawn_apply_personal_theme(next, Some(t), st.tx.clone(), ctx.clone());
    }
    if let (Some(id), Some(t)) = (c.buy, tok.clone()) {
        spawn_buy_theme(id, Some(t), st.tx.clone(), ctx.clone());
    }
    if c.workshop {
        st.hub_open = false;
        st.open_workshop(tok.clone(), ctx);
        app.room_docked = cfg!(feature = "mod_paginas_golive") && app.has_modification(crate::config::MOD_PAGINAS_GOLIVE);
    }
    if let Some(next) = c.room {
        if let Some(st) = app.themes_mod.as_mut() {
            st.preview_id = None;
        }
        app.send_tool_json(serde_json::json!({ "type": "room-theme-set", "theme": next }));
    }
    if opt_out != app.config.room_theme_opt_out {
        app.config.room_theme_opt_out = opt_out;
        app.config.save();
    }
}

// --- O tema na sala (`applyRoomTheme` do site) ---------------------------------------------------
//
// O site troca as variaveis da paleta (`--color-black`, `--color-zinc-950/900/800/700`, os tons de
// texto) no documento enquanto a sala esta aberta, e tudo que usa essas cores muda junto. O Lite
// desenha com cores fixas, entao faz o mesmo no fim do quadro: troca cada cor da paleta padrao
// pela do tema em tudo que foi desenhado (preenchimentos, bordas, linhas e textos). Nada de imagem
// ou video e tocado, e so roda com um tema ativo dentro da sala.

/// A paleta do tema ja "solida" (a cor como aparece sobre a pagina), como as `--room-*-solid`.
#[derive(Clone, Copy)]
pub struct ThemeRemap {
    pairs: [(u32, Color32); 16],
    len: usize,
}

fn key(c: Color32) -> u32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

fn flatten_over(top: Color32, under: Color32) -> Color32 {
    let [r, g, b, a] = top.to_srgba_unmultiplied();
    if a == 255 {
        return top;
    }
    let t = a as f32 / 255.0;
    let mix = |x: u8, y: u8| (x as f32 * t + y as f32 * (1.0 - t)).round() as u8;
    Color32::from_rgb(mix(r, under.r()), mix(g, under.g()), mix(b, under.b()))
}

impl ThemeRemap {
    pub fn from_spec(spec: &RoomThemeSpec) -> Self {
        let p = &spec.palette;
        let c = |h: &str, d: Color32| parse_hex_color32(h).unwrap_or(d);
        let page = flatten_over(c(&p.page, Color32::from_rgb(16, 16, 20)), Color32::BLACK);
        let surface = flatten_over(c(&p.surface, Color32::from_rgb(26, 26, 31)), page);
        let raised = flatten_over(c(&p.raised, Color32::from_rgb(35, 35, 41)), surface);
        let border = flatten_over(c(&p.border, Color32::from_rgb(49, 49, 57)), surface);
        let input = flatten_over(c(&p.input, Color32::from_rgb(67, 67, 77)), surface);
        let text = flatten_over(c(&p.text, Color32::from_rgb(233, 233, 236)), surface);
        let soft = flatten_over(c(&p.text_soft, Color32::from_rgb(161, 161, 170)), surface);
        let muted = flatten_over(c(&p.muted, Color32::from_rgb(113, 113, 122)), surface);
        let rgb = Color32::from_rgb;
        let pairs = [
            // Pagina (`--color-black`)
            (key(rgb(13, 17, 23)), page),
            // zinc-950 / 900 / 800 / 700 da sala nova
            (key(rgb(22, 27, 34)), surface),
            (key(rgb(28, 34, 43)), raised),
            (key(rgb(42, 49, 60)), border),
            (key(rgb(58, 66, 78)), input),
            // zinc-50 / 100 e o texto da sala -> texto
            (key(rgb(250, 250, 250)), text),
            (key(rgb(244, 244, 245)), text),
            (key(rgb(233, 233, 236)), text),
            // zinc-200 / 300 -> texto suave
            (key(rgb(228, 228, 231)), soft),
            (key(rgb(212, 212, 216)), soft),
            // zinc-400 / 500 (e os azulados da sala) -> apagado
            (key(rgb(161, 161, 170)), muted),
            (key(rgb(158, 160, 172)), muted),
            (key(rgb(113, 113, 122)), muted),
            (key(rgb(110, 113, 124)), muted),
            (u32::MAX, Color32::TRANSPARENT),
            (u32::MAX, Color32::TRANSPARENT),
        ];
        Self { pairs, len: 14 }
    }

    #[inline]
    fn map(&self, c: Color32) -> Color32 {
        if c.a() == 0 {
            return c;
        }
        let k = key(c);
        for &(from, to) in &self.pairs[..self.len] {
            if from == k {
                let a = c.to_srgba_unmultiplied()[3];
                return if a == 255 { to } else { Color32::from_rgba_unmultiplied(to.r(), to.g(), to.b(), a) };
            }
        }
        c
    }

    fn stroke(&self, s: &mut Stroke) {
        s.color = self.map(s.color);
    }

    fn shape(&self, shape: &mut egui::Shape) {
        use egui::Shape;
        match shape {
            Shape::Vec(v) => v.iter_mut().for_each(|s| self.shape(s)),
            Shape::Circle(c) => {
                c.fill = self.map(c.fill);
                self.stroke(&mut c.stroke);
            }
            Shape::Ellipse(e) => {
                e.fill = self.map(e.fill);
                self.stroke(&mut e.stroke);
            }
            Shape::LineSegment { stroke, .. } => {
                if let egui::epaint::ColorMode::Solid(c) = &mut stroke.color {
                    *c = self.map(*c);
                }
            }
            Shape::Path(p) => {
                p.fill = self.map(p.fill);
                if let egui::epaint::ColorMode::Solid(c) = &mut p.stroke.color {
                    *c = self.map(*c);
                }
            }
            Shape::Rect(r) => {
                // So retangulo de cor: um com textura e foto/video.
                if r.fill_texture_id == egui::TextureId::default() {
                    r.fill = self.map(r.fill);
                }
                self.stroke(&mut r.stroke);
            }
            Shape::Text(t) => {
                let base = t.override_text_color.unwrap_or_else(|| {
                    t.galley.job.sections.first().map(|s| s.format.color).unwrap_or(t.fallback_color)
                });
                let mapped = self.map(base);
                if mapped != base {
                    t.override_text_color = Some(mapped);
                }
                t.fallback_color = self.map(t.fallback_color);
            }
            _ => {}
        }
    }

    /// Troca as cores de tudo que foi desenhado neste quadro.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
        if !layers.contains(&egui::LayerId::background()) {
            layers.push(egui::LayerId::background());
        }
        ctx.graphics_mut(|g| {
            for id in layers {
                if let Some(list) = g.get_mut(id) {
                    let n = list.all_entries().len();
                    for i in 0..n {
                        list.mutate_shape(egui::layers::ShapeIdx(i), |cs| self.shape(&mut cs.shape));
                    }
                }
            }
        });
    }
}

/// A paleta a aplicar agora: o tema da sala (ou o vestido), so dentro da sala.
pub fn active_remap(app: &GoLiveLiteApp) -> Option<ThemeRemap> {
    if app.current_room.is_none() || app.room_docked {
        return None;
    }
    let st = app.themes_mod.as_ref()?;
    if st.editor_open {
        return Some(ThemeRemap::from_spec(&st.edit_spec));
    }
    if let Some(t) = st.preview_id.as_ref().and_then(|id| st.cache.get(id)) {
        return Some(ThemeRemap::from_spec(&t.spec));
    }
    st.active_spec.as_ref().map(ThemeRemap::from_spec)
}

/// Pinta degrade e/ou imagem de fundo do tema ativo no palco da sala.
pub fn paint_stage_theme_background(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, rect: Rect) {
    if app.current_room.is_none() || app.room_docked {
        return;
    }
    let spec_opt: Option<RoomThemeSpec> = {
        let Some(st) = app.themes_mod.as_ref() else { return };
        if st.editor_open {
            Some(st.edit_spec.clone())
        } else if let Some(t) = st.preview_id.as_ref().and_then(|id| st.cache.get(id)) {
            Some(t.spec.clone())
        } else {
            st.active_spec.clone()
        }
    };
    let Some(spec) = spec_opt else { return };

    if let Some(ref g) = spec.gradient {
        let from = parse_hex_color32(&spec.palette.page).unwrap_or(Color32::from_rgb(16, 16, 20));
        let to = parse_hex_color32(&g.to).unwrap_or(from);
        let rad = g.angle.to_radians();
        let (dx, dy) = (rad.sin(), -rad.cos());
        let half = (dx.abs() + dy.abs()) * 0.5;
        let span = (half * 2.0).max(0.1);
        let lerp_c = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            let ch = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
            Color32::from_rgb(ch(from.r(), to.r()), ch(from.g(), to.g()), ch(from.b(), to.b()))
        };
        let at = |nx: f32, ny: f32| lerp_c(((nx - 0.5) * dx + (ny - 0.5) * dy + half) / span);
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
        ui.painter().add(egui::Shape::mesh(mesh));
    }

    if let Some(ref bg) = spec.background {
        let url = bg.url.trim();
        if !url.is_empty() {
            if let Some(tex) = app.resolve_and_load_image(url, 1280) {
                ui.painter().image(
                    tex,
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                let alpha = (bg.dim.clamp(0.0, 0.95) * 255.0).round() as u8;
                if alpha > 0 {
                    ui.painter().rect_filled(rect, Rounding::ZERO, Color32::from_black_alpha(alpha));
                }
            }
        }
    }
}

#[cfg(test)]
mod remap_tests {
    use super::*;

    #[test]
    fn room_palette_is_swapped_for_the_theme() {
        let mut spec = RoomThemeSpec::default();
        spec.palette.page = "#ff0000".into();
        spec.palette.surface = "#00ff00".into();
        spec.palette.text = "#0000ff".into();
        let remap = ThemeRemap::from_spec(&spec);
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(crate::ui::theme::BG_MAIN))
                .show(ctx, |ui| {
                    ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 10.0)), 0.0, crate::ui::theme::BG_SURFACE);
                    ui.label(RichText::new("oi").color(crate::ui::theme::TEXT_PRIMARY));
                });
            remap.apply(ctx);
        });
        let mut fills = Vec::new();
        let mut text_colors = Vec::new();
        for cs in &out.shapes {
            match &cs.shape {
                egui::Shape::Rect(r) => fills.push(r.fill),
                egui::Shape::Text(t) => text_colors.push(t.override_text_color),
                _ => {}
            }
        }
        assert!(fills.contains(&Color32::from_rgb(255, 0, 0)), "pagina {fills:?}");
        assert!(fills.contains(&Color32::from_rgb(0, 255, 0)), "superficie {fills:?}");
        assert!(text_colors.contains(&Some(Color32::from_rgb(0, 0, 255))), "texto {text_colors:?}");
    }
}
