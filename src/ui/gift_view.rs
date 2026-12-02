//! Presentes (Core): copia do `GiftClaimDialog.tsx` ("Resgatar um presente") e do
//! `GiftPlanDialog.tsx` ("Presentear um plano") do site. O estado so existe enquanto um dos dois
//! esta aberto (`app.gift`), e a rede e so por clique (ver `net/gift.rs`). A unica repeticao e a
//! conferencia do Pix enquanto o QR esta na tela, a cada 5 s, como o `POLL_MS` do site.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Color32, Layout, Mesh, Rect, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::net::gift::{self, GiftCharge, GiftEvent, GiftInfo, MyGift, PersonHit};
use crate::net::pro::PremiumPlan;
use crate::ui::svg_icon;
use crate::ui::theme::*;

const ZINC_50: Color32 = Color32::from_rgb(250, 250, 250);
const ZINC_950: Color32 = Color32::from_rgb(9, 9, 11);
const PIX: Color32 = Color32::from_rgb(0x32, 0xBC, 0xAD);
const PIX_POLL: Duration = Duration::from_secs(5);

#[derive(PartialEq)]
enum ClaimStep {
    Entry,
    Loading,
    Missing,
    Ready,
    Done(u64),
}

pub struct GiftToast {
    pub message: String,
    pub is_received: bool,
    pub created_at: Instant,
}

pub enum GiftDialog {
    Claim,
    Plan,
}

pub struct GiftState {
    pub dialog: GiftDialog,
    tx: Sender<GiftEvent>,
    rx: Receiver<GiftEvent>,
    // Resgatar
    manual: bool,
    draft: String,
    step: ClaimStep,
    info: Option<GiftInfo>,
    busy: bool,
    error: Option<String>,
    reason: String,
    // Presentear
    link_mode: bool,
    query: String,
    searched: String,
    people: Vec<PersonHit>,
    recipient: Option<PersonHit>,
    plans: Vec<PremiumPlan>,
    plans_loaded: bool,
    plan_id: Option<String>,
    cycle: String,
    needs_email: bool,
    needs_tax: bool,
    email: String,
    tax_id: String,
    mine: Vec<MyGift>,
    charge: Option<GiftCharge>,
    qr: Option<egui::TextureHandle>,
    show_code: bool,
    settled: bool,
    last_poll: Option<Instant>,
    copied: Option<(String, Instant)>,
}

impl GiftState {
    fn new(dialog: GiftDialog) -> Self {
        let (tx, rx) = channel();
        Self {
            dialog,
            tx,
            rx,
            manual: true,
            draft: String::new(),
            step: ClaimStep::Entry,
            info: None,
            busy: false,
            error: None,
            reason: String::new(),
            link_mode: true,
            query: String::new(),
            searched: String::new(),
            people: Vec::new(),
            recipient: None,
            plans: Vec::new(),
            plans_loaded: false,
            plan_id: None,
            cycle: "monthly".into(),
            needs_email: false,
            needs_tax: false,
            email: String::new(),
            tax_id: String::new(),
            mine: Vec::new(),
            charge: None,
            qr: None,
            show_code: false,
            settled: false,
            last_poll: None,
            copied: None,
        }
    }
}

impl GoLiveLiteApp {
    /// "Resgatar um presente". Com `code` (um link `/gift/<codigo>` do chat) ja abre o presente.
    pub fn open_gift_claim(&mut self, code: Option<&str>, ctx: &egui::Context) {
        let mut st = GiftState::new(GiftDialog::Claim);
        if let Some(c) = code.map(gift::normalize_code).filter(|c| !c.is_empty()) {
            st.manual = false;
            st.step = ClaimStep::Loading;
            gift::lookup(c, st.tx.clone(), ctx.clone());
        }
        self.gift = Some(Box::new(st));
    }

    /// "Presentear um plano" (Pix). Sem conta, leva ao login, como o site faz com a pagina /pro.
    pub fn open_gift_plan(&mut self, ctx: &egui::Context) {
        let Some(tok) = self.config.account_token.clone() else {
            self.open_pro_page(ctx);
            return;
        };
        let st = GiftState::new(GiftDialog::Plan);
        gift::load_plans_and_gifts(tok, st.tx.clone(), ctx.clone());
        self.gift = Some(Box::new(st));
    }
}

fn plan_tone(plan_id: &str) -> (Color32, Color32, Color32, Color32) {
    // (inicio, meio, fim do degrade do `PlanBand`, cor do botao `PLAN_TONE_BUTTON`)
    match crate::net::pro::plan_tier_of(plan_id) {
        "pro_ultra" => (
            Color32::from_rgb(244, 63, 94),
            Color32::from_rgb(190, 18, 60),
            Color32::from_rgb(69, 10, 10),
            Color32::from_rgb(159, 18, 57),
        ),
        "premium_max" => (
            Color32::from_rgb(252, 211, 77),
            Color32::from_rgb(245, 158, 11),
            Color32::from_rgb(234, 88, 12),
            Color32::from_rgb(245, 158, 11),
        ),
        _ => (
            Color32::from_rgb(56, 189, 248),
            Color32::from_rgb(59, 130, 246),
            Color32::from_rgb(79, 70, 229),
            Color32::from_rgb(37, 99, 235),
        ),
    }
}

/// `bg-gradient-to-br from-a via-b to-c` num retangulo.
fn paint_gradient(p: &egui::Painter, r: Rect, a: Color32, b: Color32, c: Color32) {
    let mut m = Mesh::default();
    for (pt, col) in [(r.left_top(), a), (r.right_top(), b), (r.right_bottom(), c), (r.left_bottom(), b)] {
        m.colored_vertex(pt, col);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
}

fn big_button(ui: &mut egui::Ui, label: &str, fill: Color32, text: Color32, enabled: bool) -> bool {
    let w = ui.available_width();
    centered_button(ui, vec2(w, 44.0), label, 14.0, fill, text, Stroke::NONE, 12.0, enabled)
}

fn quiet_button(ui: &mut egui::Ui, label: &str) -> bool {
    let w = ui.available_width();
    centered_button(ui, vec2(w, 34.0), label, 13.5, Color32::TRANSPARENT, TEXT_SECONDARY, Stroke::NONE, 12.0, true)
}

fn outline_button(ui: &mut egui::Ui, label: &str) -> bool {
    let w = ui.available_width();
    centered_button(ui, vec2(w, 42.0), label, 13.5, Color32::TRANSPARENT, TEXT_PRIMARY, Stroke::new(1.0_f32, BORDER_STRONG), 12.0, true)
}

fn gift_circle(ui: &mut egui::Ui, col: Color32) {
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 28.0, BG_ELEVATED);
        svg_icon::paint(ui.painter(), "md_card_giftcard", svg_icon::MD_CARD_GIFTCARD, r.center(), 28.0, col);
    });
}

fn centered(ui: &mut egui::Ui, t: RichText) {
    ui.vertical_centered(|ui| {
        ui.add(egui::Label::new(t).wrap());
    });
}

/// `CodeRow` do site: o link do presente e "Copiar".
fn code_row(ui: &mut egui::Ui, copied: &mut Option<(String, Instant)>, code: &str, label: Option<&str>) {
    let link = gift::gift_link(code);
    if let Some(l) = label {
        ui.label(RichText::new(l).size(12.0).color(TEXT_SECONDARY));
    }
    ui.horizontal(|ui| {
        let was = copied.as_ref().is_some_and(|(c, t)| c == code && t.elapsed() < Duration::from_secs(2));
        let btn_w = 84.0;
        egui::Frame::none()
            .fill(BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - btn_w - 24.0).max(120.0));
                ui.add(egui::Label::new(RichText::new(&link).monospace().size(12.0).color(TEXT_PRIMARY)).truncate());
            });
        let b = ui.add(
            egui::Button::new(RichText::new(if was { "Copiado" } else { "Copiar" }).size(12.5).color(Color32::WHITE))
                .fill(if was { EMERALD } else { BORDER_SUBTLE })
                .rounding(Rounding::same(10.0))
                .min_size(vec2(btn_w, 34.0)),
        );
        if b.clicked() {
            ui.ctx().copy_text(link.clone());
            *copied = Some((code.to_string(), Instant::now()));
            ui.ctx().request_repaint_after(Duration::from_secs(2));
        }
    });
}

pub fn render_gift_dialogs(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let Some(mut st) = app.gift.take() else {
        return;
    };
    let token = app.config.account_token.clone();
    let mut refresh_account = false;

    while let Ok(ev) = st.rx.try_recv() {
        match ev {
            GiftEvent::Looked(Some(info)) => {
                st.info = Some(info);
                st.step = ClaimStep::Ready;
            }
            GiftEvent::Looked(None) => st.step = ClaimStep::Missing,
            GiftEvent::Redeemed(Ok(until)) => {
                st.busy = false;
                st.step = ClaimStep::Done(until);
                refresh_account = true;
            }
            GiftEvent::Redeemed(Err((msg, reason))) => {
                st.busy = false;
                st.error = Some(msg);
                st.reason = reason;
            }
            GiftEvent::Plans(list) => {
                st.plans_loaded = true;
                st.plan_id = list
                    .iter()
                    .find(|p| p.id == "premium_max")
                    .or_else(|| list.first())
                    .map(|p| p.id.clone());
                st.plans = list;
            }
            GiftEvent::MyGifts(list) => st.mine = list,
            GiftEvent::People(q, hits) => {
                if q == st.query.trim() {
                    st.people = hits;
                }
            }
            GiftEvent::Charged(Ok(ch)) => {
                st.busy = false;
                st.error = None;
                st.qr = ch.qr_code_base64.as_deref().and_then(|b64| {
                    let raw = crate::net::http_client::decode_base64(b64).ok()?;
                    let (w, h, rgba) = crate::media::image_decode::decode_image_to_rgba(&raw, 240, 240).ok()?;
                    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    Some(ctx.load_texture(format!("gift_pix_{}", ch.payment_id), img, egui::TextureOptions::NEAREST))
                });
                st.last_poll = Some(Instant::now());
                st.settled = false;
                st.charge = Some(ch);
            }
            GiftEvent::Charged(Err((msg, e, t))) => {
                st.busy = false;
                st.error = Some(msg);
                st.needs_email |= e;
                st.needs_tax |= t;
            }
            GiftEvent::Status { status, code } => {
                if status == "paid" || status == "delivered" {
                    st.settled = true;
                    if let (Some(ch), Some(c)) = (st.charge.as_mut(), code) {
                        ch.code = Some(c);
                    }
                    if let Some(t) = token.clone() {
                        gift::load_plans_and_gifts(t, st.tx.clone(), ctx.clone());
                    }
                }
            }
        }
    }

    // Conferencia do Pix enquanto o QR esta aberto e nao caiu.
    if let (Some(ch), false, Some(t)) = (st.charge.as_ref(), st.settled, token.clone()) {
        if st.last_poll.map_or(true, |l| l.elapsed() >= PIX_POLL) {
            st.last_poll = Some(Instant::now());
            gift::check_status(ch.gift_id.clone(), t, st.tx.clone(), ctx.clone());
        }
        ctx.request_repaint_after(PIX_POLL);
    }

    let mut open = true;
    let width = match (&st.dialog, st.charge.is_some()) {
        (GiftDialog::Plan, false) => 640.0,
        _ => 384.0,
    };
    let mut open_login = false;
    crate::ui::theme::centered_movable_window("", "golive_gift_dialog", ctx, vec2(width, 420.0))
        .title_bar(false)
        .fixed_size(vec2(width, 0.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            match st.dialog {
                GiftDialog::Claim => claim_ui(ui, &mut st, token.as_deref(), &mut open, &mut open_login),
                GiftDialog::Plan => plan_ui(ui, &mut st, token.as_deref(), &mut open),
            }
        });

    if refresh_account {
        app.refresh_logged_account_and_ws(ctx);
    }
    if open_login {
        // "Criar conta e resgatar" / "Já tenho conta": o modal de conta, com o presente esperando.
        app.show_login_box = true;
    }
    if open && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.gift = Some(st);
    }
}

fn close_x(ui: &mut egui::Ui, rect: Rect, on_band: bool) -> bool {
    let r = Rect::from_center_size(pos2(rect.right() - 24.0, rect.top() + 24.0), Vec2::splat(28.0));
    let resp = ui.interact(r, ui.id().with("gift_close"), Sense::click());
    let p = ui.painter();
    if on_band {
        p.circle_filled(r.center(), 14.0, Color32::from_black_alpha(if resp.hovered() { 90 } else { 50 }));
    } else if resp.hovered() {
        p.circle_filled(r.center(), 14.0, BG_ELEVATED);
    }
    svg_icon::paint(p, "md_close", svg_icon::MD_CLOSE, r.center(), 16.0, if on_band { Color32::WHITE } else { TEXT_SECONDARY });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn claim_ui(ui: &mut egui::Ui, st: &mut GiftState, token: Option<&str>, open: &mut bool, open_login: &mut bool) {
    let top = ui.max_rect();
    let has_band = matches!(st.step, ClaimStep::Ready | ClaimStep::Done(_)) && st.info.is_some();
    match st.step {
        ClaimStep::Entry => {
            egui::Frame::none().inner_margin(egui::Margin::symmetric(24.0, 40.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                gift_circle(ui, TEXT_SECONDARY);
                centered(ui, RichText::new("Resgatar um presente").size(16.0).strong().color(TEXT_PRIMARY));
                centered(ui, RichText::new("Digite o código do presente que você recebeu.").size(14.0).color(TEXT_SECONDARY));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut st.draft)
                        .hint_text("Código do presente")
                        .horizontal_align(Align::Center)
                        .font(egui::FontId::monospace(16.0))
                        .margin(vec2(16.0, 12.0))
                        .desired_width(f32::INFINITY),
                );
                if !r.has_focus() && st.draft.is_empty() {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let typed = gift::normalize_code(&st.draft);
                if (big_button(ui, "Continuar", ZINC_50, ZINC_950, !typed.is_empty()) || enter) && !typed.is_empty() {
                    st.step = ClaimStep::Loading;
                    gift::lookup(typed, st.tx.clone(), ui.ctx().clone());
                }
            });
        }
        ClaimStep::Loading => {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 256.0), Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                ui.add(egui::Spinner::new().size(24.0).color(TEXT_MUTED));
            });
        }
        ClaimStep::Missing => {
            egui::Frame::none().inner_margin(egui::Margin::symmetric(24.0, 40.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                gift_circle(ui, TEXT_MUTED);
                centered(ui, RichText::new("Esse presente não está mais aqui").size(16.0).strong().color(TEXT_PRIMARY));
                centered(
                    ui,
                    RichText::new("O código não existe ou o pagamento ainda não foi confirmado. Se acabaram de te mandar, tente de novo em um minuto.")
                        .size(14.0)
                        .color(TEXT_SECONDARY),
                );
                if st.manual && outline_button(ui, "Tentar outro código") {
                    st.step = ClaimStep::Entry;
                }
                if big_button(ui, "Fechar", ZINC_50, ZINC_950, true) {
                    *open = false;
                }
            });
        }
        ClaimStep::Ready | ClaimStep::Done(_) => {
            let Some(info) = st.info.clone() else {
                return;
            };
            let (a, b, c, btn) = plan_tone(&info.plan_id);
            // PlanBand: h-32, degrade da cor do plano, fitas e o presente num circulo de vidro.
            let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 128.0), Sense::hover());
            let p = ui.painter();
            paint_gradient(p, band, a, b, c);
            p.rect_filled(Rect::from_x_y_ranges(band.left() + band.width() * 0.38..=band.left() + band.width() * 0.38 + 36.0, band.y_range()), 0.0, Color32::from_white_alpha(38));
            p.rect_filled(Rect::from_x_y_ranges(band.x_range(), band.top() + 56.0..=band.top() + 92.0), 0.0, Color32::from_white_alpha(25));
            p.circle_filled(band.center(), 32.0, Color32::from_white_alpha(45));
            svg_icon::paint(p, "md_card_giftcard", svg_icon::MD_CARD_GIFTCARD, band.center(), 32.0, Color32::WHITE);

            egui::Frame::none().inner_margin(egui::Margin { left: 24.0, right: 24.0, top: 20.0, bottom: 24.0 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let done = matches!(st.step, ClaimStep::Done(_));
                centered(
                    ui,
                    RichText::new(if done { "PRESENTE RESGATADO" } else { "VOCÊ RECEBEU UM PRESENTE" })
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                centered(ui, RichText::new(&info.plan_title).size(24.0).strong().color(TEXT_PRIMARY));
                let chip = if info.cosmetic {
                    "Moldura de perfil".to_string()
                } else if info.trial_only {
                    format!("{} dias grátis", info.days)
                } else if info.hours > 0 {
                    format!("{}h de acesso", info.hours)
                } else {
                    format!("{} dias de acesso", info.days)
                };
                ui.vertical_centered(|ui| {
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .rounding(Rounding::same(99.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 4.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(chip).size(13.5).color(TEXT_SECONDARY));
                        });
                });
                if info.test_gift && !done {
                    centered(ui, RichText::new("Um gostinho do plano por 2h. Cada conta só pode resgatar um gift de experimentar.").size(12.0).color(TEXT_MUTED));
                }
                if let Some(ref from) = info.from_name {
                    ui.add_space(10.0);
                    egui::Frame::none()
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(16.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 19.0, crate::ui::participant_row::avatar_color_for(from));
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    from.chars().next().unwrap_or('?').to_uppercase().to_string(),
                                    egui::FontId::proportional(15.0),
                                    Color32::WHITE,
                                );
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.label(RichText::new("DE").size(11.0).color(TEXT_MUTED));
                                    ui.label(RichText::new(from).size(14.0).strong().color(TEXT_PRIMARY));
                                });
                            });
                        });
                }
                ui.add_space(14.0);
                let taken = info.status == "delivered" && !done;
                if let ClaimStep::Done(until) = st.step {
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 16.0, EMERALD_HOVER);
                        svg_icon::paint(ui.painter(), "md_check", svg_icon::MD_CHECK, r.center(), 22.0, BG_SURFACE);
                    });
                    let msg = if info.cosmetic {
                        "A moldura já está no seu perfil. Dá para trocar quando quiser, na foto de perfil.".to_string()
                    } else if until > 0 {
                        format!("Está tudo seu até {}. Aproveite.", period_end_label(until))
                    } else {
                        "Está tudo seu. Aproveite.".to_string()
                    };
                    centered(ui, RichText::new(msg).size(14.0).color(TEXT_SECONDARY));
                    ui.add_space(6.0);
                    if big_button(ui, "Começar a usar", ZINC_50, ZINC_950, true) {
                        *open = false;
                    }
                } else if taken {
                    centered(ui, RichText::new("Esse presente já foi resgatado.").size(14.0).color(TEXT_SECONDARY));
                    if outline_button(ui, "Fechar") {
                        *open = false;
                    }
                } else if token.is_none() {
                    if big_button(ui, "Criar conta e resgatar", btn, Color32::WHITE, true) {
                        *open_login = true;
                    }
                    if quiet_button(ui, "Já tenho conta") {
                        *open_login = true;
                    }
                } else {
                    let label = if st.busy {
                        "Resgatando…"
                    } else if info.trial_only {
                        "Cadastrar cartão e começar"
                    } else {
                        "Resgatar presente"
                    };
                    if big_button(ui, label, btn, Color32::WHITE, !st.busy) {
                        if let Some(t) = token {
                            st.busy = true;
                            st.error = None;
                            gift::redeem(info.code.clone(), t.to_string(), st.tx.clone(), ui.ctx().clone());
                        }
                    }
                    if quiet_button(ui, "Recusar") {
                        *open = false;
                    }
                }
                if let Some(ref e) = st.error {
                    let msg = match st.reason.as_str() {
                        "not_allowed" => "Esse presente não pode ser resgatado por esta conta.",
                        "test_used" => "Esta conta já resgatou um gift de experimentar.",
                        "owned" => "Você já tem essa moldura. O presente continua valendo para outra pessoa.",
                        "has_plan" => "Você já tem um plano ativo. O período grátis é só para quem não tem plano.",
                        "higher_plan" => "Você já tem um plano maior que esse, então ele não te daria nada de novo.",
                        _ => e.as_str(),
                    };
                    centered(ui, RichText::new(msg).size(13.5).color(Color32::from_rgb(248, 113, 113)));
                    if st.reason == "card_subscription" {
                        centered(ui, RichText::new("Cancele a assinatura no cartão e volte aqui — o presente continua valendo.").size(12.0).color(TEXT_MUTED));
                    }
                }
                if !info.plan_description.is_empty() && !done {
                    ui.add_space(8.0);
                    centered(ui, RichText::new(&info.plan_description).size(12.0).color(TEXT_MUTED));
                }
            });
        }
    }
    if close_x(ui, top, has_band) {
        *open = false;
    }
}

fn period_end_label(ms: u64) -> String {
    const MESES: [&str; 12] = [
        "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro",
    ];
    // Data civil (UTC) a partir de dias desde 1970 (algoritmo de Howard Hinnant).
    let days = (ms / 86_400_000) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{:02} de {} de {}", d, MESES[(m - 1) as usize], y)
}

fn segmented(ui: &mut egui::Ui, items: &[&str], selected: usize, enabled: bool, full: bool) -> Option<usize> {
    let mut out = None;
    egui::Frame::none().fill(BG_ELEVATED).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = if full { (ui.available_width() - 4.0 * (items.len() as f32 - 1.0)) / items.len() as f32 } else { 0.0 };
            for (i, it) in items.iter().enumerate() {
                let sel = i == selected;
                let b = egui::Button::new(RichText::new(*it).size(13.5).color(if sel { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .fill(if sel { BORDER_SUBTLE } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(vec2(w, 32.0));
                if ui.add_enabled(enabled, b).clicked() {
                    out = Some(i);
                }
            }
        });
    });
    out
}

fn step_title(ui: &mut egui::Ui, n: u32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 11.0, EMERALD);
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(12.0), Color32::WHITE);
        ui.label(RichText::new(text).size(14.0).strong().color(TEXT_PRIMARY));
    });
}

fn plan_ui(ui: &mut egui::Ui, st: &mut GiftState, token: Option<&str>, open: &mut bool) {
    let Some(token) = token else {
        *open = false;
        return;
    };
    let ctx = ui.ctx().clone();
    let plan = st.plan_id.as_ref().and_then(|id| st.plans.iter().find(|p| &p.id == id)).cloned();

    if let Some(ch) = st.charge.clone() {
        pix_step(ui, st, &ch, plan.as_ref());
        return;
    }

    // Cabecalho: faixa verde suave, presente num quadrado esmeralda, titulo e fechar.
    let top = ui.max_rect();
    egui::Frame::none()
        .fill(Color32::from_rgb(9, 32, 27))
        .inner_margin(egui::Margin { left: 24.0, right: 24.0, top: 24.0, bottom: 20.0 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                ui.painter().rect_filled(r, Rounding::same(16.0), Color32::from_rgb(16, 185, 129));
                svg_icon::paint(ui.painter(), "md_card_giftcard", svg_icon::MD_CARD_GIFTCARD, r.center(), 24.0, Color32::WHITE);
                ui.label(RichText::new("Presentear um plano").size(20.0).strong().color(TEXT_PRIMARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(34.0);
                    if ui
                        .add(egui::Button::new(RichText::new("Abrir página completa").size(12.0).color(TEXT_SECONDARY)).frame(false))
                        .clicked()
                    {
                        crate::ui::external_link::request("https://golive.nemtudo.me/pro");
                    }
                });
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Você paga uma vez e a pessoa recebe os dias na hora.").size(14.0).color(TEXT_SECONDARY));
        });
    if close_x(ui, top, false) {
        *open = false;
    }
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0_f32, BORDER_SUBTLE));

    egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() * 0.85 - 140.0).show(ui, |ui| {
        egui::Frame::none().inner_margin(egui::Margin::symmetric(24.0, 20.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            // 1. Para quem
            step_title(ui, 1, "Para quem");
            if let Some(i) = segmented(ui, &["Gerar um link", "Escolher alguém"], if st.link_mode { 0 } else { 1 }, true, true) {
                st.link_mode = i == 0;
            }
            if st.link_mode {
                ui.label(RichText::new("Você recebe um link para mandar por onde quiser. Quem abrir resgata na hora.").size(14.0).color(TEXT_SECONDARY));
            } else if let Some(r) = st.recipient.clone() {
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 13))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(16, 185, 129, 100)))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new(&r.display_name).size(14.0).strong().color(TEXT_PRIMARY));
                                ui.label(RichText::new(format!("@{}", r.username)).size(12.0).color(TEXT_SECONDARY));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Trocar").clicked() {
                                    st.recipient = None;
                                }
                            });
                        });
                    });
            } else {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut st.query)
                        .hint_text("Procurar por nome de usuário")
                        .margin(vec2(12.0, 10.0))
                        .desired_width(f32::INFINITY),
                );
                let q = st.query.trim().to_string();
                // Procura ao parar de digitar (Enter ou ao sair do campo), sem timer.
                if q.len() >= 2 && q != st.searched && (r.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    st.searched = q.clone();
                    gift::search_people(q.clone(), token.to_string(), st.tx.clone(), ctx.clone());
                }
                if st.people.is_empty() || q.len() < 2 {
                    ui.label(
                        RichText::new(if q.len() >= 2 && st.searched == q {
                            "Ninguém encontrado com esse nome."
                        } else {
                            "Procure pelo nome de usuário de quem vai receber."
                        })
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    );
                } else {
                    for h in st.people.clone() {
                        let resp = egui::Frame::none()
                            .fill(BG_ELEVATED)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&h.display_name).size(13.5).color(TEXT_PRIMARY));
                                ui.label(RichText::new(format!("@{}", h.username)).size(11.5).color(TEXT_SECONDARY));
                            })
                            .response
                            .interact(Sense::click());
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            st.recipient = Some(h);
                        }
                    }
                }
            }

            // 2. Qual plano
            if !st.plans_loaded {
                ui.add(egui::Spinner::new().size(20.0).color(TEXT_MUTED));
            } else if !st.plans.is_empty() {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    step_title(ui, 2, "Qual plano");
                    if let Some(ref p) = plan {
                        if p.cycles.len() > 1 {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let labels: Vec<String> = p.cycles.iter().map(|c| format!("{} dias", c.period_days)).collect();
                                let refs: Vec<&str> = labels.iter().rev().map(String::as_str).collect();
                                let n = p.cycles.len();
                                let sel = p.cycles.iter().position(|c| c.cycle == st.cycle).unwrap_or(0);
                                if let Some(i) = segmented(ui, &refs, n - 1 - sel, true, false) {
                                    st.cycle = p.cycles[n - 1 - i].cycle.clone();
                                }
                            });
                        }
                    }
                });
                if st.plans.len() > 1 {
                    let plans = st.plans.clone();
                    ui.columns(plans.len().min(3), |cols| {
                        for (i, pl) in plans.iter().take(3).enumerate() {
                            let ui = &mut cols[i];
                            let chosen = st.plan_id.as_deref() == Some(pl.id.as_str());
                            let (_, _, _, tone) = plan_tone(&pl.id);
                            let price = pl
                                .cycles
                                .iter()
                                .find(|c| c.cycle == st.cycle)
                                .map(|c| c.price_label.clone())
                                .unwrap_or_else(|| pl.price_label.clone());
                            let resp = egui::Frame::none()
                                .fill(if chosen { tone.gamma_multiply(0.12) } else { BG_SURFACE })
                                .stroke(Stroke::new(2.0_f32, if chosen { tone } else { BORDER_SUBTLE }))
                                .rounding(Rounding::same(16.0))
                                .inner_margin(egui::Margin::symmetric(16.0, 16.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                                    crate::ui::icons::paint_verified_seal(
                                        ui.painter(),
                                        r.center(),
                                        12.0,
                                        match crate::net::pro::plan_tier_of(&pl.id) {
                                            "pro_ultra" => crate::net::protocol::VerifiedTone::Ruby,
                                            "premium_max" => crate::net::protocol::VerifiedTone::Gold,
                                            _ => crate::net::protocol::VerifiedTone::Blue,
                                        },
                                    );
                                    let title = pl.title.trim_start_matches("Go Live ").trim_start_matches("GoLive ");
                                    ui.label(RichText::new(title).size(14.0).strong().color(TEXT_PRIMARY));
                                    ui.label(RichText::new(price).size(18.0).strong().color(TEXT_PRIMARY));
                                })
                                .response
                                .interact(Sense::click());
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                st.plan_id = Some(pl.id.clone());
                            }
                        }
                    });
                }
                if st.needs_email {
                    ui.label(RichText::new("E-mail para o pagamento").size(14.0).color(TEXT_PRIMARY));
                    ui.add(egui::TextEdit::singleline(&mut st.email).hint_text("voce@exemplo.com").margin(vec2(12.0, 10.0)).desired_width(f32::INFINITY));
                    ui.label(RichText::new("Usado só para a cobrança. Não é salvo na sua conta.").size(12.0).color(TEXT_SECONDARY));
                }
                if st.needs_tax {
                    ui.label(RichText::new("CPF ou CNPJ do pagamento").size(14.0).color(TEXT_PRIMARY));
                    ui.add(egui::TextEdit::singleline(&mut st.tax_id).hint_text("000.000.000-00").margin(vec2(12.0, 10.0)).desired_width(f32::INFINITY));
                    ui.label(RichText::new("Exigido pelo provedor para gerar o Pix. Não é salvo na sua conta.").size(12.0).color(TEXT_SECONDARY));
                }
            }

            // Resumo + botao Pix
            if let Some(ref p) = plan {
                let cyc = p.cycles.iter().find(|c| c.cycle == st.cycle);
                let days = cyc.map(|c| c.period_days).filter(|d| *d > 0).unwrap_or(30);
                let price = cyc.map(|c| c.price_label.clone()).unwrap_or_else(|| p.price_label.clone());
                ui.add_space(12.0);
                egui::Frame::none()
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(16.0))
                    .inner_margin(egui::Margin::same(16.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let who = st.recipient.as_ref().filter(|_| !st.link_mode).map(|r| r.display_name.clone()).unwrap_or_else(|| "Quem resgatar".into());
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{who} recebe {days} dias de {}. Não renova sozinho e nada é cobrado de novo.", p.title))
                                    .size(14.0)
                                    .color(TEXT_SECONDARY),
                            )
                            .wrap(),
                        );
                        ui.add_space(6.0);
                        let ready = p.available
                            && (st.link_mode || st.recipient.is_some())
                            && (!st.needs_email || !st.email.trim().is_empty())
                            && (!st.needs_tax || !st.tax_id.trim().is_empty());
                        let label = if st.busy { "Gerando…".to_string() } else { format!("Presentear por {price}") };
                        if big_button(ui, &label, PIX, Color32::WHITE, ready && !st.busy) {
                            st.busy = true;
                            st.error = None;
                            gift::start_pix(
                                if st.link_mode { None } else { st.recipient.as_ref().map(|r| r.id.clone()) },
                                p.id.clone(),
                                st.cycle.clone(),
                                Some(st.email.clone()),
                                Some(st.tax_id.clone()),
                                token.to_string(),
                                st.tx.clone(),
                                ctx.clone(),
                            );
                        }
                        if !p.available {
                            ui.label(RichText::new("Esse plano está indisponível no momento.").size(12.0).color(TEXT_SECONDARY));
                        }
                    });
            }
            if let Some(ref e) = st.error {
                ui.label(RichText::new(e).size(14.0).color(Color32::from_rgb(248, 113, 113)));
            }

            // Presentes que ainda nao foram resgatados
            if !st.mine.is_empty() {
                ui.add_space(8.0);
                ui.separator();
                ui.label(
                    RichText::new(format!("Presentes que ainda não foram resgatados ({})", st.mine.len()))
                        .size(14.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                for g in st.mine.clone() {
                    code_row(ui, &mut st.copied, &g.code, Some(&format!("{} · {} dias", g.plan_title, g.days)));
                }
            }
        });
    });
}

fn pix_step(ui: &mut egui::Ui, st: &mut GiftState, ch: &GiftCharge, plan: Option<&PremiumPlan>) {
    let top = ui.max_rect();
    egui::Frame::none().inner_margin(egui::Margin::symmetric(24.0, 24.0)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        if st.settled {
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 22.0, EMERALD_HOVER);
                svg_icon::paint(ui.painter(), "md_check", svg_icon::MD_CHECK, r.center(), 28.0, BG_SURFACE);
            });
            centered(ui, RichText::new("Presente pago").size(18.0).strong().color(TEXT_PRIMARY));
            let msg = match (&st.recipient, st.link_mode) {
                (Some(r), false) => format!("Presente entregue! {} já está com o {}.", r.display_name, plan.map(|p| p.title.as_str()).unwrap_or("plano")),
                _ => "Pagamento confirmado. Agora é só mandar o link para quem vai ganhar.".to_string(),
            };
            centered(ui, RichText::new(msg).size(14.0).color(TEXT_SECONDARY));
            if let Some(ref code) = ch.code {
                code_row(ui, &mut st.copied, code, None);
            }
            if big_button(ui, "Fechar", ZINC_50, ZINC_950, true) {
                st.charge = None;
                st.qr = None;
            }
        } else {
            centered(ui, RichText::new("Pagamento via Pix").size(18.0).strong().color(TEXT_PRIMARY));
            if let Some(ref tex) = st.qr {
                ui.vertical_centered(|ui| {
                    egui::Frame::none().fill(Color32::WHITE).rounding(Rounding::same(12.0)).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                        ui.image((tex.id(), vec2(208.0, 208.0)));
                    });
                });
            } else if let Some(ref qr_url) = ch.qr_code_image_url {
                ui.label(RichText::new(format!("QR Code disponível em: {qr_url}")).size(11.5).color(TEXT_MUTED));
            }
            centered(ui, RichText::new("Escaneie no app do seu banco").size(13.0).color(TEXT_SECONDARY));
            if let Some(ref code) = ch.qr_code {
                let was = st.copied.as_ref().is_some_and(|(c, t)| c == code && t.elapsed() < Duration::from_secs(2));
                if big_button(ui, if was { "Código copiado!" } else { "Copiar código Pix" }, PIX, Color32::WHITE, true) {
                    ui.ctx().copy_text(code.clone());
                    st.copied = Some((code.clone(), Instant::now()));
                }
                if quiet_button(ui, if st.show_code { "Ocultar código" } else { "Ver código" }) {
                    st.show_code = !st.show_code;
                }
                if st.show_code {
                    let mut c = code.clone();
                    ui.add(egui::TextEdit::multiline(&mut c).font(egui::FontId::monospace(11.0)).desired_rows(3).desired_width(f32::INFINITY));
                }
            }
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(TEXT_MUTED));
                ui.label(RichText::new("Aguardando o pagamento…").size(13.0).color(TEXT_SECONDARY));
            });
            ui.label(RichText::new("Libera sozinho assim que o pagamento cair — pode deixar esta janela aberta.").size(12.0).color(TEXT_MUTED));
        }
    });
    if close_x(ui, top, false) {
        st.charge = None;
        st.qr = None;
    }
}

pub fn render_gift_notifier(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let Some(toast) = app.gift_toast.as_ref() else {
        return;
    };
    if toast.created_at.elapsed() >= Duration::from_secs(12) {
        app.gift_toast = None;
        return;
    }
    ctx.request_repaint_after(Duration::from_secs(1));

    let msg = toast.message.clone();
    let is_received = toast.is_received;
    let mut open_pro = false;
    let mut dismiss = false;

    egui::Area::new(egui::Id::new("golive_gift_notifier_toast"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_TOP, vec2(-16.0, 62.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.5_f32, if is_received { EMERALD } else { BORDER_SUBTLE }))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.set_max_width(320.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if is_received {
                                    "Presente recebido!"
                                } else {
                                    "Presente resgatado!"
                                })
                                .size(13.0)
                                .strong()
                                .color(if is_received { EMERALD_BRIGHT } else { TEXT_PRIMARY }),
                            );
                            ui.label(RichText::new(msg).size(12.0).color(TEXT_SECONDARY));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.small_button("Ver meu plano").clicked() {
                                    open_pro = true;
                                }
                                if ui.small_button("Fechar").clicked() {
                                    dismiss = true;
                                }
                            });
                        });
                    });
                });
        });

    if open_pro {
        app.gift_toast = None;
        app.open_pro_page(ctx);
    } else if dismiss {
        app.gift_toast = None;
    }
}
