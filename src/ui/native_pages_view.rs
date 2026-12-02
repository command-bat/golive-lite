//! Interface nativa completa da modificacao "Telas Completas & Sem Links Externos" (`mod_telas_completas`).
//! Substitui links externos por visualização segura no app e entrega todas as telas do Go Live nativamente.

use std::sync::mpsc;

use egui::{vec2, RichText, Rounding, Stroke, Vec2};
use serde_json::{json, Value};

use crate::app::GoLiveLiteApp;
use crate::net::native_pages::*;
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, AMBER, BG_ELEVATED, BG_MAIN, BG_SURFACE, BG_TILE,
    BORDER_SUBTLE, EMERALD, EMERALD_BRIGHT, GOLD, INDIGO, RED, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};

pub enum RoutedAction {
    JoinRoom(String),
    OpenPro,
    OpenStore,
    OpenThemes,
    OpenPages(String),
    OpenProfile(String),
}

enum NpEv {
    StatusOk(String),
    StatusErr(String),
    Connections(Result<Value, String>),
    AuthApps(Result<Value, String>),
    Emojis(Result<Value, String>),
    NotifPrefs(Result<Value, String>),
    Subscription(Result<Value, String>),
    Badges(Result<Value, String>),
    DevBots(Result<Value, String>),
    BotCreated(Result<Value, String>),
    AdMetrics(Result<Value, String>),
    Events(Result<Value, String>),
    InviteResolved(Result<Value, String>),
    AdminStats(Result<Value, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccountSubTab {
    Email,
    Connections,
    Emojis,
    Notifications,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuideSubTab {
    Guide,
    DiscordBot,
    Terms,
}

pub struct NativePagesState {
    pub open: bool,
    pub screen: NativeScreen,
    pub busy: bool,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,

    // Forgot / Reset Password
    pub forgot_identifier: String,
    pub reset_token: String,
    pub reset_new_pw: String,

    // Account Hub (/me)
    account_tab: AccountSubTab,
    pub email_draft: String,
    pub connections_data: Option<Value>,
    pub auth_apps_data: Option<Value>,
    pub emojis_data: Option<Value>,
    pub new_emoji_name: String,
    pub new_emoji_data_url: String,
    pub notif_dm: bool,
    pub notif_mentions: bool,
    pub notif_friends: bool,
    pub notif_news: bool,
    pub delete_pw: String,

    // Pro Cancel
    pub sub_data: Option<Value>,
    pub cancel_reason: String,

    // Badges & Events
    pub badges_data: Option<Value>,
    pub events_data: Option<Value>,

    // Developers & Bots
    pub bots_data: Option<Value>,
    pub bot_name: String,
    pub bot_user: String,
    pub bot_desc: String,
    pub latest_bot_token: Option<String>,

    // Partner & Ad
    pub ad_token_input: String,
    pub ad_metrics_data: Option<Value>,

    // Guide / Terms / Bot
    guide_tab: GuideSubTab,

    // Invite & Theme Report
    pub invite_code_input: String,
    pub invite_data: Option<Value>,
    pub report_theme_id: String,
    pub report_reason: String,
    pub report_details: String,

    // Link Inspector
    pub inspected_url: String,
    pub recent_links: Vec<String>,

    // Admin
    pub admin_stats: Option<Value>,
    pub admin_ann_text: String,
    pub admin_ann_color: String,

    ev_tx: mpsc::Sender<NpEv>,
    ev_rx: mpsc::Receiver<NpEv>,
}

impl NativePagesState {
    pub fn new() -> Self {
        let (ev_tx, ev_rx) = mpsc::channel();
        Self {
            open: false,
            screen: NativeScreen::AccountHub,
            busy: false,
            status_msg: None,
            error_msg: None,
            forgot_identifier: String::new(),
            reset_token: String::new(),
            reset_new_pw: String::new(),
            account_tab: AccountSubTab::Email,
            email_draft: String::new(),
            connections_data: None,
            auth_apps_data: None,
            emojis_data: None,
            new_emoji_name: String::new(),
            new_emoji_data_url: String::new(),
            notif_dm: true,
            notif_mentions: true,
            notif_friends: true,
            notif_news: true,
            delete_pw: String::new(),
            sub_data: None,
            cancel_reason: String::new(),
            badges_data: None,
            events_data: None,
            bots_data: None,
            bot_name: String::new(),
            bot_user: String::new(),
            bot_desc: String::new(),
            latest_bot_token: None,
            ad_token_input: String::new(),
            ad_metrics_data: None,
            guide_tab: GuideSubTab::Guide,
            invite_code_input: String::new(),
            invite_data: None,
            report_theme_id: String::new(),
            report_reason: "Conteúdo impróprio".to_string(),
            report_details: String::new(),
            inspected_url: String::new(),
            recent_links: Vec::new(),
            admin_stats: None,
            admin_ann_text: String::new(),
            admin_ann_color: "green".to_string(),
            ev_tx,
            ev_rx,
        }
    }

    pub fn open_screen(&mut self, screen: NativeScreen, token: Option<&str>, ctx: &egui::Context) {
        self.open = true;
        self.screen = screen;
        self.error_msg = None;
        self.trigger_screen_fetch(screen, token, ctx);
    }

    pub fn handle_routed_url(
        &mut self,
        raw_url: &str,
        token: Option<&str>,
        ctx: &egui::Context,
    ) -> Option<RoutedAction> {
        match parse_route_target(raw_url) {
            RoutedTarget::JoinRoom(r) => Some(RoutedAction::JoinRoom(r)),
            RoutedTarget::OpenPro => Some(RoutedAction::OpenPro),
            RoutedTarget::OpenStore => Some(RoutedAction::OpenStore),
            RoutedTarget::OpenThemes => Some(RoutedAction::OpenThemes),
            RoutedTarget::OpenPages(p) => Some(RoutedAction::OpenPages(p)),
            RoutedTarget::OpenProfile(uid) => Some(RoutedAction::OpenProfile(uid)),
            RoutedTarget::OpenScreen {
                screen,
                sub_param,
                url,
            } => {
                self.open = true;
                self.screen = screen;
                self.error_msg = None;
                self.status_msg = None;
                match (screen, sub_param) {
                    (NativeScreen::ForgotPassword, Some(tok)) => self.reset_token = tok,
                    (NativeScreen::AccountHub, Some(sub)) => {
                        self.account_tab = match sub.as_str() {
                            "notifications" => AccountSubTab::Notifications,
                            "excluir" => AccountSubTab::Delete,
                            _ => AccountSubTab::Email,
                        };
                    }
                    (NativeScreen::Partner, Some(ad_tok)) => {
                        self.ad_token_input = ad_tok;
                    }
                    (NativeScreen::GuideTerms, Some(tab)) => {
                        self.guide_tab = match tab.as_str() {
                            "terms" | "privacy" => GuideSubTab::Terms,
                            "discord-bot" => GuideSubTab::DiscordBot,
                            _ => GuideSubTab::Guide,
                        };
                    }
                    (NativeScreen::InviteReport, Some(param)) => {
                        if let Some(code) = param.strip_prefix("invite:") {
                            self.invite_code_input = code.to_string();
                        } else if let Some(tid) = param.strip_prefix("theme:") {
                            self.report_theme_id = tid.to_string();
                        }
                    }
                    (NativeScreen::LinkInspector, _) => {
                        self.inspected_url = url.clone();
                        if !self.recent_links.iter().any(|u| u == &url) {
                            self.recent_links.insert(0, url);
                            if self.recent_links.len() > 15 {
                                self.recent_links.pop();
                            }
                        }
                    }
                    _ => {}
                }
                self.trigger_screen_fetch(screen, token, ctx);
                None
            }
        }
    }

    fn trigger_screen_fetch(
        &mut self,
        screen: NativeScreen,
        token: Option<&str>,
        ctx: &egui::Context,
    ) {
        let tok_opt = token.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let tx = self.ev_tx.clone();
        let ctx_s = ctx.clone();

        match screen {
            NativeScreen::AccountHub => {
                if let Some(tok) = tok_opt {
                    self.busy = true;
                    std::thread::spawn(move || {
                        let _ = tx.send(NpEv::Connections(fetch_account_connections(&tok)));
                        let _ = tx.send(NpEv::AuthApps(fetch_authorized_apps(&tok)));
                        let _ = tx.send(NpEv::Emojis(fetch_personal_emojis(&tok)));
                        let _ = tx.send(NpEv::NotifPrefs(fetch_notification_prefs(&tok)));
                        ctx_s.request_repaint();
                    });
                }
            }
            NativeScreen::ProManage => {
                if let Some(tok) = tok_opt {
                    self.busy = true;
                    std::thread::spawn(move || {
                        let _ = tx.send(NpEv::Subscription(fetch_subscription_status(&tok)));
                        ctx_s.request_repaint();
                    });
                }
            }
            NativeScreen::Badges => {
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(NpEv::Badges(fetch_badges_catalog(tok_opt.as_deref())));
                    ctx_s.request_repaint();
                });
            }
            NativeScreen::Developers => {
                if let Some(tok) = tok_opt {
                    self.busy = true;
                    std::thread::spawn(move || {
                        let _ = tx.send(NpEv::DevBots(fetch_dev_bots(&tok)));
                        ctx_s.request_repaint();
                    });
                }
            }
            NativeScreen::Events => {
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(NpEv::Events(fetch_events_feed()));
                    ctx_s.request_repaint();
                });
            }
            NativeScreen::Partner if !self.ad_token_input.trim().is_empty() => {
                let ad = self.ad_token_input.trim().to_string();
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(NpEv::AdMetrics(fetch_ad_metrics(&ad)));
                    ctx_s.request_repaint();
                });
            }
            NativeScreen::InviteReport if !self.invite_code_input.trim().is_empty() => {
                let code = self.invite_code_input.trim().to_string();
                self.busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(NpEv::InviteResolved(resolve_invite_code(tok_opt.as_deref(), &code)));
                    ctx_s.request_repaint();
                });
            }
            NativeScreen::Admin => {
                if let Some(tok) = tok_opt {
                    self.busy = true;
                    std::thread::spawn(move || {
                        let _ = tx.send(NpEv::AdminStats(fetch_admin_overview(&tok)));
                        ctx_s.request_repaint();
                    });
                }
            }
            _ => {}
        }
    }

    fn spawn_action<F>(&mut self, ctx: &egui::Context, f: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        self.busy = true;
        self.error_msg = None;
        let tx = self.ev_tx.clone();
        let ctx_s = ctx.clone();
        std::thread::spawn(move || {
            let ev = match f() {
                Ok(m) => NpEv::StatusOk(m),
                Err(e) => NpEv::StatusErr(e),
            };
            let _ = tx.send(ev);
            ctx_s.request_repaint();
        });
    }

    fn poll_events(&mut self) {
        while let Ok(ev) = self.ev_rx.try_recv() {
            self.busy = false;
            match ev {
                NpEv::StatusOk(m) => {
                    self.status_msg = Some(m);
                    self.error_msg = None;
                }
                NpEv::StatusErr(e) => {
                    self.error_msg = Some(e);
                }
                NpEv::Connections(res) => {
                    if let Ok(v) = res {
                        self.connections_data = Some(v);
                    }
                }
                NpEv::AuthApps(res) => {
                    if let Ok(v) = res {
                        self.auth_apps_data = Some(v);
                    }
                }
                NpEv::Emojis(res) => {
                    if let Ok(v) = res {
                        self.emojis_data = Some(v);
                    }
                }
                NpEv::NotifPrefs(res) => {
                    if let Ok(v) = res {
                        self.notif_dm = v.get("dm").and_then(Value::as_bool).unwrap_or(true);
                        self.notif_mentions = v.get("mentions").and_then(Value::as_bool).unwrap_or(true);
                        self.notif_friends = v.get("friends").and_then(Value::as_bool).unwrap_or(true);
                        self.notif_news = v.get("news").and_then(Value::as_bool).unwrap_or(true);
                    }
                }
                NpEv::Subscription(res) => match res {
                    Ok(v) => self.sub_data = Some(v),
                    Err(e) => self.error_msg = Some(e),
                },
                NpEv::Badges(res) => {
                    if let Ok(v) = res {
                        self.badges_data = Some(v);
                    }
                }
                NpEv::DevBots(res) => match res {
                    Ok(v) => self.bots_data = Some(v),
                    Err(e) => self.error_msg = Some(e),
                },
                NpEv::BotCreated(res) => match res {
                    Ok(v) => {
                        self.latest_bot_token = v.get("token").and_then(Value::as_str).map(str::to_string);
                        self.status_msg = Some("Bot criado/atualizado!".to_string());
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                NpEv::AdMetrics(res) => match res {
                    Ok(v) => self.ad_metrics_data = Some(v),
                    Err(e) => self.error_msg = Some(e),
                },
                NpEv::Events(res) => {
                    if let Ok(v) = res {
                        self.events_data = Some(v);
                    }
                }
                NpEv::InviteResolved(res) => match res {
                    Ok(v) => self.invite_data = Some(v),
                    Err(e) => self.error_msg = Some(e),
                },
                NpEv::AdminStats(res) => match res {
                    Ok(v) => self.admin_stats = Some(v),
                    Err(e) => self.error_msg = Some(e),
                },
            }
        }
    }
}

pub fn render_native_pages_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_TELAS_COMPLETAS) {
        return;
    }
    let is_open = app.native_pages_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let tok = app.config.account_token.clone();
    let flags = app.effective_self_flags().to_vec();
    let is_admin = flags.iter().any(|f| f == "ADMIN" || f == "STAFF");
    let username = app.logged_account.as_ref().map(|a| a.username.clone());
    let in_room = app.current_room.is_some();
    let sig_tx = app.sig_sender();

    let preview_url = app.native_pages_mod.as_ref().and_then(|s| {
        let u = s.inspected_url.trim();
        let low = u.to_ascii_lowercase();
        if s.screen == NativeScreen::LinkInspector
            && (low.ends_with(".png")
                || low.ends_with(".jpg")
                || low.ends_with(".jpeg")
                || low.ends_with(".webp")
                || low.ends_with(".gif"))
        {
            Some(u.to_string())
        } else {
            None
        }
    });
    let inspected_preview = preview_url
        .as_deref()
        .and_then(|u| app.resolve_image_sized(u, 360));

    let mut open = true;
    let mut open_pro_modal = false;
    let mut open_store_modal = false;
    let mut open_themes_modal = false;
    let mut open_friends_modal = false;
    let mut open_groups_modal = false;
    let mut open_dm_modal = false;
    let mut join_room_after: Option<String> = None;

    #[cfg(feature = "mod_amigos")]
    let has_friends = app.has_modification(crate::config::MOD_AMIGOS);
    #[cfg(not(feature = "mod_amigos"))]
    let has_friends = false;
    #[cfg(feature = "mod_grupos")]
    let has_groups = app.has_modification(crate::config::MOD_GRUPOS);
    #[cfg(not(feature = "mod_grupos"))]
    let has_groups = false;
    #[cfg(feature = "mod_mensagens")]
    let has_dm = app.has_modification(crate::config::MOD_MENSAGENS);
    #[cfg(not(feature = "mod_mensagens"))]
    let has_dm = false;

    centered_movable_window(
        "Central Go Live — Todas as Telas",
        "golive_native_pages_modal",
        ctx,
        Vec2::new(840.0, 590.0),
    )
    .open(&mut open)
    .resizable(true)
    .default_size(Vec2::new(840.0, 590.0))
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(14.0)),
    )
    .show(ctx, |ui| {
        let Some(ref mut st) = app.native_pages_mod else {
            return;
        };
        st.poll_events();
        let avail = ui.available_size();
        let total_w = avail.x.max(720.0);
        let total_h = avail.y.max(490.0);
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), egui::Sense::hover());

        let left_w = 216.0;
        let gap = 12.0;
        let left_rect = egui::Rect::from_min_size(body_rect.min, Vec2::new(left_w, body_rect.height()));
        let right_rect = egui::Rect::from_min_max(
            egui::pos2(left_rect.right() + gap, body_rect.top()),
            body_rect.max,
        );

        ui.painter().rect(
            left_rect,
            Rounding::same(10.0),
            BG_MAIN,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        ui.painter().rect(
            right_rect,
            Rounding::same(10.0),
            BG_ELEVATED,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        // --- Coluna esquerda: navegacao agrupada alinhada ao shell do Go Live ---
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect.shrink(10.0))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        left_ui.set_clip_rect(left_rect.shrink(4.0));
        egui::ScrollArea::vertical()
            .id_salt("native_pages_nav_scroll")
            .auto_shrink([false, false])
            .show(&mut left_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.5;
                for grp in ["CONTA", "COMUNIDADE", "SISTEMA"] {
                    let has_visible = NativeScreen::ALL.iter().any(|&(scr, _)| {
                        scr.group() == grp && (scr != NativeScreen::Admin || is_admin)
                    });
                    if !has_visible {
                        continue;
                    }
                    ui.label(
                        RichText::new(grp)
                            .size(10.0)
                            .semibold()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(2.0);
                    for &(scr, lbl) in NativeScreen::ALL {
                        if scr.group() != grp || (scr == NativeScreen::Admin && !is_admin) {
                            continue;
                        }
                        let sel = st.screen == scr;
                        let fill = if sel {
                            egui::Color32::from_rgba_unmultiplied(16, 185, 129, 34)
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let stroke = if sel {
                            Stroke::new(1.0_f32, EMERALD)
                        } else {
                            Stroke::NONE
                        };
                        let txt_col = if sel { EMERALD_BRIGHT } else { TEXT_PRIMARY };
                        let resp = ui.add(
                            egui::Button::new(RichText::new(lbl).size(12.0).color(txt_col))
                                .fill(fill)
                                .stroke(stroke)
                                .rounding(Rounding::same(7.0))
                                .min_size(vec2(ui.available_width(), 28.0)),
                        );
                        if sel {
                            let bar = egui::Rect::from_min_size(
                                egui::pos2(resp.rect.left() + 2.0, resp.rect.top() + 5.0),
                                vec2(3.0, resp.rect.height() - 10.0),
                            );
                            ui.painter().rect_filled(bar, Rounding::same(2.0), EMERALD_BRIGHT);
                        }
                        if resp.clicked() {
                            st.open_screen(scr, tok.as_deref(), ctx);
                        }
                    }
                    ui.add_space(6.0);
                }

                ui.separator();
                ui.add_space(2.0);
                ui.label(RichText::new("ATALHOS DO SITE").size(10.0).semibold().color(TEXT_MUTED));
                ui.add_space(2.0);
                for (lbl, which, visible) in [
                    ("Planos Pro / PIX", 0u8, true),
                    ("Loja de Pontos", 1u8, true),
                    ("Temas de Sala", 2u8, true),
                    ("Amigos", 3u8, has_friends),
                    ("Grupos", 4u8, has_groups),
                    ("Mensagens (DM)", 5u8, has_dm),
                ] {
                    if !visible {
                        continue;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new(lbl).size(11.5).color(TEXT_SECONDARY))
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .rounding(Rounding::same(6.0))
                                .min_size(vec2(ui.available_width(), 26.0)),
                        )
                        .clicked()
                    {
                        match which {
                            0 => open_pro_modal = true,
                            1 => open_store_modal = true,
                            2 => open_themes_modal = true,
                            3 => open_friends_modal = true,
                            4 => open_groups_modal = true,
                            _ => open_dm_modal = true,
                        }
                    }
                }
            });

        // --- Coluna direita: cabecalho fixo + conteudo principal com rolagem ---
        let r_hdr = egui::Rect::from_min_size(
            right_rect.min,
            vec2(right_rect.width(), 58.0),
        );
        ui.painter().hline(
            r_hdr.x_range(),
            r_hdr.bottom() - 0.5,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        {
            let mut hdr_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(r_hdr.shrink2(vec2(14.0, 8.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            hdr_ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(st.screen.label())
                        .size(15.5)
                        .semibold()
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(st.screen.subtitle())
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
            });
            hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (pill_txt, pill_col) = if st.busy {
                    ("Sincronizando...", GOLD)
                } else {
                    ("Nativo no app", EMERALD_BRIGHT)
                };
                egui::Frame::none()
                    .fill(BG_MAIN)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(pill_txt).size(10.5).semibold().color(pill_col));
                    });
            });
        }

        let r_body = egui::Rect::from_min_max(
            egui::pos2(right_rect.left(), r_hdr.bottom()),
            right_rect.max,
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r_body.shrink(14.0))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        right_ui.set_clip_rect(r_body.shrink(6.0));
        egui::ScrollArea::vertical()
            .id_salt("native_pages_content_scroll")
            .auto_shrink([false, false])
            .show(&mut right_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.set_min_width(ui.available_width());
                if let Some(ref ok) = st.status_msg {
                    ui.label(RichText::new(ok).size(12.0).color(EMERALD_BRIGHT));
                }
                if let Some(ref err) = st.error_msg {
                    ui.label(RichText::new(err).size(12.0).color(RED));
                }

                match st.screen {
                        NativeScreen::ForgotPassword => {
                            section_title(ui, "Recuperar / Redefinir Senha");
                            ui.label(
                                RichText::new("Digite seu e-mail ou @usuário cadastrado para receber as instruções sem sair do aplicativo.")
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            );
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.forgot_identifier)
                                        .desired_width(280.0)
                                        .hint_text("E-mail ou usuário"),
                                );
                                if ui.add(egui::Button::new("Enviar recuperação").fill(INDIGO)).clicked()
                                    && !st.forgot_identifier.trim().is_empty()
                                {
                                    let id = st.forgot_identifier.clone();
                                    st.spawn_action(ctx, move || post_password_forgot(&id));
                                }
                            });
                            ui.separator();
                            ui.label(RichText::new("Já recebeu o código/token?").size(12.5).semibold().color(TEXT_PRIMARY));
                            ui.add(
                                egui::TextEdit::singleline(&mut st.reset_token)
                                    .desired_width(320.0)
                                    .hint_text("Token de redefinição"),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut st.reset_new_pw)
                                    .password(true)
                                    .desired_width(240.0)
                                    .hint_text("Nova senha"),
                            );
                            if ui.add(egui::Button::new("Confirmar nova senha").fill(EMERALD)).clicked()
                                && !st.reset_token.trim().is_empty()
                                && st.reset_new_pw.len() >= 6
                            {
                                let rtok = st.reset_token.clone();
                                let pw = st.reset_new_pw.clone();
                                st.spawn_action(ctx, move || post_password_reset(&rtok, &pw));
                            }
                        }
                        NativeScreen::AccountHub => {
                            section_title(ui, "Central da Conta (/me)");
                            let Some(t) = tok.clone() else {
                                ui.label(RichText::new("Entre com sua conta para gerenciar e-mail, conexões OAuth, emojis, notificações e privacidade.").size(12.0).color(GOLD));
                                return;
                            };
                            ui.horizontal_wrapped(|ui| {
                                for (tab, lbl) in [
                                    (AccountSubTab::Email, "E-mail"),
                                    (AccountSubTab::Connections, "Conexões & Apps"),
                                    (AccountSubTab::Emojis, "Emojis Pessoais"),
                                    (AccountSubTab::Notifications, "Notificações"),
                                    (AccountSubTab::Delete, "Excluir Conta"),
                                ] {
                                    ui.selectable_value(&mut st.account_tab, tab, lbl);
                                }
                            });
                            ui.separator();
                            match st.account_tab {
                                AccountSubTab::Email => {
                                    if let Some(ref u) = username {
                                        ui.label(RichText::new(format!("Conectado como @{u}")).size(12.0).color(EMERALD_BRIGHT));
                                    }
                                    ui.horizontal(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut st.email_draft).desired_width(260.0).hint_text("Novo e-mail"));
                                        if ui.button("Salvar e-mail").clicked() && !st.email_draft.trim().is_empty() {
                                            let em = st.email_draft.clone();
                                            let tc = t.clone();
                                            st.spawn_action(ctx, move || post_update_email(&tc, &em));
                                        }
                                        if ui.button("Reenviar verificação").clicked() {
                                            let tc = t.clone();
                                            st.spawn_action(ctx, move || post_resend_verify_email(&tc));
                                        }
                                    });
                                }
                                AccountSubTab::Connections => {
                                    ui.label(RichText::new("Contas OAuth conectadas").size(12.5).semibold().color(TEXT_PRIMARY));
                                    let providers: Vec<String> = st
                                        .connections_data
                                        .as_ref()
                                        .and_then(|v| v.get("connections").or(Some(v)))
                                        .and_then(Value::as_array)
                                        .map(|arr| {
                                            arr.iter()
                                                .filter_map(|c| c.get("provider").and_then(Value::as_str).map(str::to_string))
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if providers.is_empty() {
                                        ui.label(RichText::new("Nenhuma conexão OAuth vinculada.").size(11.5).color(TEXT_MUTED));
                                    } else {
                                        for p in providers {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(&p).size(12.0).color(TEXT_PRIMARY));
                                                if ui.small_button("Desvincular").clicked() {
                                                    let tc = t.clone();
                                                    st.spawn_action(ctx, move || unlink_connection(&tc, &p));
                                                }
                                            });
                                        }
                                    }
                                    ui.separator();
                                    ui.label(RichText::new("Apps OAuth autorizados").size(12.5).semibold().color(TEXT_PRIMARY));
                                    let apps: Vec<(String, String)> = st
                                        .auth_apps_data
                                        .as_ref()
                                        .and_then(|v| v.get("apps").or(Some(v)))
                                        .and_then(Value::as_array)
                                        .map(|arr| {
                                            arr.iter()
                                                .filter_map(|a| {
                                                    let cid = a.get("clientId").or_else(|| a.get("id")).and_then(Value::as_str)?.to_string();
                                                    let nm = a.get("name").and_then(Value::as_str).unwrap_or("App").to_string();
                                                    Some((cid, nm))
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if apps.is_empty() {
                                        ui.label(RichText::new("Nenhum aplicativo de terceiros autorizado.").size(11.5).color(TEXT_MUTED));
                                    } else {
                                        for (cid, nm) in apps {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(nm).size(12.0).color(TEXT_PRIMARY));
                                                if ui.small_button("Revogar").clicked() {
                                                    let tc = t.clone();
                                                    st.spawn_action(ctx, move || revoke_authorized_app(&tc, &cid));
                                                }
                                            });
                                        }
                                    }
                                }
                                AccountSubTab::Emojis => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut st.new_emoji_name).desired_width(140.0).hint_text("nome_emoji"));
                                        ui.add(egui::TextEdit::singleline(&mut st.new_emoji_data_url).desired_width(220.0).hint_text("URL da imagem ou data:image/..."));
                                        if ui.add(egui::Button::new("Adicionar").fill(EMERALD)).clicked()
                                            && !st.new_emoji_name.trim().is_empty()
                                            && !st.new_emoji_data_url.trim().is_empty()
                                        {
                                            let nm = st.new_emoji_name.clone();
                                            let du = st.new_emoji_data_url.clone();
                                            let tc = t.clone();
                                            st.spawn_action(ctx, move || create_personal_emoji(&tc, &nm, &du));
                                        }
                                    });
                                    let em_list: Vec<(String, String)> = st
                                        .emojis_data
                                        .as_ref()
                                        .and_then(|v| v.get("emojis").or(Some(v)))
                                        .and_then(Value::as_array)
                                        .map(|arr| {
                                            arr.iter()
                                                .filter_map(|e| {
                                                    let id = e.get("id").and_then(Value::as_str)?.to_string();
                                                    let nm = e.get("name").and_then(Value::as_str).unwrap_or("emoji").to_string();
                                                    Some((id, nm))
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    for (id, nm) in em_list {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(format!(":{nm}:")).size(12.0).color(TEXT_PRIMARY));
                                            if ui.small_button("Remover").clicked() {
                                                let tc = t.clone();
                                                st.spawn_action(ctx, move || delete_personal_emoji(&tc, &id));
                                            }
                                        });
                                    }
                                }
                                AccountSubTab::Notifications => {
                                    ui.checkbox(&mut st.notif_dm, "Mensagens diretas (DM)");
                                    ui.checkbox(&mut st.notif_mentions, "Menções em salas e grupos");
                                    ui.checkbox(&mut st.notif_friends, "Solicitações e atividade de amigos");
                                    ui.checkbox(&mut st.notif_news, "Novidades e eventos do Go Live");
                                    if ui.add(egui::Button::new("Salvar preferências").fill(EMERALD)).clicked() {
                                        let tc = t.clone();
                                        let prefs = json!({
                                            "dm": st.notif_dm,
                                            "mentions": st.notif_mentions,
                                            "friends": st.notif_friends,
                                            "news": st.notif_news,
                                        });
                                        st.spawn_action(ctx, move || patch_notification_prefs(&tc, prefs));
                                    }
                                }
                                AccountSubTab::Delete => {
                                    ui.label(
                                        RichText::new("Atenção: excluir sua conta remove permanentemente seu perfil, histórico e assinatura.")
                                            .size(12.0)
                                            .color(RED),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut st.delete_pw)
                                            .password(true)
                                            .desired_width(240.0)
                                            .hint_text("Confirme sua senha atual"),
                                    );
                                    if ui.add(egui::Button::new("Excluir minha conta definitivamente").fill(RED)).clicked()
                                        && !st.delete_pw.is_empty()
                                    {
                                        let tc = t.clone();
                                        let pw = st.delete_pw.clone();
                                        st.spawn_action(ctx, move || post_delete_account(&tc, &pw));
                                    }
                                }
                            }
                        }
                        NativeScreen::ProManage => {
                            section_title(ui, "Assinatura Pro & Cancelamento (/pro/cancelar)");
                            if let Some(ref sub) = st.sub_data {
                                let status = sub.get("status").and_then(Value::as_str).unwrap_or("ativa");
                                let plan = sub.get("plan").and_then(Value::as_str).unwrap_or("Pro");
                                ui.label(RichText::new(format!("Plano: {plan} • Status: {status}")).size(12.5).color(EMERALD_BRIGHT));
                            }
                            if let Some(t) = tok.clone() {
                                ui.horizontal(|ui| {
                                    if ui.add(egui::Button::new("Ver oferta de retenção").fill(INDIGO)).clicked() {
                                        let tc = t.clone();
                                        st.spawn_action(ctx, move || post_accept_retention(&tc));
                                    }
                                    if ui.button("Assinar / Fazer upgrade via PIX").clicked() {
                                        open_pro_modal = true;
                                    }
                                });
                                ui.separator();
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.cancel_reason)
                                        .desired_width(340.0)
                                        .hint_text("Motivo do cancelamento (opcional)"),
                                );
                                if ui.add(egui::Button::new("Cancelar assinatura Pro").fill(RED)).clicked() {
                                    let tc = t.clone();
                                    let r = st.cancel_reason.clone();
                                    st.spawn_action(ctx, move || post_cancel_subscription(&tc, &r));
                                }
                            } else {
                                ui.label(RichText::new("Entre em sua conta para gerenciar ou cancelar uma assinatura Pro.").size(12.0).color(GOLD));
                            }
                        }
                        NativeScreen::Badges => {
                            section_title(ui, "Vitrine de Insígnias (/badges)");
                            for (code, title, desc) in [
                                ("PRO_ULTRA", "Go Live Pro Ultra (Rubi)", "Plano máximo: até 10 telas 4K 240fps, selo Rubi e ferramentas avançadas."),
                                ("PRO_MAX", "Go Live Pro Max (Dourado)", "Até 5 telas simultâneas, transcrição Whisper e selo Dourado."),
                                ("PRO", "Go Live Pro (Azul)", "Resolução até 4K 240fps, GIFs HD, envio de anexos e selo Azul."),
                                ("VERIFIED", "Verificado", "Identidade oficial verificada na plataforma Go Live."),
                                ("FOUNDER", "Fundador", "Apoiador desde os primeiros meses do Go Live."),
                                ("PARTNER", "Parceiro Oficial", "Criador ou comunidade parceira do Go Live."),
                                ("BOT_DEV", "Desenvolvedor de Bots", "Criador de bots e integrações no Portal de Devs."),
                                ("BUG_HUNTER", "Caçador de Bugs", "Contribuiu com relatórios de segurança ou estabilidade."),
                            ] {
                                let owned = flags.iter().any(|f| f == code);
                                info_card(
                                    ui,
                                    title,
                                    desc,
                                    if owned { Some("Você possui") } else { None },
                                );
                            }
                        }
                        NativeScreen::Developers => {
                            section_title(ui, "Portal de Desenvolvedores & Bots (/developers)");
                            if let Some(t) = tok.clone() {
                                if let Some(ref btok) = st.latest_bot_token {
                                    egui::Frame::none()
                                        .fill(BG_ELEVATED)
                                        .stroke(Stroke::new(1.0_f32, GOLD))
                                        .rounding(Rounding::same(8.0))
                                        .inner_margin(egui::Margin::same(8.0))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(format!("Token gerado: {btok}")).size(11.5).color(GOLD));
                                            if ui.small_button("Copiar token").clicked() {
                                                ctx.copy_text(btok.clone());
                                            }
                                        });
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut st.bot_name).desired_width(140.0).hint_text("Nome do Bot"));
                                    ui.add(egui::TextEdit::singleline(&mut st.bot_user).desired_width(140.0).hint_text("username_bot"));
                                    ui.add(egui::TextEdit::singleline(&mut st.bot_desc).desired_width(190.0).hint_text("Descrição"));
                                    if ui.add(egui::Button::new("Criar Bot").fill(EMERALD)).clicked()
                                        && !st.bot_name.trim().is_empty()
                                        && !st.bot_user.trim().is_empty()
                                    {
                                        let tc = t.clone();
                                        let nm = st.bot_name.clone();
                                        let us = st.bot_user.clone();
                                        let ds = st.bot_desc.clone();
                                        let ev_tx = st.ev_tx.clone();
                                        let ctx_s = ctx.clone();
                                        st.busy = true;
                                        std::thread::spawn(move || {
                                            let res = create_dev_bot(&tc, &nm, &us, &ds);
                                            let _ = ev_tx.send(NpEv::BotCreated(res));
                                            let _ = ev_tx.send(NpEv::DevBots(fetch_dev_bots(&tc)));
                                            ctx_s.request_repaint();
                                        });
                                    }
                                });
                                let bots: Vec<(String, String)> = st
                                    .bots_data
                                    .as_ref()
                                    .and_then(|v| v.get("bots").or_else(|| v.get("apps")).or(Some(v)))
                                    .and_then(Value::as_array)
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|b| {
                                                let id = b.get("id").and_then(Value::as_str)?.to_string();
                                                let nm = b.get("name").and_then(Value::as_str).unwrap_or("Bot").to_string();
                                                Some((id, nm))
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                for (id, nm) in bots {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(nm).size(12.0).color(TEXT_PRIMARY));
                                        if ui.small_button("Resetar token").clicked() {
                                            let tc = t.clone();
                                            let bid = id.clone();
                                            let ev_tx = st.ev_tx.clone();
                                            let ctx_s = ctx.clone();
                                            st.busy = true;
                                            std::thread::spawn(move || {
                                                let res = reset_bot_token(&tc, &bid);
                                                let _ = ev_tx.send(NpEv::BotCreated(res));
                                                ctx_s.request_repaint();
                                            });
                                        }
                                        if ui.small_button("Excluir").clicked() {
                                            let tc = t.clone();
                                            st.spawn_action(ctx, move || delete_dev_bot(&tc, &id));
                                        }
                                    });
                                }
                            } else {
                                ui.label(RichText::new("Entre em sua conta para criar bots e gerenciar webhooks de grupos.").size(12.0).color(GOLD));
                            }
                        }
                        NativeScreen::Events => {
                            section_title(ui, "Eventos & Comemorações (/events • /3-meses)");
                            info_card(
                                ui,
                                "Especial 3 Meses do Go Live",
                                "Celebrando transmissão em 4K 240fps, arquitetura modular no Go Live - Lite, grupos com canais de voz e suporte nativo multi-tela!",
                                Some("Ativo"),
                            );
                            if let Some(ref evs) = st.events_data {
                                if let Some(arr) = evs.get("events").or(Some(evs)).and_then(Value::as_array) {
                                    for ev in arr {
                                        let title = ev.get("title").and_then(Value::as_str).unwrap_or("Evento");
                                        let desc = ev.get("description").and_then(Value::as_str).unwrap_or("");
                                        info_card(ui, title, desc, None);
                                    }
                                }
                            }
                        }
                        NativeScreen::Partner => {
                            section_title(ui, "Portal de Parceiros & Anúncios (/partner • /ad/:token)");
                            info_card(
                                ui,
                                "Anuncie ou seja Parceiro Go Live",
                                "Divulgue seu projeto ou comunidade no painel lateral das salas com acompanhamento de visualizações e cliques em tempo real.",
                                None,
                            );
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.ad_token_input).desired_width(240.0).hint_text("Token do anúncio (/ad/...)"));
                                if ui.add(egui::Button::new("Consultar métricas").fill(INDIGO)).clicked() && !st.ad_token_input.trim().is_empty() {
                                    st.trigger_screen_fetch(NativeScreen::Partner, tok.as_deref(), ctx);
                                }
                            });
                            if let Some(ref m) = st.ad_metrics_data {
                                ui.label(RichText::new(format!("Métricas: {}", m)).size(11.5).color(EMERALD_BRIGHT));
                            }
                        }
                        NativeScreen::InviteReport => {
                            section_title(ui, "Resolvedor de Convites & Denúncia de Tema");
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.invite_code_input).desired_width(200.0).hint_text("Código de convite"));
                                if ui.button("Consultar convite").clicked() && !st.invite_code_input.trim().is_empty() {
                                    st.trigger_screen_fetch(NativeScreen::InviteReport, tok.as_deref(), ctx);
                                }
                            });
                            if let Some(ref inv) = st.invite_data {
                                if let Some(room) = inv.get("room").or_else(|| inv.get("handle")).and_then(Value::as_str) {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("Sala/Grupo encontrado: {room}")).size(12.0).color(EMERALD_BRIGHT));
                                        if ui.add(egui::Button::new("Entrar agora").fill(EMERALD)).clicked() {
                                            join_room_after = Some(room.to_string());
                                        }
                                    });
                                } else {
                                    ui.label(RichText::new(format!("Convite: {inv}")).size(11.5).color(TEXT_SECONDARY));
                                }
                            }
                            ui.separator();
                            ui.label(RichText::new("Denunciar Tema da Comunidade").size(12.5).semibold().color(TEXT_PRIMARY));
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.report_theme_id).desired_width(160.0).hint_text("ID do tema"));
                                ui.add(egui::TextEdit::singleline(&mut st.report_reason).desired_width(180.0).hint_text("Motivo"));
                            });
                            ui.add(egui::TextEdit::multiline(&mut st.report_details).desired_rows(2).desired_width(420.0).hint_text("Detalhes adicionais..."));
                            if ui.add(egui::Button::new("Enviar denúncia").fill(AMBER)).clicked() && !st.report_theme_id.trim().is_empty() {
                                let tid = st.report_theme_id.clone();
                                let rsn = st.report_reason.clone();
                                let det = st.report_details.clone();
                                let t_opt = tok.clone();
                                st.spawn_action(ctx, move || post_theme_report(t_opt.as_deref(), &tid, &rsn, &det));
                            }
                        }
                        NativeScreen::GuideTerms => {
                            section_title(ui, "Guia, Bot do Discord e Termos");
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut st.guide_tab, GuideSubTab::Guide, "Como Transmitir");
                                ui.selectable_value(&mut st.guide_tab, GuideSubTab::DiscordBot, "Bot do Discord");
                                ui.selectable_value(&mut st.guide_tab, GuideSubTab::Terms, "Termos de Uso");
                            });
                            ui.separator();
                            match st.guide_tab {
                                GuideSubTab::Guide => {
                                    info_card(ui, "1. Entre em qualquer sala", "Crie ou entre em uma sala pública ou privada sem precisar baixar navegador extra.", None);
                                    info_card(ui, "2. Compartilhe tela ou janela com áudio", "Escolha o monitor ou janela específica, defina FPS/resolução (até 4K 240fps no Pro) e transmita em P2P WebRTC.", None);
                                    info_card(ui, "3. Sala Protegida & Modo Eco", "Salas protegidas bloqueiam captura por terceiros automaticamente (WDA_EXCLUDEFROMCAPTURE) mantendo a qualidade nativa.", None);
                                }
                                GuideSubTab::DiscordBot => {
                                    info_card(ui, "Go Live Bot para Discord", "Crie salas temporárias com um comando (/golive), veja quem está transmitindo na chamada e gere links curtos direto no seu servidor.", None);
                                }
                                GuideSubTab::Terms => {
                                    info_card(ui, "Termos de Uso & Privacidade Go Live", "Conteúdos ilegais, assédio ou compartilhamento sem consentimento são proibidos. Streams WebRTC trafegam diretamente entre participantes ou via TURN oficial sem armazenamento permanente em servidor.", None);
                                }
                            }
                        }
                        NativeScreen::LinkInspector => {
                            section_title(ui, "Inspetor Nativo de Links");
                            ui.label(
                                RichText::new("O modo 'Telas Completas' intercepta links externos para manter você no aplicativo.")
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            );
                            let host = crate::ui::external_link::host_of(&st.inspected_url);
                            egui::Frame::none()
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(egui::Margin::same(12.0))
                                .show(ui, |ui| {
                                    if !host.is_empty() {
                                        egui::Frame::none()
                                            .fill(egui::Color32::from_rgba_unmultiplied(16, 185, 129, 28))
                                            .rounding(Rounding::same(6.0))
                                            .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(format!("Domínio: {host}")).size(11.0).semibold().color(EMERALD_BRIGHT));
                                            });
                                        ui.add_space(4.0);
                                    }
                                    ui.add(egui::Label::new(RichText::new(&st.inspected_url).size(12.5).color(TEXT_PRIMARY)).wrap());
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.add(egui::Button::new("Copiar link").fill(EMERALD)).clicked() {
                                            ctx.copy_text(st.inspected_url.clone());
                                            st.status_msg = Some("Link copiado!".into());
                                        }
                                        if crate::net::protocol::is_safe_http_url(&st.inspected_url)
                                            && ui.button("Abrir no navegador").clicked()
                                        {
                                            crate::ui::external_link::open_in_browser_direct(&st.inspected_url);
                                        }
                                        if in_room && crate::net::protocol::is_safe_http_url(&st.inspected_url) {
                                            #[cfg(feature = "mod_midia_sala")]
                                            if let Some(parsed) = crate::net::room_media::parse_video_source_url(&st.inspected_url) {
                                                if ui.button("Adicionar como Fonte da Sala").clicked() {
                                                    let v = crate::net::room_media::ws_video_source_add(&parsed, "anyone");
                                                    let _ = sig_tx.send(crate::net::signaling::SignalingCommand::SendRawJson(v));
                                                    st.status_msg = Some("Link enviado como fonte de vídeo na sala!".into());
                                                }
                                            }
                                        }
                                    });
                                });
                            if let Some((tid, sz)) = inspected_preview {
                                let scale = (360.0 / sz.x.max(1.0)).min(220.0 / sz.y.max(1.0)).min(1.0);
                                ui.image((tid, Vec2::new(sz.x * scale, sz.y * scale)));
                            }
                            if !st.recent_links.is_empty() {
                                ui.separator();
                                ui.label(RichText::new("Links recentes inspecionados").size(11.5).color(TEXT_MUTED));
                                for u in st.recent_links.clone() {
                                    if ui.small_button(&u).clicked() {
                                        st.inspected_url = u;
                                    }
                                }
                            }
                        }
                        NativeScreen::Admin => {
                            section_title(ui, "Painel Administrativo (/admin)");
                            if let Some(ref stats) = st.admin_stats {
                                ui.label(RichText::new(format!("Visão geral: {stats}")).size(11.5).color(EMERALD_BRIGHT));
                            }
                            if let Some(t) = tok.clone() {
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut st.admin_ann_text).desired_width(280.0).hint_text("Texto do aviso global"));
                                    if ui.add(egui::Button::new("Publicar aviso").fill(EMERALD)).clicked() && !st.admin_ann_text.trim().is_empty() {
                                        let tc = t.clone();
                                        let txt = st.admin_ann_text.clone();
                                        let col = st.admin_ann_color.clone();
                                        st.spawn_action(ctx, move || post_admin_announcement(&tc, &txt, &col));
                                    }
                                });
                            }
                        }
                    }
                });
    });

    if let Some(ref mut st) = app.native_pages_mod {
        if !open {
            st.open = false;
        }
    }
    if open_pro_modal {
        app.open_pro_page(ctx);
    }
    #[cfg(feature = "mod_loja")]
    if open_store_modal {
        let tok_c = app.config.account_token.clone();
        let st = app.store_mod.get_or_insert_with(|| Box::new(crate::ui::store_view::StoreState::new()));
        st.open_with_tab(crate::ui::store_view::StoreTab::NameColor, tok_c, ctx);
    }
    #[cfg(not(feature = "mod_loja"))]
    let _ = open_store_modal;
    #[cfg(feature = "mod_temas")]
    if open_themes_modal {
        let tok_c = app.config.account_token.clone();
        let th = app.themes_mod.get_or_insert_with(|| Box::new(crate::ui::themes_view::ThemesState::new()));
        th.open_hub(tok_c, ctx);
    }
    #[cfg(not(feature = "mod_temas"))]
    let _ = open_themes_modal;
    #[cfg(feature = "mod_amigos")]
    if open_friends_modal {
        if let Some(ref mut np) = app.native_pages_mod {
            np.open = false;
        }
        app.start_amigos();
        let am = app.amigos.get_or_insert_with(|| Box::new(crate::ui::friends_view::AmigosState::new()));
        am.page_open = true;
    }
    #[cfg(not(feature = "mod_amigos"))]
    let _ = open_friends_modal;
    #[cfg(feature = "mod_grupos")]
    if open_groups_modal {
        if let Some(ref mut np) = app.native_pages_mod {
            np.open = false;
        }
        let tok_c = app.config.account_token.clone();
        let gm = app.groups_mod.get_or_insert_with(|| Box::new(crate::ui::groups_view::GroupsModState::new()));
        gm.ensure_loaded(tok_c, ctx);
        gm.overlay_open = true;
        gm.show_dms = false;
    }
    #[cfg(not(feature = "mod_grupos"))]
    let _ = open_groups_modal;
    #[cfg(feature = "mod_mensagens")]
    if open_dm_modal {
        if let Some(ref mut np) = app.native_pages_mod {
            np.open = false;
        }
        let tok_c = app.config.account_token.clone();
        let dm = app.dm_mod.get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
        dm.open_inbox(tok_c, ctx);
    }
    #[cfg(not(feature = "mod_mensagens"))]
    let _ = open_dm_modal;
    if let Some(room) = join_room_after {
        app.join_room_handle(room);
    }
}

fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(15.0).semibold().color(TEXT_PRIMARY));
}

fn info_card(ui: &mut egui::Ui, title: &str, desc: &str, badge: Option<&str>) {
    egui::Frame::none()
        .fill(BG_TILE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(12.5).semibold().color(TEXT_PRIMARY));
                if let Some(b) = badge {
                    ui.label(RichText::new(format!("• {b}")).size(11.0).semibold().color(EMERALD_BRIGHT));
                }
            });
            if !desc.is_empty() {
                ui.add(egui::Label::new(RichText::new(desc).size(11.5).color(TEXT_SECONDARY)).wrap());
            }
        });
}
