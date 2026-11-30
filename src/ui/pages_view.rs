//! Interface da modificacao "Paginas do Go Live":
//! Salas Publicas, Mapa de Salas (Painter nativo sem WebView), Chamados e Diretorio de Bots.

use egui::{pos2, vec2, Align, Color32, CursorIcon, Layout, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use tokio::sync::mpsc;

use crate::app::GoLiveLiteApp;
use crate::net::pages_api::{
    spawn_create_chamado, spawn_end_chamado, spawn_fetch_bots, spawn_fetch_chamados,
    spawn_fetch_map, spawn_fetch_rooms, spawn_install_bot_to_group, spawn_report_chamado,
    spawn_toggle_chamado_going, BotItem, ChamadoItem, GroupMapPin, PagesEvent,
    PublicGroupRoomItem, PublicRoomItem,
};
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BG_TILE, BORDER_SUBTLE,
    EMERALD, EMERALD_BRIGHT, GOLD, INDIGO, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PagesTab {
    Rooms,
    WorldMap,
    Chamados,
    Bots,
}

pub struct PagesState {
    pub open: bool,
    pub tab: PagesTab,
    pub search_query: String,
    pub rooms: Vec<PublicRoomItem>,
    pub group_rooms: Vec<PublicGroupRoomItem>,
    pub map_rooms: Vec<PublicRoomItem>,
    pub map_groups: Vec<GroupMapPin>,
    pub chamados: Vec<ChamadoItem>,
    pub bots: Vec<BotItem>,
    pub bots_total: u64,
    pub bots_has_more: bool,
    pub bots_sort: &'static str,
    pub rooms_sort: &'static str,
    pub last_rooms_refresh: Option<std::time::Instant>,
    pub map_filter: u8,
    pub map_search: String,
    pub picking_room_location: bool,
    pub pick_label: String,
    pub bot_group_picker: Option<String>,

    // Mapa interativo (pan / zoom)
    pub map_zoom: f32,
    pub map_pan: Vec2,

    // "Abrir chamado" (`NewChamadoDialog`)
    pub new_ch_open: bool,
    pub new_ch_kind: String,
    pub new_ch_what: String,
    pub new_ch_note: String,
    pub new_ch_slots: u64,
    pub new_ch_duration: u64,
    /// Sala para entrar depois de abrir um chamado.
    pub join_after: Option<String>,

    pub loading: bool,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    tx: mpsc::UnboundedSender<PagesEvent>,
    rx: mpsc::UnboundedReceiver<PagesEvent>,
}

impl PagesState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            tab: PagesTab::Rooms,
            search_query: String::new(),
            rooms: Vec::new(),
            group_rooms: Vec::new(),
            map_rooms: Vec::new(),
            map_groups: Vec::new(),
            chamados: Vec::new(),
            bots: Vec::new(),
            bots_total: 0,
            bots_has_more: false,
            bots_sort: "popular",
            rooms_sort: "people",
            last_rooms_refresh: None,
            map_filter: 0,
            map_search: String::new(),
            picking_room_location: false,
            pick_label: String::new(),
            bot_group_picker: None,
            map_zoom: 1.0,
            map_pan: Vec2::ZERO,
            new_ch_open: false,
            new_ch_kind: "play".to_string(),
            new_ch_what: String::new(),
            new_ch_note: String::new(),
            new_ch_slots: 4,
            new_ch_duration: 60,
            join_after: None,
            loading: false,
            status_msg: None,
            error_msg: None,
            tx,
            rx,
        }
    }

    pub fn open_with_tab(&mut self, tab: PagesTab, token: Option<String>, ctx: &egui::Context) {
        self.open = true;
        self.tab = tab;
        self.refresh_active_tab(token, ctx);
    }

    pub fn refresh_active_tab(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.loading = true;
        self.error_msg = None;
        match self.tab {
            PagesTab::Rooms => spawn_fetch_rooms(token, self.tx.clone(), ctx.clone()),
            PagesTab::WorldMap => spawn_fetch_map(token, self.tx.clone(), ctx.clone()),
            PagesTab::Chamados => spawn_fetch_chamados(token, self.tx.clone(), ctx.clone()),
            PagesTab::Bots => spawn_fetch_bots(
                self.search_query.clone(),
                self.bots_sort.to_string(),
                0,
                self.tx.clone(),
                ctx.clone(),
            ),
        }
    }

    pub fn drain_events(&mut self, token: Option<String>, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            self.loading = false;
            match ev {
                PagesEvent::RoomsLoaded(Ok((r, gr))) => {
                    self.rooms = r;
                    self.group_rooms = gr;
                }
                PagesEvent::RoomsLoaded(Err(e)) => self.error_msg = Some(e),
                PagesEvent::MapLoaded(Ok((r, g))) => {
                    self.map_rooms = r;
                    self.map_groups = g;
                }
                PagesEvent::MapLoaded(Err(e)) => self.error_msg = Some(e),
                PagesEvent::ChamadosLoaded(Ok(list)) => self.chamados = list,
                PagesEvent::ChamadosLoaded(Err(e)) => self.error_msg = Some(e),
                PagesEvent::ChamadoMutated(Ok(handle)) => {
                    self.error_msg = None;
                    if let Some(h) = handle {
                        // Chamado aberto: o autor vai direto para a sala dele.
                        self.new_ch_open = false;
                        self.new_ch_what.clear();
                        self.new_ch_note.clear();
                        self.join_after = Some(h);
                    }
                    spawn_fetch_chamados(token.clone(), self.tx.clone(), ctx.clone());
                }
                PagesEvent::ChamadoMutated(Err(e)) => self.error_msg = Some(e),
                PagesEvent::ChamadoReported(Ok(())) => self.status_msg = Some("Denúncia enviada.".to_string()),
                PagesEvent::ChamadoReported(Err(e)) => self.error_msg = Some(e),
                PagesEvent::BotsLoaded(Ok((list, total, more, append))) => {
                    if append {
                        self.bots.extend(list);
                    } else {
                        self.bots = list;
                    }
                    self.bots_total = total;
                    self.bots_has_more = more;
                }
                PagesEvent::BotsLoaded(Err(e)) => self.error_msg = Some(e),
                PagesEvent::BotInstalled(Ok(m)) => self.status_msg = Some(m),
                PagesEvent::BotInstalled(Err(e)) => self.error_msg = Some(e),
            }
        }
    }
}

/// Poligonos simplificados dos continentes em (longitude, latitude) para o mapa nativo ultraleve.
const CONTINENTS: &[&[(f32, f32)]] = &[
    // America do Norte
    &[(-168.0, 65.0), (-140.0, 70.0), (-95.0, 74.0), (-55.0, 52.0), (-80.0, 25.0), (-98.0, 19.0), (-84.0, 9.0), (-105.0, 20.0), (-125.0, 48.0), (-168.0, 65.0)],
    // America do Sul
    &[(-78.0, 9.0), (-62.0, 10.0), (-35.0, -6.0), (-39.0, -18.0), (-53.0, -33.0), (-68.0, -54.0), (-75.0, -45.0), (-71.0, -18.0), (-81.0, -5.0), (-78.0, 9.0)],
    // Europa
    &[(-9.0, 36.0), (-9.0, 44.0), (2.0, 51.0), (10.0, 58.0), (28.0, 70.0), (42.0, 65.0), (40.0, 45.0), (28.0, 41.0), (15.0, 38.0), (-5.0, 36.0)],
    // Africa
    &[(-17.0, 15.0), (-6.0, 35.0), (32.0, 31.0), (50.0, 12.0), (40.0, -12.0), (28.0, -33.0), (18.0, -34.0), (12.0, -15.0), (8.0, 4.0), (-17.0, 15.0)],
    // Asia
    &[(35.0, 42.0), (70.0, 72.0), (145.0, 70.0), (170.0, 65.0), (140.0, 42.0), (122.0, 30.0), (108.0, 15.0), (96.0, 16.0), (78.0, 8.0), (62.0, 24.0), (45.0, 14.0), (35.0, 42.0)],
    // Oceania
    &[(114.0, -22.0), (130.0, -12.0), (152.0, -24.0), (148.0, -38.0), (129.0, -32.0), (114.0, -22.0)],
];

fn lat_lng_to_screen(lat: f64, lng: f64, rect: Rect, zoom: f32, pan: Vec2) -> Pos2 {
    let nx = ((lng as f32 + 180.0) / 360.0) - 0.5;
    let ny = 0.5 - ((lat as f32 + 90.0) / 180.0);
    let cx = rect.center().x + pan.x + nx * rect.width() * zoom;
    let cy = rect.center().y + pan.y + ny * rect.height() * zoom;
    pos2(cx, cy)
}

fn screen_to_lat_lng(pos: Pos2, rect: Rect, zoom: f32, pan: Vec2) -> (f64, f64) {
    let nx = (pos.x - rect.center().x - pan.x) / (rect.width() * zoom).max(1.0);
    let ny = (pos.y - rect.center().y - pan.y) / (rect.height() * zoom).max(1.0);
    let lng = ((nx + 0.5) * 360.0 - 180.0).clamp(-180.0, 180.0) as f64;
    let lat = ((0.5 - ny) * 180.0 - 90.0).clamp(-85.0, 85.0) as f64;
    (lat, lng)
}

pub fn render_pages_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_PAGINAS_GOLIVE) {
        return;
    }
    let is_open = app.pages_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let token = app.config.account_token.clone();
    if let Some(ref mut st) = app.pages_mod {
        st.drain_events(token.clone(), ctx);
    }

    let self_user_id = app.self_user_id.clone();
    let logged_in = token.is_some();

    let mut ch_avatars: std::collections::HashMap<String, egui::TextureId> = std::collections::HashMap::new();
    let ch_urls: Vec<(String, Option<String>)> = app
        .pages_mod
        .as_ref()
        .map(|s| {
            s.chamados
                .iter()
                .filter_map(|c| c.author.as_ref().map(|a| (a.id.clone(), a.avatar_url.clone())))
                .collect()
        })
        .unwrap_or_default();
    for (uid, url) in ch_urls {
        if !ch_avatars.contains_key(&uid) {
            if let Some(t) = app.resolve_and_load_avatar(url.as_deref()) {
                ch_avatars.insert(uid, t);
            }
        }
    }
    #[cfg(feature = "mod_grupos")]
    let my_groups_list: Vec<(String, String)> = if app.has_modification(crate::config::MOD_GRUPOS) {
        app.groups_mod
            .as_ref()
            .map(|g| g.my_groups.iter().map(|x| (x.id.clone(), x.name.clone())).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    #[cfg(not(feature = "mod_grupos"))]
    let my_groups_list: Vec<(String, String)> = Vec::new();

    let mut open = true;
    let mut trigger_refresh = false;
    let mut join_room_req: Option<String> = None;
    let mut open_group_req: Option<String> = None;
    let mut pick_loc_send: Option<(f64, f64, String)> = None;
    let mut report_chamado_req: Option<String> = None;
    let mut load_more_bots = false;
    let mut install_bot_req: Option<(String, String)> = None;
    let mut create_chamado_req: Option<(String, String, String, u64, u64)> = None;
    let mut ch_clicks = ChamadoClicks::default();
    let me = self_user_id.clone().unwrap_or_default();

    if let Some(ref mut st) = app.pages_mod {
        if st.tab == PagesTab::Rooms {
            if st.last_rooms_refresh.is_none_or(|t| t.elapsed().as_secs() >= 8) {
                st.last_rooms_refresh = Some(std::time::Instant::now());
                trigger_refresh = true;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(8));
        }
    }

    centered_movable_window("Explorar Go Live", "golive_pages_modal", ctx, Vec2::new(820.0, 580.0))
        .open(&mut open)
        .resizable(true)
        .default_size(Vec2::new(820.0, 580.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(14.0))
                .inner_margin(egui::Margin::same(14.0)),
        )
        .show(ctx, |ui| {
            let Some(ref mut st) = app.pages_mod else {
                return;
            };
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.horizontal(|ui| {
                for (tab, label) in [
                    (PagesTab::Rooms, "Salas Publicas"),
                    (PagesTab::WorldMap, "Mapa de Salas"),
                    (PagesTab::Chamados, "Chamados"),
                    (PagesTab::Bots, "Diretorio de Bots"),
                ] {
                    let sel = st.tab == tab;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(label)
                                    .size(12.5)
                                    .semibold()
                                    .color(if sel { Color32::WHITE } else { TEXT_SECONDARY }),
                            )
                            .fill(if sel { BG_ELEVATED } else { Color32::TRANSPARENT })
                            .stroke(if sel { Stroke::new(1.0, BORDER_SUBTLE) } else { Stroke::NONE })
                            .rounding(Rounding::same(7.0))
                            .min_size(Vec2::new(118.0, 30.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        st.tab = tab;
                        trigger_refresh = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Atualizar").clicked() {
                        trigger_refresh = true;
                    }
                });
            });

            if let Some(ref err) = st.error_msg {
                ui.label(RichText::new(err).size(12.0).color(RED));
            } else if let Some(ref msg) = st.status_msg {
                ui.label(RichText::new(msg).size(12.0).color(EMERALD_BRIGHT));
            }
            ui.separator();

            match st.tab {
                PagesTab::Rooms => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut st.search_query)
                                .desired_width(220.0)
                                .hint_text("Filtrar por nome, descrição ou categoria..."),
                        );
                        for (sk, sl) in [("people", "Mais pessoas"), ("mics", "Microfones"), ("screens", "Telas")] {
                            if ui.selectable_label(st.rooms_sort == sk, RichText::new(sl).size(11.5)).clicked() {
                                st.rooms_sort = sk;
                            }
                        }
                        ui.label(
                            RichText::new(format!("{} salas públicas", st.rooms.len()))
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    });

                    let q = st.search_query.trim().to_lowercase();
                    let mut filtered: Vec<PublicRoomItem> = st
                        .rooms
                        .iter()
                        .filter(|r| {
                            q.is_empty()
                                || r.name.to_lowercase().contains(&q)
                                || r.description.to_lowercase().contains(&q)
                                || r.category.as_deref().unwrap_or("").to_lowercase().contains(&q)
                        })
                        .cloned()
                        .collect();
                    filtered.sort_by(|a, b| match st.rooms_sort {
                        "mics" => b.mic_count.cmp(&a.mic_count).then(b.user_count.cmp(&a.user_count)),
                        "screens" => b.screen_count.cmp(&a.screen_count).then(b.user_count.cmp(&a.user_count)),
                        _ => b.user_count.cmp(&a.user_count),
                    });
                    egui::ScrollArea::vertical().id_salt("pages_rooms_scroll").show(ui, |ui| {
                        for r in &filtered {
                            egui::Frame::none()
                                .fill(BG_TILE)
                                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&r.name)
                                                        .size(13.5)
                                                        .semibold()
                                                        .color(TEXT_PRIMARY),
                                                );
                                                if let Some(ref cat) = r.category {
                                                    ui.label(RichText::new(format!("[{cat}]")).size(11.0).color(INDIGO));
                                                }
                                                if r.has_password {
                                                    ui.label(RichText::new("• Senha").size(11.0).color(GOLD));
                                                }
                                            });
                                            if !r.description.is_empty() {
                                                ui.label(RichText::new(&r.description).size(12.0).color(TEXT_SECONDARY));
                                            }
                                            ui.horizontal(|ui| {
                                                if r.mic_count > 0 {
                                                    ui.label(RichText::new(format!("🎤 {}", r.mic_count)).size(11.0).color(TEXT_MUTED));
                                                }
                                                if r.screen_count > 0 {
                                                    ui.label(RichText::new(format!("🖥 {}", r.screen_count)).size(11.0).color(EMERALD_BRIGHT));
                                                }
                                                if r.camera_count > 0 {
                                                    ui.label(RichText::new(format!("📷 {}", r.camera_count)).size(11.0).color(TEXT_MUTED));
                                                }
                                                if r.video_source_count > 0 {
                                                    ui.label(RichText::new(format!("🎬 {}", r.video_source_count)).size(11.0).color(INDIGO));
                                                }
                                            });
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui.add(egui::Button::new("Entrar").fill(EMERALD)).clicked() {
                                                join_room_req = Some(r.name.clone());
                                            }
                                            let cap = r
                                                .member_limit
                                                .map(|m| format!("{}/{}", r.user_count, m))
                                                .unwrap_or_else(|| format!("{} online", r.user_count));
                                            ui.label(RichText::new(cap).size(12.0).color(EMERALD_BRIGHT));
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                        if !st.group_rooms.is_empty() {
                            ui.add_space(6.0);
                            ui.label(RichText::new("Salas de Voz em Grupos").size(13.0).semibold().color(TEXT_SECONDARY));
                            for gr in &st.group_rooms {
                                egui::Frame::none()
                                    .fill(BG_TILE)
                                    .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                    .rounding(Rounding::same(9.0))
                                    .inner_margin(egui::Margin::symmetric(12.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} / {}",
                                                    gr.group_name,
                                                    gr.channel_name.as_deref().unwrap_or("voz")
                                                ))
                                                .size(12.5)
                                                .semibold()
                                                .color(TEXT_PRIMARY),
                                            );
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui.button("Entrar").clicked() {
                                                    join_room_req = Some(gr.room_name.clone());
                                                }
                                                ui.label(
                                                    RichText::new(format!("{} online", gr.user_count))
                                                        .size(11.5)
                                                        .color(INDIGO),
                                                );
                                            });
                                        });
                                    });
                                ui.add_space(3.0);
                            }
                        }
                    });
                }
                PagesTab::WorldMap => {
                    if st.picking_room_location {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(16, 48, 38))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Clique no mapa para definir o local da sua sala:").size(12.0).semibold().color(EMERALD_BRIGHT));
                                    ui.add(egui::TextEdit::singleline(&mut st.pick_label).desired_width(150.0).hint_text("Cidade/Label (opcional)"));
                                    if ui.small_button("Cancelar").clicked() {
                                        st.picking_room_location = false;
                                    }
                                });
                            });
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (fid, flbl) in [(0u8, "Tudo"), (1u8, "Salas"), (2u8, "Grupos")] {
                            if ui.selectable_label(st.map_filter == fid, RichText::new(flbl).size(11.5)).clicked() {
                                st.map_filter = fid;
                            }
                        }
                        ui.add(egui::TextEdit::singleline(&mut st.map_search).desired_width(160.0).hint_text("Buscar no mapa..."));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Reset").clicked() {
                                st.map_zoom = 1.0;
                                st.map_pan = Vec2::ZERO;
                            }
                            if ui.small_button("+").clicked() {
                                st.map_zoom = (st.map_zoom * 1.35).min(6.0);
                            }
                            if ui.small_button("-").clicked() {
                                st.map_zoom = (st.map_zoom / 1.35).max(1.0);
                            }
                        });
                    });

                    let avail = ui.available_size();
                    let (rect, resp) = ui.allocate_exact_size(
                        vec2(avail.x, (avail.y - 8.0).max(260.0)),
                        Sense::click_and_drag(),
                    );
                    if resp.dragged() {
                        st.map_pan += resp.drag_delta();
                    }
                    if resp.hovered() {
                        let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
                        if scroll_y.abs() > 0.1 {
                            let factor = if scroll_y > 0.0 { 1.15 } else { 1.0 / 1.15 };
                            st.map_zoom = (st.map_zoom * factor).clamp(1.0, 6.0);
                        }
                    }
                    if st.picking_room_location && resp.clicked() && !resp.dragged() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let (lat, lng) = screen_to_lat_lng(pos, rect, st.map_zoom, st.map_pan);
                            pick_loc_send = Some((lat, lng, st.pick_label.trim().to_string()));
                            st.picking_room_location = false;
                        }
                    }
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, Rounding::same(10.0), Color32::from_rgb(13, 18, 28));
                    painter.rect_stroke(rect, Rounding::same(10.0), Stroke::new(1.0, BORDER_SUBTLE));

                    // Grade lat/lng sutil
                    for lat in [-60.0, -30.0, 0.0, 30.0, 60.0] {
                        let a = lat_lng_to_screen(lat, -180.0, rect, st.map_zoom, st.map_pan);
                        let b = lat_lng_to_screen(lat, 180.0, rect, st.map_zoom, st.map_pan);
                        painter.line_segment([a, b], Stroke::new(0.6, Color32::from_rgb(28, 36, 50)));
                    }

                    // Continentes em contorno vetorial leve
                    for poly in CONTINENTS {
                        let pts: Vec<Pos2> = poly
                            .iter()
                            .map(|&(lng, lat)| lat_lng_to_screen(lat as f64, lng as f64, rect, st.map_zoom, st.map_pan))
                            .collect();
                        for w in pts.windows(2) {
                            painter.line_segment([w[0], w[1]], Stroke::new(1.4, Color32::from_rgb(64, 80, 108)));
                        }
                    }

                    let mq = st.map_search.trim().to_lowercase();
                    // Pinos de salas (verde)
                    if st.map_filter == 0 || st.map_filter == 1 {
                        for r in &st.map_rooms {
                            let Some(ref loc) = r.location else { continue };
                            if !mq.is_empty() && !r.name.to_lowercase().contains(&mq) && !loc.label.as_deref().unwrap_or("").to_lowercase().contains(&mq) {
                                continue;
                            }
                            let p = lat_lng_to_screen(loc.lat, loc.lng, rect, st.map_zoom, st.map_pan);
                            if !rect.contains(p) {
                                continue;
                            }
                            painter.circle_filled(p, 7.0, EMERALD);
                            painter.circle_stroke(p, 7.0, Stroke::new(1.5, Color32::WHITE));
                            let pin_resp = ui.interact(
                                Rect::from_center_size(p, vec2(18.0, 18.0)),
                                ui.id().with(("map_room", &r.name)),
                                Sense::click(),
                            );
                            if pin_resp.hovered() {
                                egui::show_tooltip_at_pointer(ctx, ui.layer_id(), egui::Id::new("map_tip"), |ui| {
                                    ui.label(RichText::new(&r.name).semibold());
                                    ui.label(format!("{} pessoas • {}", r.user_count, loc.label.as_deref().unwrap_or("")));
                                    ui.label(RichText::new("Clique para entrar").color(EMERALD_BRIGHT));
                                });
                            }
                            if pin_resp.clicked() && !st.picking_room_location {
                                join_room_req = Some(r.name.clone());
                            }
                        }
                    }

                    // Pinos de grupos (azul)
                    if st.map_filter == 0 || st.map_filter == 2 {
                        for g in &st.map_groups {
                            if !mq.is_empty() && !g.name.to_lowercase().contains(&mq) && !g.location_label.as_deref().unwrap_or("").to_lowercase().contains(&mq) {
                                continue;
                            }
                            let p = lat_lng_to_screen(g.lat, g.lng, rect, st.map_zoom, st.map_pan);
                            if !rect.contains(p) {
                                continue;
                            }
                            painter.circle_filled(p, 6.5, INDIGO);
                            painter.circle_stroke(p, 6.5, Stroke::new(1.5, Color32::WHITE));
                            let pin_resp = ui.interact(
                                Rect::from_center_size(p, vec2(18.0, 18.0)),
                                ui.id().with(("map_grp", &g.id)),
                                Sense::click(),
                            );
                            if pin_resp.hovered() {
                                egui::show_tooltip_at_pointer(ctx, ui.layer_id(), egui::Id::new("map_grp_tip"), |ui| {
                                    ui.label(RichText::new(format!("Grupo: {}", g.name)).semibold());
                                    ui.label(format!("{} • {}", g.count, g.location_label.as_deref().unwrap_or("")));
                                });
                            }
                            if pin_resp.clicked() && !st.picking_room_location {
                                open_group_req = Some(g.id.clone());
                            }
                        }
                    }
                }
                PagesTab::Chamados => {
                    egui::ScrollArea::vertical().id_salt("pages_chamados_scroll").show(ui, |ui| {
                        render_chamados_panel(ui, st, &me, logged_in, &ch_avatars, &mut ch_clicks);
                    });
                }
                PagesTab::Bots => {
                    ui.horizontal_wrapped(|ui| {
                        let changed = ui
                            .add(
                                egui::TextEdit::singleline(&mut st.search_query)
                                    .desired_width(210.0)
                                    .hint_text("Buscar bot por nome ou @..."),
                            )
                            .lost_focus();
                        if ui.button("Buscar").clicked() || changed {
                            trigger_refresh = true;
                        }
                        for (skey, slabel) in [("popular", "Populares"), ("recent", "Recentes")] {
                            if ui.selectable_label(st.bots_sort == skey, slabel).clicked() {
                                st.bots_sort = skey;
                                trigger_refresh = true;
                            }
                        }
                        ui.label(RichText::new(format!("{} bots", st.bots_total)).size(11.5).color(TEXT_MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Criar bot ↗").clicked() {
                                crate::ui::external_link::request("https://golive.nemtudo.me/developers");
                            }
                        });
                    });
                    egui::ScrollArea::vertical().id_salt("pages_bots_scroll").show(ui, |ui| {
                        for bot in &st.bots {
                            egui::Frame::none()
                                .fill(BG_TILE)
                                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                if bot.online {
                                                    ui.label(RichText::new("●").size(10.0).color(EMERALD_BRIGHT));
                                                }
                                                ui.label(RichText::new(&bot.display_name).size(13.0).semibold().color(TEXT_PRIMARY));
                                                ui.label(RichText::new(format!("@{}", bot.username)).size(11.5).color(INDIGO));
                                                if bot.verified {
                                                    ui.label(RichText::new("Verificado").size(11.0).color(EMERALD_BRIGHT));
                                                }
                                            });
                                            if let Some(ref d) = bot.description {
                                                ui.label(RichText::new(d).size(11.5).color(TEXT_SECONDARY));
                                            }
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if !my_groups_list.is_empty() && logged_in {
                                                let picking = st.bot_group_picker.as_deref() == Some(bot.id.as_str());
                                                if ui.small_button(if picking { "Fechar" } else { "+ Grupo" }).clicked() {
                                                    st.bot_group_picker = if picking { None } else { Some(bot.id.clone()) };
                                                }
                                            }
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} cmds • {} grupos",
                                                    bot.commands_count, bot.rooms_count
                                                ))
                                                .size(11.5)
                                                .color(TEXT_MUTED),
                                            );
                                        });
                                    });
                                    if st.bot_group_picker.as_deref() == Some(bot.id.as_str()) {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Adicionar ao grupo:").size(11.0).color(TEXT_MUTED));
                                            for (gid, gname) in &my_groups_list {
                                                if ui.small_button(gname).clicked() {
                                                    install_bot_req = Some((gid.clone(), bot.id.clone()));
                                                    st.bot_group_picker = None;
                                                }
                                            }
                                        });
                                    }
                                });
                            ui.add_space(4.0);
                        }
                        if st.bots_has_more {
                            ui.add_space(6.0);
                            if ui.button("Carregar mais bots").clicked() {
                                load_more_bots = true;
                            }
                        }
                    });
                }
            }
        });

    if let Some(ref mut st) = app.pages_mod {
        if !open {
            st.open = false;
        }
        if trigger_refresh {
            st.refresh_active_tab(token.clone(), ctx);
        }
        if ch_clicks.open_new {
            st.new_ch_open = true;
            st.error_msg = None;
        }
        if st.new_ch_open {
            create_chamado_req = render_new_chamado_dialog(ctx, st);
        }
        if let (Some((kind, what, note, slots, dur)), Some(tok)) = (create_chamado_req, token.clone()) {
            st.loading = true;
            spawn_create_chamado(kind, what, note, slots, dur, tok, st.tx.clone(), ctx.clone());
        }
        if let (Some((id, going)), Some(tok)) = (ch_clicks.going, token.clone()) {
            spawn_toggle_chamado_going(id, going, tok, st.tx.clone(), ctx.clone());
        }
        if let (Some(id), Some(tok)) = (ch_clicks.end, token.clone()) {
            spawn_end_chamado(id, tok, st.tx.clone(), ctx.clone());
        }
        if let (Some(id), Some(tok)) = (ch_clicks.report.or(report_chamado_req), token.clone()) {
            spawn_report_chamado(id, "Conteúdo impróprio".into(), tok, st.tx.clone(), ctx.clone());
        }
        if load_more_bots {
            st.loading = true;
            spawn_fetch_bots(
                st.search_query.clone(),
                st.bots_sort.to_string(),
                st.bots.len() as u64,
                st.tx.clone(),
                ctx.clone(),
            );
        }
        if let (Some((gid, bid)), Some(tok)) = (install_bot_req, token.clone()) {
            spawn_install_bot_to_group(gid, bid, tok, st.tx.clone(), ctx.clone());
        }
        if let Some(h) = ch_clicks.enter.or_else(|| st.join_after.take()) {
            join_room_req = Some(h);
        }
        if join_room_req.is_some() || open_group_req.is_some() {
            st.open = false;
        }
    }

    if let Some((lat, lng, label)) = pick_loc_send {
        let lbl_val = if label.is_empty() { serde_json::Value::Null } else { serde_json::Value::String(label) };
        app.send_ws_json(serde_json::json!({
            "type": "room-location-set",
            "location": { "lat": lat, "lng": lng, "label": lbl_val }
        }));
    }
    if let Some(gid) = open_group_req {
        #[cfg(feature = "mod_grupos")]
        if app.has_modification(crate::config::MOD_GRUPOS) {
            let tok = app.config.account_token.clone();
            let gm = app.groups_mod.get_or_insert_with(|| Box::new(crate::ui::groups_view::GroupsModState::new()));
            gm.open_group_by_id(&gid, tok, ctx);
        }
        #[cfg(not(feature = "mod_grupos"))]
        let _ = gid;
    }

    if let Some(room) = join_room_req {
        app.join_room_by_handle(&room);
    }
}

// --- Chamados (`components/chamados/Chamados.tsx`) ---------------------------------------------

const CH_Z950: Color32 = Color32::from_rgb(22, 27, 34);
const CH_Z900: Color32 = Color32::from_rgb(28, 34, 43);
const CH_Z800: Color32 = Color32::from_rgb(42, 49, 60);
const CH_Z700: Color32 = Color32::from_rgb(58, 66, 78);
const CH_Z500: Color32 = Color32::from_rgb(113, 113, 122);
const CH_Z400: Color32 = Color32::from_rgb(161, 161, 170);
const CH_Z300: Color32 = Color32::from_rgb(212, 212, 216);
const CH_Z100: Color32 = Color32::from_rgb(244, 244, 245);
const CH_Z50: Color32 = Color32::from_rgb(250, 250, 250);
const CH_KINDS: [(&str, &str, &str, &str, &str); 4] = [
    // (tipo, rotulo, "chama pra ...", "Qual ...?", exemplo)
    ("play", "Jogar", "chama pra jogar", "Qual jogo?", "Ex.: Minecraft"),
    ("watch", "Assistir", "chama pra assistir", "O que vão assistir?", "Ex.: Interestelar"),
    ("talk", "Conversar", "chama pra conversar", "Sobre o quê?", "Ex.: papo de fim de noite"),
    ("study", "Estudar", "chama pra estudar", "Estudar o quê?", "Ex.: prova de química"),
];
const CH_SLOT_OPTIONS: [u64; 8] = [2, 3, 4, 5, 6, 8, 10, 0];
const CH_DURATIONS: [u64; 4] = [30, 60, 120, 240];

fn ch_semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
}

fn ch_kind(kind: &str) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    CH_KINDS.iter().copied().find(|k| k.0 == kind).unwrap_or(CH_KINDS[0])
}

#[derive(Default)]
struct ChamadoClicks {
    enter: Option<String>,
    going: Option<(String, bool)>,
    end: Option<String>,
    report: Option<String>,
    open_new: bool,
}

/// `ChamadosPanel`: titulo + "Abrir chamado", e uma linha por chamado (foto 36, o que vai rolar,
/// quem chama · vagas) com "Entrar"; o seu vem primeiro, com "Encerrar".
fn render_chamados_panel(
    ui: &mut egui::Ui,
    st: &PagesState,
    me: &str,
    logged_in: bool,
    avatars: &std::collections::HashMap<String, egui::TextureId>,
    clicks: &mut ChamadoClicks,
) {
    let mine = st.chamados.iter().find(|c| !me.is_empty() && c.author_id() == me);
    let mut list: Vec<&ChamadoItem> = Vec::new();
    if let Some(m) = mine {
        list.push(m);
    }
    list.extend(st.chamados.iter().filter(|c| mine.map_or(true, |m| m.id != c.id)));

    egui::Frame::none()
        .fill(CH_Z950)
        .stroke(Stroke::new(1.0_f32, CH_Z800))
        .rounding(Rounding::same(16.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Chamados").size(14.0).semibold().color(CH_Z100));
                if !st.chamados.is_empty() {
                    ui.label(RichText::new(st.chamados.len().to_string()).size(12.0).color(CH_Z400));
                }
                if mine.is_none() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let g = ui.painter().layout_no_wrap("Abrir chamado".into(), ch_semibold(12.0), CH_Z950);
                        let (r, resp) = ui.allocate_exact_size(vec2(10.0 + 14.0 + 4.0 + g.size().x + 10.0, 26.0), if logged_in { Sense::click() } else { Sense::hover() });
                        let a = if logged_in { 1.0 } else { 0.4 };
                        let fill = if resp.hovered() && logged_in { Color32::from_rgb(228, 228, 231) } else { CH_Z50 };
                        ui.painter().rect_filled(r, Rounding::same(8.0), fill.gamma_multiply(a));
                        crate::ui::svg_icon::paint(ui.painter(), "md_add", crate::ui::svg_icon::MD_ADD, pos2(r.left() + 17.0, r.center().y), 14.0, CH_Z950.gamma_multiply(a));
                        ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, CH_Z950);
                        let resp = if logged_in { resp } else { resp.on_hover_text("Entre na sua conta para abrir um chamado.") };
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && logged_in {
                            clicks.open_new = true;
                        }
                    });
                }
            });
            ui.add_space(8.0);
            if st.chamados.is_empty() {
                // Caixa tracejada: "Ninguem chamando agora..."
                let text = "Ninguém chamando agora. Abra o primeiro: diga o que vai rolar e quem quiser entra.";
                let w = ui.available_width();
                let g = ui.fonts(|f| f.layout(text.to_string(), egui::FontId::proportional(14.0), CH_Z400, w - 24.0));
                let (r, resp) = ui.allocate_exact_size(vec2(w, g.size().y + 32.0), Sense::click());
                let col = if resp.hovered() { CH_Z500 } else { CH_Z700 };
                let mut x = r.left() + 12.0;
                while x < r.right() - 12.0 {
                    ui.painter().line_segment([pos2(x, r.top()), pos2((x + 5.0).min(r.right() - 12.0), r.top())], Stroke::new(1.0_f32, col));
                    ui.painter().line_segment([pos2(x, r.bottom()), pos2((x + 5.0).min(r.right() - 12.0), r.bottom())], Stroke::new(1.0_f32, col));
                    x += 9.0;
                }
                let mut y = r.top() + 12.0;
                while y < r.bottom() - 12.0 {
                    ui.painter().line_segment([pos2(r.left(), y), pos2(r.left(), (y + 5.0).min(r.bottom() - 12.0))], Stroke::new(1.0_f32, col));
                    ui.painter().line_segment([pos2(r.right(), y), pos2(r.right(), (y + 5.0).min(r.bottom() - 12.0))], Stroke::new(1.0_f32, col));
                    y += 9.0;
                }
                ui.painter().galley(pos2(r.left() + 12.0, r.top() + 16.0), g, CH_Z400);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && logged_in {
                    clicks.open_new = true;
                }
                return;
            }
            for c in list {
                let is_mine = !me.is_empty() && c.author_id() == me;
                let full = c.full();
                let spots = c.spots_left();
                let in_room = c.live.as_ref().map_or(0, |l| l.people_count);
                let (_, _, calls, _, _) = ch_kind(&c.kind);
                let meta = if full {
                    "Lotado".to_string()
                } else if in_room > 0 {
                    if in_room == 1 { "1 na sala".to_string() } else { format!("{in_room} na sala") }
                } else if let Some(s) = spots {
                    if s == 1 { "1 vaga".to_string() } else { format!("{s} vagas") }
                } else {
                    "Sala vazia, por enquanto".to_string()
                };
                let who = if is_mine { "Seu chamado".to_string() } else { format!("{} {}", c.author_name(), calls) };
                let w = ui.available_width();
                let (row, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(row, Rounding::same(8.0), CH_Z900);
                }
                let av = Rect::from_min_size(pos2(row.left() + 8.0, row.center().y - 18.0), vec2(36.0, 36.0));
                if let Some(&tex) = avatars.get(c.author_id()) {
                    crate::ui::icons::paint_circular_avatar(ui.painter(), av, tex, Stroke::NONE);
                } else {
                    ui.painter().circle_filled(av.center(), 18.0, CH_Z800);
                    let initial = c.author_name().chars().next().unwrap_or('?').to_uppercase().to_string();
                    ui.painter().text(av.center(), egui::Align2::CENTER_CENTER, initial, ch_semibold(14.0), CH_Z300);
                }
                let btn_w = if c.handle.is_some() { 114.0 } else { 0.0 } + if is_mine && c.is_open() { 82.0 } else if !is_mine && logged_in && c.is_open() { 154.0 } else { 0.0 };
                let tx = av.right() + 12.0;
                let max_w = (row.right() - 8.0 - btn_w - tx).max(40.0);
                let mut job = egui::text::LayoutJob::simple_singleline(c.what.clone(), ch_semibold(14.0), CH_Z100);
                job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
                let g1 = ui.fonts(|f| f.layout_job(job));
                let mut job2 = egui::text::LayoutJob::default();
                job2.append(&format!("{who} · "), 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.0), CH_Z400));
                job2.append(
                    &meta,
                    0.0,
                    egui::TextFormat::simple(
                        if full { ch_semibold(12.0) } else { egui::FontId::proportional(12.0) },
                        if full { Color32::from_rgb(248, 113, 113) } else { CH_Z400 },
                    ),
                );
                job2.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
                let g2 = ui.fonts(|f| f.layout_job(job2));
                let top = row.center().y - (g1.size().y + g2.size().y) / 2.0;
                let h1 = g1.size().y;
                ui.painter().galley(pos2(tx, top), g1, CH_Z100);
                ui.painter().galley(pos2(tx, top + h1), g2, CH_Z400);

                // Botoes a direita: [Encerrar | To dentro] [Entrar]
                let mut x = row.right() - 8.0;
                let small = |ui: &mut egui::Ui, x: &mut f32, label: &str, active: bool, enabled: bool, id: &str| -> bool {
                    let g = ui.painter().layout_no_wrap(label.to_string(), ch_semibold(12.0), CH_Z300);
                    let bw = g.size().x + 16.0;
                    let r = Rect::from_min_size(pos2(*x - bw, row.center().y - 12.0), vec2(bw, 24.0));
                    *x -= bw + 6.0;
                    let resp = ui.interact(r, ui.id().with(("ch_btn", id, &c.id)), if enabled { Sense::click() } else { Sense::hover() });
                    let a = if enabled { 1.0 } else { 0.4 };
                    let fill = if active { CH_Z900 } else if resp.hovered() && enabled { CH_Z950 } else { Color32::TRANSPARENT };
                    ui.painter().rect(r, Rounding::same(6.0), fill, Stroke::new(1.0_f32, CH_Z700.gamma_multiply(a)));
                    ui.painter().galley(r.center() - g.size() / 2.0, g, CH_Z300.gamma_multiply(a));
                    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                };
                if let Some(h) = c.handle.clone() {
                    if small(ui, &mut x, "Link", false, true, "copy") {
                        ui.ctx().copy_text(format!("https://golive.nemtudo.me/room/{h}"));
                    }
                    if small(ui, &mut x, "Entrar", false, !full || is_mine, "enter") {
                        clicks.enter = Some(h);
                    }
                }
                if c.is_open() {
                    if is_mine {
                        if small(ui, &mut x, "Encerrar", false, true, "end") {
                            clicks.end = Some(c.id.clone());
                        }
                    } else if logged_in {
                        if small(ui, &mut x, "Denunciar", false, true, "rep") {
                            clicks.report = Some(c.id.clone());
                        }
                        let going = c.im_going(me);
                        let label = if going { "✓ Tô dentro" } else { "Tô dentro" };
                        if small(ui, &mut x, label, going, going || spots != Some(0), "going") {
                            clicks.going = Some((c.id.clone(), !going));
                        }
                    }
                }
                if resp.clicked() {
                    if let Some(h) = c.handle.clone() {
                        if !full || is_mine {
                            clicks.enter = Some(h);
                        }
                    }
                }
            }
        });
}

/// `NewChamadoDialog`: `max-w-lg rounded-2xl p-6`, tipo em 4 botoes, "o que", frase, vagas e duracao.
fn render_new_chamado_dialog(ctx: &egui::Context, st: &mut PagesState) -> Option<(String, String, String, u64, u64)> {
    let screen = ctx.screen_rect();
    let mut submit = None;
    let mut close = false;
    let backdrop = egui::Area::new(egui::Id::new("golive_ch_new_backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(128));
            resp.clicked()
        })
        .inner;
    if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    let w = (screen.width() - 32.0).min(512.0);
    egui::Area::new(egui::Id::new("golive_ch_new"))
        .order(egui::Order::Tooltip)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(pos2(screen.center().x, screen.top() + screen.height() * 0.08))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(CH_Z950)
                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
                .rounding(Rounding::same(16.0))
                .inner_margin(egui::Margin::same(24.0))
                .show(ui, |ui| {
                    ui.set_width(w - 48.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Abrir chamado").size(18.0).semibold().color(CH_Z50));
                            ui.add_space(2.0);
                            ui.label(RichText::new("Chame o pessoal do Go Live. Todo mundo vê na home e pode entrar.").size(12.0).color(CH_Z400));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, Rounding::same(8.0), CH_Z900);
                            }
                            crate::ui::svg_icon::paint(ui.painter(), "md_close", crate::ui::svg_icon::MD_CLOSE, r.center(), 20.0, if resp.hovered() { CH_Z300 } else { CH_Z400 });
                            if resp.on_hover_text("Fechar").clicked() {
                                close = true;
                            }
                        });
                    });
                    let field_label = |ui: &mut egui::Ui, label: &str, hint: Option<String>| {
                        ui.add_space(20.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(label).size(14.0).semibold().color(CH_Z100));
                            if let Some(h) = hint {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(h).size(11.0).color(CH_Z500));
                                });
                            }
                        });
                        ui.add_space(8.0);
                    };
                    let chip = |ui: &mut egui::Ui, label: &str, active: bool, size: Vec2| -> bool {
                        let (r, resp) = ui.allocate_exact_size(size, Sense::click());
                        let (fill, stroke, fg) = if active {
                            (CH_Z50, Stroke::NONE, CH_Z950)
                        } else {
                            (if resp.hovered() { CH_Z900 } else { Color32::TRANSPARENT }, Stroke::new(1.0_f32, CH_Z800), CH_Z300)
                        };
                        ui.painter().rect(r, Rounding::same(8.0), fill, stroke);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, ch_semibold(14.0), fg);
                        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                    };

                    field_label(ui, "Pra quê?", None);
                    let bw = (ui.available_width() - 18.0) / 4.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (k, label, ..) in CH_KINDS {
                            if chip(ui, label, st.new_ch_kind == k, vec2(bw, 44.0)) {
                                st.new_ch_kind = k.to_string();
                            }
                        }
                    });
                    let (_, _, _, what_label, example) = ch_kind(&st.new_ch_kind);
                    field_label(ui, what_label, None);
                    let input = |ui: &mut egui::Ui, text: &mut String, hint: &str, limit: usize, rows: usize, id: &str| {
                        let fid = egui::Id::new(id);
                        let focused = ui.memory(|m| m.has_focus(fid));
                        egui::Frame::none()
                            .fill(CH_Z950)
                            .stroke(Stroke::new(1.0_f32, if focused { CH_Z500 } else { CH_Z700 }))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                            .show(ui, |ui| {
                                let te = if rows > 1 { egui::TextEdit::multiline(text).desired_rows(rows) } else { egui::TextEdit::singleline(text) };
                                ui.add(
                                    te.id(fid)
                                        .frame(false)
                                        .char_limit(limit)
                                        .font(egui::FontId::proportional(if rows > 1 { 14.0 } else { 16.0 }))
                                        .text_color(CH_Z50)
                                        .hint_text(RichText::new(hint).color(CH_Z500))
                                        .desired_width(ui.available_width()),
                                );
                            });
                    };
                    input(ui, &mut st.new_ch_what, example, 60, 1, "ch_what");
                    field_label(ui, "Uma frase (opcional)", Some(format!("{}/140", st.new_ch_note.chars().count())));
                    input(ui, &mut st.new_ch_note, "Ex.: falta mais 2 pro squad, chega aí", 140, 2, "ch_note");
                    field_label(ui, "Quantas pessoas, com você?", None);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for opt in CH_SLOT_OPTIONS {
                            let label = if opt == 0 { "Sem limite".to_string() } else { opt.to_string() };
                            let tw = ui.fonts(|f| f.layout_no_wrap(label.clone(), ch_semibold(14.0), CH_Z50).size().x);
                            if chip(ui, &label, st.new_ch_slots == opt, vec2(tw + 24.0, 32.0)) {
                                st.new_ch_slots = opt;
                            }
                        }
                    });
                    field_label(ui, "Fica no ar por", None);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for opt in CH_DURATIONS {
                            let label = if opt < 60 { format!("{opt} min") } else { format!("{} h", opt / 60) };
                            let tw = ui.fonts(|f| f.layout_no_wrap(label.clone(), ch_semibold(14.0), CH_Z50).size().x);
                            if chip(ui, &label, st.new_ch_duration == opt, vec2(tw + 24.0, 32.0)) {
                                st.new_ch_duration = opt;
                            }
                        }
                    });
                    if let Some(err) = st.error_msg.clone() {
                        ui.add_space(16.0);
                        ui.label(RichText::new(err).size(14.0).color(Color32::from_rgb(248, 113, 113)));
                    }
                    ui.add_space(24.0);
                    let can = !st.new_ch_what.trim().is_empty() && !st.loading;
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), if can { Sense::click() } else { Sense::hover() });
                    let a = if can { 1.0 } else { 0.4 };
                    let fill = if resp.hovered() && can { Color32::from_rgb(228, 228, 231) } else { CH_Z50 };
                    ui.painter().rect_filled(r, Rounding::same(8.0), fill.gamma_multiply(a));
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Abrir chamado e entrar", ch_semibold(16.0), CH_Z950.gamma_multiply(a));
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && can {
                        submit = Some((
                            st.new_ch_kind.clone(),
                            st.new_ch_what.trim().to_string(),
                            st.new_ch_note.trim().to_string(),
                            st.new_ch_slots,
                            st.new_ch_duration,
                        ));
                    }
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Ele sai do ar sozinho quando o tempo acaba ou a sala esvazia.").size(12.0).color(CH_Z400));
                    });
                });
        });
    if close {
        st.new_ch_open = false;
        st.error_msg = None;
    }
    submit
}
