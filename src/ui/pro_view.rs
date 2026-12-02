//! Pagina Core dos planos Go Live Pro (`ProCardsLayout` + `PlanComparison` + checkout Pix/Cartao).
//! Compilada sempre no Core (0 dependencias de modificacoes opcionais) e liberada da memoria ao fechar.

use egui::{
    pos2, vec2, Align, Color32, CursorIcon, Layout, Rect, RichText, Rounding, Sense, Stroke, Vec2,
};
use tokio::sync::mpsc;

use crate::app::GoLiveLiteApp;
use crate::media::image_decode::decode_image_to_rgba;
use crate::net::http_client::decode_base64;
use crate::net::pro::{
    feature_label_pt, format_upload_limit_mb, multi_screen_limit, plan_tier_of,
    spawn_card_checkout, spawn_check_pix, spawn_create_pix, spawn_load_plans, PixCharge,
    PremiumPlan, ProEvent,
};
use crate::net::protocol::{format_points_br, VerifiedTone};
use crate::ui::icons;
use crate::ui::theme::{
    SemiBoldExt, BG_ELEVATED, BORDER_SUBTLE, EMERALD, EMERALD_BRIGHT, RED, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};

const PAGE_BG: Color32 = Color32::from_rgb(13, 17, 23); // #0d1117
const CARD_BG: Color32 = Color32::from_rgb(22, 27, 34); // #161b22
const BLUE_ACCENT: Color32 = Color32::from_rgb(59, 130, 246); // #3b82f6
const AMBER_ACCENT: Color32 = Color32::from_rgb(245, 158, 11); // #f59e0b
const ROSE_ACCENT: Color32 = Color32::from_rgb(244, 63, 94); // #f43f5e
const RECOMMENDED_PLAN_ID: &str = "premium_max";

pub struct ProPageState {
    pub open: bool,
    pub plans: Vec<PremiumPlan>,
    pub yearly_billing: bool,
    pub selected_plan_id: Option<String>,
    pub pix_email: String,
    pub pix_tax_id: String,
    pub pix_charge: Option<PixCharge>,
    pub pix_qr_tex: Option<egui::TextureHandle>,
    pub loading: bool,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    pub needs_account_sync: bool,
    tx: mpsc::UnboundedSender<ProEvent>,
    rx: mpsc::UnboundedReceiver<ProEvent>,
}

impl ProPageState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            plans: Vec::new(),
            yearly_billing: true,
            selected_plan_id: None,
            pix_email: String::new(),
            pix_tax_id: String::new(),
            pix_charge: None,
            pix_qr_tex: None,
            loading: false,
            status_msg: None,
            error_msg: None,
            needs_account_sync: false,
            tx,
            rx,
        }
    }

    pub fn open(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.open = true;
        self.refresh(token, ctx);
    }

    pub fn refresh(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.loading = true;
        self.error_msg = None;
        spawn_load_plans(token, self.tx.clone(), ctx.clone());
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            self.loading = false;
            match ev {
                ProEvent::PlansLoaded(Ok(list)) => {
                    if self.selected_plan_id.is_none() {
                        self.selected_plan_id = list
                            .iter()
                            .find(|p| p.id == RECOMMENDED_PLAN_ID)
                            .or_else(|| list.first())
                            .map(|p| p.id.clone());
                    }
                    self.plans = list;
                }
                ProEvent::PlansLoaded(Err(e)) => {
                    self.error_msg = Some(e);
                }
                ProEvent::PixCreated(Ok(charge)) => {
                    self.pix_qr_tex = charge.qr_code_base64.as_deref().and_then(|b64| {
                        let raw = decode_base64(b64).ok()?;
                        let (w, h, rgba) = decode_image_to_rgba(&raw, 260, 260).ok()?;
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba,
                        );
                        Some(ctx.load_texture(
                            format!("pro_pix_qr_{}", charge.payment_id),
                            img,
                            egui::TextureOptions::NEAREST,
                        ))
                    });
                    self.pix_charge = Some(charge);
                    self.status_msg = Some("QR Code Pix gerado! Escaneie ou copie o código.".to_string());
                    self.error_msg = None;
                }
                ProEvent::PixCreated(Err(e)) => {
                    self.error_msg = Some(e);
                }
                ProEvent::PixStatusChecked(Ok(true)) => {
                    self.pix_charge = None;
                    self.pix_qr_tex = None;
                    self.needs_account_sync = true;
                    self.status_msg = Some("Pagamento aprovado! Seu plano Go Live Pro está ativo.".to_string());
                    self.error_msg = None;
                }
                ProEvent::PixStatusChecked(Ok(false)) => {
                    self.status_msg = Some("Pix ainda pendente. Aguarde alguns segundos e verifique de novo.".to_string());
                }
                ProEvent::PixStatusChecked(Err(e)) => {
                    self.error_msg = Some(e);
                }
                ProEvent::CardCheckoutUrl(Ok(url)) => {
                    crate::ui::external_link::request(&url);
                    self.status_msg = Some("Checkout aberto no navegador.".to_string());
                }
                ProEvent::CardCheckoutUrl(Err(e)) => {
                    self.error_msg = Some(e);
                }
            }
        }
    }
}

fn tier_tone(plan_id: &str) -> (Color32, VerifiedTone) {
    match plan_tier_of(plan_id) {
        "pro_ultra" => (ROSE_ACCENT, VerifiedTone::Ruby),
        "premium_max" => (AMBER_ACCENT, VerifiedTone::Gold),
        _ => (BLUE_ACCENT, VerifiedTone::Blue),
    }
}

fn current_account_plan_id(app: &GoLiveLiteApp) -> Option<&'static str> {
    let flags = app
        .logged_account
        .as_ref()
        .map(|a| a.flags.as_slice())
        .unwrap_or(&[]);
    if flags.iter().any(|f| f == "PRO_ULTRA") {
        Some("pro_ultra")
    } else if flags.iter().any(|f| f == "PRO_MAX") {
        Some("premium_max")
    } else if flags.iter().any(|f| f == "PRO") {
        Some("premium")
    } else {
        None
    }
}

fn current_plan_badge_label(app: &GoLiveLiteApp) -> &'static str {
    match current_account_plan_id(app) {
        Some("pro_ultra") => "Pro Ultra",
        Some("premium_max") => "Pro Max",
        Some("premium") => "Pro",
        _ => "Sem plano",
    }
}

struct ResolvedCyclePrice<'a> {
    price_label: &'a str,
    pix_price_label: &'a str,
    full_price_label: Option<&'a str>,
    monthly_equiv: &'a str,
    discount_pct: u64,
}

fn resolve_cycle_price<'a>(plan: &'a PremiumPlan, yearly: bool) -> ResolvedCyclePrice<'a> {
    let key = if yearly { "yearly" } else { "monthly" };
    if let Some(c) = plan.cycles.iter().find(|c| c.cycle == key) {
        ResolvedCyclePrice {
            price_label: if c.price_label.is_empty() {
                &plan.price_label
            } else {
                &c.price_label
            },
            pix_price_label: if c.pix_price_label.is_empty() {
                &plan.pix_price_label
            } else {
                &c.pix_price_label
            },
            full_price_label: c.full_price_label.as_deref().filter(|s| !s.is_empty()),
            monthly_equiv: &c.monthly_equivalent_label,
            discount_pct: c.discount_percent,
        }
    } else {
        ResolvedCyclePrice {
            price_label: &plan.price_label,
            pix_price_label: &plan.pix_price_label,
            full_price_label: None,
            monthly_equiv: "",
            discount_pct: 0,
        }
    }
}

pub fn render_pro_page(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let is_open = app.pro_page.as_ref().is_some_and(|p| p.open);
    if !is_open {
        return;
    }

    if let Some(mut st) = app.pro_page.take() {
        st.drain_events(ctx);
        if st.needs_account_sync {
            st.needs_account_sync = false;
            app.refresh_account_and_ws();
        }
        app.pro_page = Some(st);
    }

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.pro_page = None;
        return;
    }

    let token = app.config.account_token.clone();
    let logged_in = token.is_some();
    let active_plan_id = current_account_plan_id(app);
    let active_plan_label = current_plan_badge_label(app);
    let in_room = app.current_room.is_some();

    let mut close_page = false;
    let mut trigger_refresh = false;
    let mut open_login = false;
    let mut pix_req: Option<(String, String)> = None;
    let mut pix_check_id: Option<String> = None;
    let mut card_req: Option<(String, String)> = None;
    let mut gift_req: u8 = 0;

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(PAGE_BG).inner_margin(egui::Margin::ZERO))
        .show(ctx, |ui| {
            let Some(ref mut st) = app.pro_page else {
                return;
            };

            // Barra superior fixa da pagina Go Live Pro
            egui::Frame::none()
                .fill(CARD_BG)
                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                .inner_margin(egui::Margin::symmetric(18.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("<- Voltar").size(13.0).semibold().color(TEXT_PRIMARY),
                                )
                                .fill(Color32::from_rgb(33, 38, 45))
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .rounding(Rounding::same(8.0))
                                .min_size(Vec2::new(88.0, 32.0)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            close_page = true;
                        }

                        ui.add_space(6.0);
                        let (seal_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        icons::paint_verified_seal(ui.painter(), seal_rect.center(), 7.5, VerifiedTone::Blue);
                        ui.label(RichText::new("Go Live Pro").size(16.0).semibold().color(TEXT_PRIMARY));

                        egui::Frame::none()
                            .fill(Color32::from_rgb(33, 38, 45))
                            .rounding(Rounding::same(99.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Seu plano: {active_plan_label}"))
                                        .size(11.5)
                                        .color(if active_plan_id.is_some() { EMERALD_BRIGHT } else { TEXT_SECONDARY }),
                                );
                            });

                        if in_room {
                            egui::Frame::none()
                                .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 28))
                                .rounding(Rounding::same(99.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("Chamada ativa em segundo plano")
                                            .size(11.5)
                                            .color(EMERALD_BRIGHT),
                                    );
                                });
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !st.loading,
                                    egui::Button::new(RichText::new("Atualizar").size(12.5).color(TEXT_PRIMARY))
                                        .fill(BG_ELEVATED)
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(84.0, 30.0)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                trigger_refresh = true;
                            }
                        });
                    });
                });

            egui::ScrollArea::vertical()
                .id_salt("core_pro_page_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    let container_w = (avail_w - 32.0).clamp(320.0, 1060.0);
                    let side_pad = ((avail_w - container_w) * 0.5).max(16.0);

                    ui.horizontal(|ui| {
                        ui.add_space(side_pad);
                        ui.vertical(|ui| {
                            ui.set_width(container_w);
                            ui.add_space(18.0);

                            // 1) Hero (`ProCardsHero`)
                            render_hero(ui, st, container_w);
                            ui.add_space(14.0);

                            if let Some(ref err) = st.error_msg {
                                ui.label(RichText::new(err).size(12.5).color(RED));
                                ui.add_space(6.0);
                            } else if let Some(ref msg) = st.status_msg {
                                ui.label(RichText::new(msg).size(12.5).color(EMERALD_BRIGHT));
                                ui.add_space(6.0);
                            }

                            if st.plans.is_empty() {
                                egui::Frame::none()
                                    .fill(CARD_BG)
                                    .rounding(Rounding::same(18.0))
                                    .inner_margin(egui::Margin::same(24.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(if st.loading {
                                                "Carregando planos do Go Live Pro..."
                                            } else {
                                                "Nenhum plano disponível no momento."
                                            })
                                            .size(14.0)
                                            .color(TEXT_MUTED),
                                        );
                                    });
                                ui.add_space(24.0);
                                return;
                            }

                            // 2) Cards dos planos (`ProPlanCards`)
                            let clicked_login = render_plan_cards(
                                ui,
                                st,
                                container_w,
                                logged_in,
                                active_plan_id,
                            );
                            if clicked_login {
                                open_login = true;
                            }
                            ui.add_space(18.0);

                            // 3) Cartao de pagamento (Pix ou Cartao) para o plano selecionado
                            render_checkout_panel(
                                ui,
                                st,
                                logged_in,
                                &mut pix_req,
                                &mut pix_check_id,
                                &mut card_req,
                                &mut open_login,
                            );
                            // `pro.proPanel.giftSomeoneAPlan` (so com conta) + resgatar um codigo recebido.
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 18.0;
                                for (lbl, which) in [("Presentear alguém com um plano", 1u8), ("Resgatar presente", 2u8)] {
                                    if which == 1 && !logged_in {
                                        continue;
                                    }
                                    let (r, resp) = ui.allocate_exact_size(vec2(22.0 + ui.fonts(|f| f.layout_no_wrap(lbl.to_string(), egui::FontId::proportional(14.0), TEXT_SECONDARY).size().x), 22.0), Sense::click());
                                    let hov = resp.hovered();
                                    crate::ui::svg_icon::paint(ui.painter(), "md_card_giftcard", crate::ui::svg_icon::MD_CARD_GIFTCARD, egui::pos2(r.left() + 8.0, r.center().y), 16.0, EMERALD_BRIGHT);
                                    let g = ui.painter().text(egui::pos2(r.left() + 22.0, r.center().y), egui::Align2::LEFT_CENTER, lbl, egui::FontId::proportional(14.0), TEXT_SECONDARY);
                                    if hov {
                                        ui.painter().hline(g.x_range(), g.bottom() + 1.0, Stroke::new(1.0_f32, TEXT_SECONDARY));
                                    }
                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        gift_req = which;
                                    }
                                }
                            });
                            ui.add_space(18.0);

                            // 4) "Em todos os planos" + Tabela comparativa (`ProEveryPlan` + `ProCardsTable`)
                            render_every_plan(ui, &st.plans);
                            ui.add_space(14.0);
                            render_comparison_table(ui, &st.plans, container_w);
                            ui.add_space(28.0);
                        });
                    });
                });
        });

    if close_page {
        app.pro_page = None;
        return;
    }
    match gift_req {
        1 => app.open_gift_plan(ctx),
        2 => app.open_gift_claim(None, ctx),
        _ => {}
    }

    if open_login {
        app.pro_page = None;
        app.show_login_box = true;
        return;
    }

    if let Some(ref mut st) = app.pro_page {
        if trigger_refresh {
            st.refresh(token.clone(), ctx);
        }
        if let (Some((plan_id, cycle)), Some(tok)) = (pix_req, token.clone()) {
            st.loading = true;
            st.error_msg = None;
            spawn_create_pix(
                plan_id,
                cycle,
                Some(st.pix_email.clone()),
                Some(st.pix_tax_id.clone()),
                tok,
                st.tx.clone(),
                ctx.clone(),
            );
        }
        if let (Some(pid), Some(tok)) = (pix_check_id, token.clone()) {
            st.loading = true;
            spawn_check_pix(pid, tok, st.tx.clone(), ctx.clone());
        }
        if let (Some((plan_id, cycle)), Some(tok)) = (card_req, token) {
            st.loading = true;
            st.error_msg = None;
            spawn_card_checkout(plan_id, cycle, tok, st.tx.clone(), ctx.clone());
        }
    }
}

fn render_hero(ui: &mut egui::Ui, st: &mut ProPageState, container_w: f32) {
    let top_title = st
        .plans
        .last()
        .map(|p| p.title.clone())
        .unwrap_or_else(|| "Pro Ultra".to_string());
    let max_discount = st
        .plans
        .iter()
        .flat_map(|p| p.cycles.iter())
        .filter(|c| c.cycle == "yearly")
        .map(|c| c.discount_percent)
        .max()
        .unwrap_or(0);
    let top_screens = st
        .plans
        .last()
        .map(|p| multi_screen_limit(plan_tier_of(&p.id)))
        .unwrap_or(6);

    egui::Frame::none()
        .fill(CARD_BG)
        .rounding(Rounding::same(22.0))
        .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(14)))
        .inner_margin(egui::Margin::same(22.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let wide = container_w >= 720.0;
            if wide {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((container_w - 44.0 - 320.0).max(260.0));
                        render_hero_left(ui, st, max_discount);
                    });
                    ui.add_space(18.0);
                    render_hero_monitor(ui, &top_title, top_screens);
                });
            } else {
                render_hero_left(ui, st, max_discount);
                ui.add_space(14.0);
                render_hero_monitor(ui, &top_title, top_screens);
            }
        });
}

fn render_hero_left(ui: &mut egui::Ui, st: &mut ProPageState, max_discount: u64) {
    ui.horizontal(|ui| {
        let (dot_r, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
        ui.painter().circle_filled(dot_r.center(), 3.0, BLUE_ACCENT);
        ui.label(
            RichText::new("GO LIVE PRO")
                .size(11.5)
                .semibold()
                .color(Color32::from_rgb(96, 165, 250)),
        );
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Transmita no").size(28.0).semibold().color(TEXT_PRIMARY));
        ui.label(RichText::new("máximo").size(28.0).semibold().color(Color32::from_rgb(96, 165, 250)));
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new("Compartilhe em até 4K a 240 FPS, envie várias telas simultâneas, personalize seu perfil e ajude a manter o Go Live online.")
            .size(13.0)
            .color(TEXT_SECONDARY),
    );
    ui.add_space(12.0);

    // Toggle Mensal / Anual (-XX%)
    egui::Frame::none()
        .fill(PAGE_BG)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(4.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let m_sel = !st.yearly_billing;
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Mensal")
                                .size(13.0)
                                .semibold()
                                .color(if m_sel { Color32::WHITE } else { TEXT_SECONDARY }),
                        )
                        .fill(if m_sel { Color32::from_rgb(37, 99, 235) } else { Color32::TRANSPARENT })
                        .rounding(Rounding::same(9.0))
                        .min_size(Vec2::new(88.0, 32.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    st.yearly_billing = false;
                }

                let y_sel = st.yearly_billing;
                let y_label = if max_discount > 0 {
                    format!("Anual (-{max_discount}%)")
                } else {
                    "Anual".to_string()
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(y_label)
                                .size(13.0)
                                .semibold()
                                .color(if y_sel { Color32::WHITE } else { TEXT_SECONDARY }),
                        )
                        .fill(if y_sel { Color32::from_rgb(37, 99, 235) } else { Color32::TRANSPARENT })
                        .rounding(Rounding::same(9.0))
                        .min_size(Vec2::new(124.0, 32.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    st.yearly_billing = true;
                }
            });
        });
}

fn render_hero_monitor(ui: &mut egui::Ui, top_title: &str, top_screens: u32) {
    egui::Frame::none()
        .fill(Color32::from_rgb(37, 99, 235))
        .rounding(Rounding::same(18.0))
        .inner_margin(egui::Margin::same(8.0))
        .show(ui, |ui| {
            ui.set_width(292.0);
            egui::Frame::none()
                .fill(PAGE_BG)
                .rounding(Rounding::same(13.0))
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 32))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new("● AO VIVO").size(10.5).semibold().color(EMERALD_BRIGHT));
                            });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(top_title).size(11.5).semibold().color(TEXT_MUTED));
                        });
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("4K").size(40.0).semibold().color(Color32::WHITE));
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(RichText::new("240 FPS").size(13.0).semibold().color(TEXT_PRIMARY))
                                    .wrap_mode(egui::TextWrapMode::Extend),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{top_screens} telas ao mesmo tempo"))
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                    });
                    ui.add_space(12.0);
                    // Medidor de bitrate de 20 barras
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                    let step = bar_rect.width() / 20.0;
                    for i in 0..20 {
                        let x0 = bar_rect.left() + i as f32 * step;
                        let r = Rect::from_min_max(
                            pos2(x0, bar_rect.top()),
                            pos2((x0 + step - 2.0).max(x0 + 1.0), bar_rect.bottom()),
                        );
                        let col = if i < 9 {
                            BLUE_ACCENT
                        } else if i < 15 {
                            AMBER_ACCENT
                        } else {
                            Color32::from_rgb(63, 63, 70)
                        };
                        ui.painter().rect_filled(r, Rounding::same(2.0), col);
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("BITRATE").size(10.0).semibold().color(TEXT_MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new("ATÉ 32 MBPS").size(10.0).semibold().color(TEXT_MUTED));
                        });
                    });
                });
        });
}

fn render_plan_cards(
    ui: &mut egui::Ui,
    st: &mut ProPageState,
    container_w: f32,
    logged_in: bool,
    active_plan_id: Option<&str>,
) -> bool {
    let mut ask_login = false;
    let count = st.plans.len().max(1);
    let stacked = container_w < 740.0;
    let gap = 12.0_f32;
    let col_w = if stacked {
        container_w
    } else {
        ((container_w - gap * (count as f32 - 1.0)) / count as f32).max(200.0)
    };

    let mut next_selected: Option<String> = None;
    let plans = st.plans.clone();
    let yearly = st.yearly_billing;
    let selected_id = st.selected_plan_id.clone();

    if stacked {
        for (idx, plan) in plans.iter().enumerate() {
            let prev = idx.checked_sub(1).and_then(|i| plans.get(i));
            if render_single_plan_card(
                ui,
                plan,
                prev,
                col_w,
                yearly,
                selected_id.as_deref() == Some(plan.id.as_str()),
                active_plan_id == Some(plan.id.as_str()),
                logged_in,
                &mut next_selected,
            ) {
                ask_login = true;
            }
            ui.add_space(10.0);
        }
    } else {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, plan) in plans.iter().enumerate() {
                let prev = idx.checked_sub(1).and_then(|i| plans.get(i));
                if render_single_plan_card(
                    ui,
                    plan,
                    prev,
                    col_w,
                    yearly,
                    selected_id.as_deref() == Some(plan.id.as_str()),
                    active_plan_id == Some(plan.id.as_str()),
                    logged_in,
                    &mut next_selected,
                ) {
                    ask_login = true;
                }
            }
        });
    }

    if let Some(id) = next_selected {
        st.selected_plan_id = Some(id);
        st.pix_charge = None;
        st.pix_qr_tex = None;
    }
    ask_login
}

#[allow(clippy::too_many_arguments)]
fn render_single_plan_card(
    ui: &mut egui::Ui,
    plan: &PremiumPlan,
    prev_plan: Option<&PremiumPlan>,
    width: f32,
    yearly: bool,
    selected: bool,
    is_current: bool,
    logged_in: bool,
    next_selected: &mut Option<String>,
) -> bool {
    let mut ask_login = false;
    let (tone_col, seal_tone) = tier_tone(&plan.id);
    let recommended = plan.id == RECOMMENDED_PLAN_ID;
    let border_col = if selected {
        BLUE_ACCENT
    } else if recommended {
        AMBER_ACCENT
    } else {
        Color32::from_white_alpha(18)
    };
    let border_w: f32 = if selected || recommended { 1.8 } else { 1.0 };

    let tier = plan_tier_of(&plan.id);
    let screens = multi_screen_limit(tier);
    let max_res = if plan.features.iter().any(|f| f == "quality_2160p") {
        "4K"
    } else if plan.features.iter().any(|f| f == "quality_1440p") {
        "2K"
    } else {
        "1080p"
    };
    let max_fps = if plan.features.iter().any(|f| f == "fps_120") {
        "240"
    } else {
        "60"
    };
    let third_stat = plan
        .upload_limit_mb
        .map(format_upload_limit_mb)
        .unwrap_or_else(|| format!("+{}", format_points_br(plan.purchase_points)));
    let third_lbl = if plan.upload_limit_mb.is_some() {
        "ENVIO"
    } else {
        "PONTOS"
    };

    let pricing = resolve_cycle_price(plan, yearly);

    egui::Frame::none()
        .fill(CARD_BG)
        .stroke(Stroke::new(border_w, border_col))
        .rounding(Rounding::same(20.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(160.0));
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let (sr, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    icons::paint_verified_seal(ui.painter(), sr.center(), 8.0, seal_tone);
                    ui.label(RichText::new(&plan.title).size(18.0).semibold().color(tone_col));
                    if recommended {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::Frame::none()
                                .fill(AMBER_ACCENT)
                                .rounding(Rounding::same(99.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                .show(ui, |ui| {
                                    ui.label(RichText::new("Recomendado").size(10.5).semibold().color(Color32::WHITE));
                                });
                        });
                    }
                });

                ui.add_space(4.0);
                ui.label(RichText::new(&plan.description).size(12.0).color(TEXT_SECONDARY));
                ui.add_space(10.0);

                // Barra de 3 estatisticas
                egui::Frame::none()
                    .fill(PAGE_BG)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 8.0))
                    .show(ui, |ui| {
                        let stat_w = (ui.available_width() / 3.0).floor();
                        ui.horizontal(|ui| {
                            for (val, lbl) in [
                                (format!("{max_res} {max_fps}"), "QUALIDADE"),
                                (format!("{screens}"), "TELAS"),
                                (third_stat, third_lbl),
                            ] {
                                ui.vertical_centered(|ui| {
                                    ui.set_width(stat_w);
                                    ui.label(RichText::new(val).size(13.5).semibold().color(TEXT_PRIMARY));
                                    ui.label(RichText::new(lbl).size(9.5).color(TEXT_MUTED));
                                });
                            }
                        });
                    });

                ui.add_space(12.0);
                if let Some(full) = pricing.full_price_label {
                    ui.label(
                        RichText::new(full)
                            .size(12.0)
                            .strikethrough()
                            .color(TEXT_MUTED),
                    );
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(pricing.price_label)
                            .size(24.0)
                            .semibold()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(if yearly { "/ ano" } else { "/ mês" })
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );
                });
                if yearly && !pricing.monthly_equiv.is_empty() {
                    ui.label(
                        RichText::new(format!("Equivalente a {}/mês", pricing.monthly_equiv))
                            .size(11.5)
                            .color(EMERALD_BRIGHT),
                    );
                }

                ui.add_space(10.0);
                let cta_text = if is_current {
                    "Seu plano atual".to_string()
                } else if logged_in {
                    format!("Escolher {}", plan.title)
                } else {
                    format!("Entrar e assinar {}", plan.title)
                };
                let btn_fill = if selected {
                    BLUE_ACCENT
                } else if is_current {
                    BG_ELEVATED
                } else {
                    Color32::WHITE
                };
                let btn_fg = if selected {
                    Color32::WHITE
                } else if is_current {
                    TEXT_PRIMARY
                } else {
                    Color32::from_rgb(15, 23, 42)
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(cta_text).size(13.0).semibold().color(btn_fg))
                            .fill(btn_fill)
                            .rounding(Rounding::same(12.0))
                            .min_size(Vec2::new(ui.available_width(), 38.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    if !logged_in {
                        ask_login = true;
                    } else {
                        *next_selected = Some(plan.id.clone());
                    }
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                if let Some(prev) = prev_plan {
                    ui.label(
                        RichText::new(format!("Tudo do {} +", prev.title))
                            .size(11.0)
                            .semibold()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                }

                let prev_feats: Vec<&str> = prev_plan
                    .map(|p| p.features.iter().map(String::as_str).collect())
                    .unwrap_or_default();
                let mut shown_lines = 0usize;
                for feat in &plan.features {
                    if prev_plan.is_some() && prev_feats.contains(&feat.as_str()) {
                        continue;
                    }
                    if let Some(lbl) = feature_label_pt(feat) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("✓").size(12.5).semibold().color(EMERALD_BRIGHT));
                            ui.label(RichText::new(lbl).size(12.0).color(TEXT_SECONDARY));
                        });
                        shown_lines += 1;
                    }
                    if prev_plan.is_none() && shown_lines >= 8 {
                        break;
                    }
                }
                if plan.purchase_points > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("✓").size(12.5).semibold().color(EMERALD_BRIGHT));
                        ui.label(
                            RichText::new(format!(
                                "{} pontos na hora a cada pagamento",
                                format_points_br(plan.purchase_points)
                            ))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                        );
                    });
                }
                if plan.daily_points > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("✓").size(12.5).semibold().color(EMERALD_BRIGHT));
                        ui.label(
                            RichText::new(format!(
                                "+{} pontos por dia de assinatura",
                                format_points_br(plan.daily_points)
                            ))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                        );
                    });
                }
            });
        });

    ask_login
}

#[allow(clippy::too_many_arguments)]
fn render_checkout_panel(
    ui: &mut egui::Ui,
    st: &mut ProPageState,
    logged_in: bool,
    pix_req: &mut Option<(String, String)>,
    pix_check_id: &mut Option<String>,
    card_req: &mut Option<(String, String)>,
    open_login: &mut bool,
) {
    let selected = st
        .selected_plan_id
        .as_deref()
        .and_then(|id| st.plans.iter().find(|p| p.id == id))
        .or_else(|| st.plans.first())
        .cloned();
    let Some(plan) = selected else {
        return;
    };

    let cycle_key = if st.yearly_billing { "yearly" } else { "monthly" };
    let pricing = resolve_cycle_price(&plan, st.yearly_billing);

    egui::Frame::none()
        .fill(CARD_BG)
        .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(20)))
        .rounding(Rounding::same(18.0))
        .inner_margin(egui::Margin::same(18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Finalizar assinatura: {} ({})",
                            plan.title,
                            if st.yearly_billing { "Anual" } else { "Mensal" }
                        ))
                        .size(15.5)
                        .semibold()
                        .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Pix: {}   •   Cartão: {}",
                            pricing.pix_price_label, pricing.price_label
                        ))
                        .size(12.5)
                        .color(EMERALD_BRIGHT),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !logged_in {
                        if ui
                            .add(egui::Button::new("Entrar para pagar").fill(BLUE_ACCENT))
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            *open_login = true;
                        }
                    } else {
                        if ui
                            .add_enabled(
                                plan.available && !st.loading,
                                egui::Button::new("Assinar no Cartão").fill(BG_ELEVATED),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            *card_req = Some((plan.id.clone(), cycle_key.to_string()));
                        }
                        if plan.pix_available
                            && ui
                                .add_enabled(
                                    plan.available && !st.loading,
                                    egui::Button::new("Pagar com Pix").fill(EMERALD),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                        {
                            *pix_req = Some((plan.id.clone(), cycle_key.to_string()));
                        }
                    }
                });
            });

            if logged_in && plan.pix_available {
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("E-mail (Pix):").size(11.5).color(TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut st.pix_email)
                            .desired_width(210.0)
                            .hint_text("seu@email.com (se necessário)"),
                    );
                    ui.label(RichText::new("CPF (Pix):").size(11.5).color(TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut st.pix_tax_id)
                            .desired_width(140.0)
                            .hint_text("000.000.000-00"),
                    );
                });
            }

            if let Some(pix) = st.pix_charge.clone() {
                ui.add_space(12.0);
                egui::Frame::none()
                    .fill(PAGE_BG)
                    .stroke(Stroke::new(1.0_f32, EMERALD))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(ref tex) = st.pix_qr_tex {
                                ui.image((tex.id(), vec2(150.0, 150.0)));
                            }
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Pix aguardando pagamento ({} • {} dias)",
                                        pix.amount_label, pix.days
                                    ))
                                    .size(13.5)
                                    .semibold()
                                    .color(TEXT_PRIMARY),
                                );
                                if let Some(ref code) = pix.qr_code {
                                    let mut copy = code.clone();
                                    ui.add(egui::TextEdit::singleline(&mut copy).desired_width(380.0));
                                    if ui.button("Copiar Pix Copia e Cola").clicked() {
                                        ui.ctx().copy_text(code.clone());
                                        st.status_msg = Some("Código Pix copiado!".to_string());
                                    }
                                }
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(egui::Button::new("Já paguei — verificar").fill(EMERALD))
                                        .clicked()
                                    {
                                        *pix_check_id = Some(pix.payment_id.clone());
                                    }
                                    if ui.button("Fechar Pix").clicked() {
                                        st.pix_charge = None;
                                        st.pix_qr_tex = None;
                                    }
                                });
                            });
                        });
                    });
            }
        });
}

fn render_every_plan(ui: &mut egui::Ui, plans: &[PremiumPlan]) {
    let shared_keys = [
        "verified_badge",
        "no_ads",
        "quality_2160p",
        "fps_120",
        "bitrate_maximo",
        "avatar_gallery",
        "room_theme",
        "dedicated_turn",
    ];
    let present: Vec<&'static str> = shared_keys
        .into_iter()
        .filter(|k| plans.iter().all(|p| p.features.iter().any(|f| f == k)))
        .filter_map(feature_label_pt)
        .collect();
    if present.is_empty() {
        return;
    }
    egui::Frame::none()
        .fill(CARD_BG)
        .rounding(Rounding::same(18.0))
        .inner_margin(egui::Margin::same(18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Em todos os planos").size(16.0).semibold().color(TEXT_PRIMARY));
            ui.add_space(8.0);
            egui::Grid::new("pro_every_plan_grid")
                .num_columns(2)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    for (idx, lbl) in present.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("✓").size(12.5).semibold().color(EMERALD_BRIGHT));
                            ui.label(RichText::new(*lbl).size(12.5).color(TEXT_SECONDARY));
                        });
                        if idx % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        });
}

fn render_comparison_table(ui: &mut egui::Ui, plans: &[PremiumPlan], container_w: f32) {
    egui::Frame::none()
        .fill(CARD_BG)
        .rounding(Rounding::same(18.0))
        .inner_margin(egui::Margin::same(18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Compare tudo").size(16.0).semibold().color(TEXT_PRIMARY));
            ui.add_space(10.0);

            let cols = plans.len() + 2;
            let label_w = (container_w * 0.34).clamp(150.0, 320.0);

            egui::ScrollArea::horizontal()
                .id_salt("pro_compare_hscroll")
                .show(ui, |ui| {
                    egui::Grid::new("pro_compare_matrix")
                        .num_columns(cols)
                        .striped(true)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(label_w);
                                ui.label(RichText::new("Recurso").size(12.0).semibold().color(TEXT_MUTED));
                            });
                            ui.label(RichText::new("Sem plano").size(12.0).semibold().color(TEXT_MUTED));
                            for p in plans {
                                let (col, _) = tier_tone(&p.id);
                                ui.label(RichText::new(&p.title).size(12.5).semibold().color(col));
                            }
                            ui.end_row();

                            // Resolucao / FPS / Bitrate / Telas / Envio / Pontos
                            compare_row_str(ui, label_w, "Resolução máxima", "1080p", plans, |p| {
                                if p.features.iter().any(|f| f == "quality_2160p") {
                                    "4K (2160p)".to_string()
                                } else if p.features.iter().any(|f| f == "quality_1440p") {
                                    "2K (1440p)".to_string()
                                } else {
                                    "1080p".to_string()
                                }
                            });
                            compare_row_str(ui, label_w, "Taxa de quadros", "60 FPS", plans, |p| {
                                if p.features.iter().any(|f| f == "fps_120") {
                                    "Até 240 FPS".to_string()
                                } else {
                                    "60 FPS".to_string()
                                }
                            });
                            compare_row_str(ui, label_w, "Telas simultâneas", "2 telas", plans, |p| {
                                format!("{} telas", multi_screen_limit(plan_tier_of(&p.id)))
                            });
                            compare_row_str(ui, label_w, "Limite de arquivo", "—", plans, |p| {
                                p.upload_limit_mb
                                    .map(format_upload_limit_mb)
                                    .unwrap_or_else(|| "—".to_string())
                            });
                            compare_row_str(ui, label_w, "Pontos na compra", "—", plans, |p| {
                                if p.purchase_points > 0 {
                                    format!("{} pts", format_points_br(p.purchase_points))
                                } else {
                                    "—".to_string()
                                }
                            });
                            compare_row_str(ui, label_w, "Pontos diários", "—", plans, |p| {
                                if p.daily_points > 0 {
                                    format!("+{} pts/dia", format_points_br(p.daily_points))
                                } else {
                                    "—".to_string()
                                }
                            });

                            for (feat, label) in [
                                ("no_ads", "Navegar sem anúncios"),
                                ("dedicated_turn", "Servidor TURN dedicado"),
                                ("avatar_upload", "Foto de perfil personalizada"),
                                ("banner_upload", "Banner de perfil personalizado"),
                                ("profile_gradient", "Cores e degradê no perfil"),
                                ("room_theme_set", "Trocar tema de qualquer sala"),
                                ("clip_no_watermark", "Clipes sem marca d'água"),
                                ("call_transcript", "Transcrição de voz em chamadas"),
                                ("live_translation", "Tradução ao vivo nas chamadas"),
                                ("avatar_shape", "Formato personalizado do avatar"),
                                ("profile_links", "Links sociais no perfil"),
                                ("force_relay", "Ocultar IP na chamada"),
                                ("uncapped_relay", "Relay sem limite de qualidade"),
                            ] {
                                ui.vertical(|ui| {
                                    ui.set_width(label_w);
                                    ui.label(RichText::new(label).size(12.0).color(TEXT_SECONDARY));
                                });
                                ui.label(RichText::new("—").size(12.0).color(TEXT_MUTED));
                                for p in plans {
                                    let has = p.features.iter().any(|f| f == feat);
                                    ui.label(
                                        RichText::new(if has { "✓" } else { "—" })
                                            .size(12.5)
                                            .semibold()
                                            .color(if has { EMERALD_BRIGHT } else { TEXT_MUTED }),
                                    );
                                }
                                ui.end_row();
                            }
                        });
                });
        });
}

fn compare_row_str<F>(
    ui: &mut egui::Ui,
    label_w: f32,
    label: &str,
    free_val: &str,
    plans: &[PremiumPlan],
    val_fn: F,
) where
    F: Fn(&PremiumPlan) -> String,
{
    ui.vertical(|ui| {
        ui.set_width(label_w);
        ui.label(RichText::new(label).size(12.0).color(TEXT_SECONDARY));
    });
    ui.label(RichText::new(free_val).size(12.0).color(TEXT_MUTED));
    for p in plans {
        ui.label(RichText::new(val_fn(p)).size(12.0).semibold().color(TEXT_PRIMARY));
    }
    ui.end_row();
}
