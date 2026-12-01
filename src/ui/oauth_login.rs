//! Login social do Core (Google, Discord, Apple): copia do `OAuthButtons.tsx` e do
//! `CompleteOAuthSignupForm.tsx` do site, no modal de conta (Entrar e Criar conta).
//!
//! Fluxo igual ao app Electron do site: o login acontece no navegador do sistema (os provedores
//! recusam navegador embutido) e volta por `golive-lite://oauth#...` (ver `win_tray.rs` e
//! `net/auth.rs`). O estado so existe com o modal aberto ou enquanto espera o navegador; nada
//! roda no fundo — a resposta chega por mensagem do Windows.

use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::{AuthTaskResult, GoLiveLiteApp};
use crate::net::auth::{
    fetch_me, fetch_oauth_providers, new_oauth_nonce, oauth_complete_signup, oauth_error_message,
    oauth_link_existing, oauth_start_url, parse_oauth_deep_link, OAuthOutcome,
};
use crate::config::signaling_ws_url;
use crate::ui::svg_icon;
use crate::ui::theme::{TEXT_MUTED, TEXT_PRIMARY};

/// Mesmo prazo do app Electron (`OAUTH_TIMEOUT_MS`): depois disso o retorno e ignorado.
const OAUTH_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const ZINC_50: Color32 = Color32::from_rgb(250, 250, 250);
const ZINC_300: Color32 = Color32::from_rgb(212, 212, 216);
const ZINC_400: Color32 = Color32::from_rgb(161, 161, 170);
const ZINC_700: Color32 = Color32::from_rgb(58, 66, 78);
const ZINC_800: Color32 = Color32::from_rgb(42, 49, 60);
const ZINC_900: Color32 = Color32::from_rgb(28, 34, 43);
const RED_400: Color32 = Color32::from_rgb(248, 113, 113);

/// Passo "Quase lá" (primeiro login com o provedor) ou "Entrar na conta que você já tem".
pub struct OAuthTicket {
    pub ticket: String,
    pub provider: String,
    pub display_name: String,
    pub username: String,
    pub claiming: bool,
    pub claim_user: String,
    pub claim_pass: String,
    pub error: Option<String>,
    pub in_flight: bool,
}

pub struct OAuthState {
    /// `None` enquanto a lista da API nao chegou (todos os botoes ficam clicaveis, como no site).
    pub providers: Option<Vec<(String, String)>>,
    pub apple_on: bool,
    requested: bool,
    /// (nonce, provedor, quando abriu o navegador).
    pending: Option<(String, String, Instant)>,
    pub error: Option<String>,
    pub ticket: Option<OAuthTicket>,
    /// Token recebido, buscando a conta (`/auth/me`).
    pub finishing: bool,
}

impl OAuthState {
    fn new() -> Self {
        Self {
            providers: None,
            apple_on: false,
            requested: false,
            pending: None,
            error: None,
            ticket: None,
            finishing: false,
        }
    }

    fn pending_provider(&self) -> Option<&str> {
        self.pending
            .as_ref()
            .filter(|(_, _, at)| at.elapsed() < OAUTH_TIMEOUT)
            .map(|(_, p, _)| p.as_str())
    }

    /// Pode ser descartado ao fechar o modal (nao esta esperando o navegador nem num passo).
    pub fn idle(&self) -> bool {
        self.pending_provider().is_none() && self.ticket.is_none() && !self.finishing
    }
}

fn provider_label(id: &str) -> &'static str {
    match id {
        "discord" => "Discord",
        "google" => "Google",
        _ => "Apple",
    }
}

/// Cria o estado ao abrir o modal de conta e pede a lista de provedores uma vez.
pub fn ensure(app: &mut GoLiveLiteApp) {
    let st = app.oauth.get_or_insert_with(|| Box::new(OAuthState::new()));
    if st.requested {
        return;
    }
    st.requested = true;
    let atx = app.auth_tx.clone();
    let ctx = app.egui_ctx.clone();
    let ws = signaling_ws_url();
    let _ = std::thread::Builder::new().name("golive-oauth-providers".into()).spawn(move || {
        let (list, apple) = fetch_oauth_providers(&ws);
        let _ = atx.send(AuthTaskResult::OAuthProviders(list, apple));
        ctx.request_repaint();
    });
}

/// Fechou o modal: some o estado, a nao ser que um login ainda esteja a caminho.
pub fn on_modal_closed(app: &mut GoLiveLiteApp) {
    if app.oauth.as_ref().is_some_and(|o| o.idle()) {
        app.oauth = None;
    }
}

/// Uma vez por quadro: o retorno `golive-lite://oauth#...` chegou?
pub fn tick(app: &mut GoLiveLiteApp) {
    let Some(url) = crate::win_tray::take_deep_link() else {
        return;
    };
    let Some((nonce, outcome)) = parse_oauth_deep_link(&url) else {
        return;
    };
    let Some(st) = app.oauth.as_mut() else {
        return;
    };
    // So o login que este app abriu (e dentro do prazo) e aceito.
    let matches = st
        .pending
        .as_ref()
        .is_some_and(|(n, _, at)| *n == nonce && at.elapsed() < OAUTH_TIMEOUT);
    if !matches {
        return;
    }
    st.pending = None;
    match outcome {
        OAuthOutcome::Token(tok) => {
            st.finishing = true;
            st.error = None;
            let atx = app.auth_tx.clone();
            let ctx = app.egui_ctx.clone();
            let ws = signaling_ws_url();
            let _ = std::thread::Builder::new().name("golive-oauth-me".into()).spawn(move || {
                let res = match fetch_me(&ws, &tok) {
                    Ok(acc) => AuthTaskResult::LoginOk(tok, acc),
                    Err(_) => AuthTaskResult::LoginErr(oauth_error_message("account_gone").to_string()),
                };
                let _ = atx.send(res);
                ctx.request_repaint();
            });
        }
        OAuthOutcome::Ticket { ticket, provider, username, display_name } => {
            st.error = None;
            st.ticket = Some(OAuthTicket {
                ticket,
                provider,
                claim_user: username.clone(),
                username,
                display_name,
                claiming: false,
                claim_pass: String::new(),
                error: None,
                in_flight: false,
            });
            app.show_login_box = true;
        }
        OAuthOutcome::Error(code) => {
            // Cancelar no navegador nao precisa de mensagem: a pessoa sabe o que fez.
            st.error = (code != "cancelled").then(|| oauth_error_message(&code).to_string());
        }
    }
    app.egui_ctx.request_repaint();
}

fn start_login(app: &mut GoLiveLiteApp, provider: &str) {
    let Some(st) = app.oauth.as_mut() else {
        return;
    };
    st.error = None;
    if !crate::win_tray::ensure_protocol_registered() {
        st.error = Some(oauth_error_message("unknown").to_string());
        return;
    }
    let nonce = new_oauth_nonce();
    let url = oauth_start_url(&signaling_ws_url(), provider, &nonce);
    if crate::net::protocol::open_external_url(&url).is_err() {
        st.error = Some(oauth_error_message("provider_failed").to_string());
        return;
    }
    st.pending = Some((nonce, provider.to_string(), Instant::now()));
}

fn paint_provider_icon(p: &egui::Painter, id: &str, c: egui::Pos2) {
    match id {
        "discord" => crate::ui::icons::paint_discord(p, c, 20.0, crate::ui::theme::DISCORD_BLURPLE),
        "google" => {
            // FcGoogle (viewBox 48): as quatro cores do "G".
            for (key, path, col) in [
                ("fc_google_y", GOOGLE_Y, Color32::from_rgb(0xFF, 0xC1, 0x07)),
                ("fc_google_r", GOOGLE_R, Color32::from_rgb(0xFF, 0x3D, 0x00)),
                ("fc_google_g", GOOGLE_G, Color32::from_rgb(0x4C, 0xAF, 0x50)),
                ("fc_google_b", GOOGLE_B, Color32::from_rgb(0x19, 0x76, 0xD2)),
            ] {
                svg_icon::paint_vb(p, key, &[path], (48.0, 48.0), c, 20.0, col);
            }
        }
        _ => svg_icon::paint_vb(p, "fa_apple", &[APPLE], (384.0, 512.0), c, 20.0, ZINC_50),
    }
}

/// Os botoes "Continuar com ..." + o divisor "OU" embaixo (`dividerPosition="below"`).
pub fn render_buttons(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) {
    ensure(app);
    let Some(st) = app.oauth.as_ref() else {
        return;
    };
    // Mesma ordem do site fora de aparelhos Apple: Discord, Google e Apple por ultimo.
    let mut shown: Vec<(&'static str, bool)> = Vec::new();
    for id in ["discord", "google", "apple"] {
        let offered = st.providers.as_ref().map(|l| l.iter().any(|(p, _)| p == id));
        if id == "apple" && !(st.apple_on && offered == Some(true)) {
            continue;
        }
        shown.push((id, offered == Some(false)));
    }
    let pending = st.pending_provider().map(str::to_string);
    let busy = pending.is_some() || st.finishing;
    let error = st.error.clone();
    let mut clicked: Option<&'static str> = None;

    for (id, unavailable) in shown {
        let label = provider_label(id);
        let enabled = !busy && !unavailable;
        let (r, resp) = ui.allocate_exact_size(
            vec2(ui.available_width(), 44.0),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        let fade = if enabled { 1.0 } else { 0.5 };
        // `h-11 rounded-lg border border-zinc-700 bg-zinc-900 hover:bg-zinc-800`
        let fill = if enabled && resp.hovered() { ZINC_800 } else { ZINC_900 };
        ui.painter().rect(r, Rounding::same(8.0), fill.gamma_multiply(fade), Stroke::new(1.0_f32, ZINC_700.gamma_multiply(fade)));
        let text = if pending.as_deref() == Some(id) {
            "Abrindo...".to_string()
        } else {
            format!("Continuar com {label}")
        };
        let g = ui.fonts(|f| f.layout_no_wrap(text, FontId::proportional(16.0), ZINC_300));
        let total = 20.0 + 10.0 + g.size().x;
        let x0 = r.center().x - total / 2.0;
        let painter = ui.painter().clone();
        paint_provider_icon(&painter, id, pos2(x0 + 10.0, r.center().y));
        ui.painter().galley(pos2(x0 + 30.0, r.center().y - g.size().y / 2.0), g, ZINC_300.gamma_multiply(fade));
        let resp = if unavailable {
            resp.on_hover_text(format!("Não é possível entrar com {label} no momento"))
        } else {
            resp
        };
        if enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicked = Some(id);
        }
        ui.add_space(12.0);
    }
    if let Some(e) = error {
        ui.label(RichText::new(e).size(14.0).color(Color32::from_rgb(239, 68, 68)));
        ui.add_space(12.0);
    }
    // Divisor: `h-px flex-1 bg-zinc-800` + "OU" `text-xs uppercase tracking-wide text-zinc-500`.
    let (dr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let g = ui.fonts(|f| f.layout_no_wrap("OU".into(), FontId::proportional(12.0), TEXT_MUTED));
    let gap = g.size().x / 2.0 + 12.0;
    let p = ui.painter();
    p.hline(dr.left()..=dr.center().x - gap, dr.center().y, Stroke::new(1.0_f32, ZINC_800));
    p.hline(dr.center().x + gap..=dr.right(), dr.center().y, Stroke::new(1.0_f32, ZINC_800));
    p.galley(pos2(dr.center().x - g.size().x / 2.0, dr.center().y - g.size().y / 2.0), g, TEXT_MUTED);
    ui.add_space(16.0);

    if let Some(id) = clicked {
        start_login(app, id);
    }
}

/// Campo `h-11 rounded-lg` com rotulo `text-sm font-medium text-zinc-300` (como o modal de conta).
fn field(ui: &mut egui::Ui, label: &str, text: &mut String, id: &str, password: bool, at_prefix: bool, invalid: bool) -> egui::Response {
    ui.label(RichText::new(label).size(14.0).strong().color(ZINC_300));
    ui.add_space(6.0);
    let rect = ui.allocate_space(Vec2::new(ui.available_width(), 44.0)).1;
    let focused = ui.memory(|m| m.has_focus(egui::Id::new(id)));
    let border = if invalid {
        Color32::from_rgb(153, 27, 27)
    } else if focused {
        Color32::from_rgb(113, 113, 122)
    } else {
        ZINC_700
    };
    ui.painter().rect(rect, Rounding::same(8.0), ZINC_900, Stroke::new(1.0_f32, border));
    let left = if at_prefix {
        ui.painter().text(pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, "@", FontId::proportional(16.0), ZINC_400);
        32.0
    } else {
        14.0
    };
    let edit = Rect::from_min_max(pos2(rect.left() + left, rect.top() + 4.0), pos2(rect.right() - 14.0, rect.bottom() - 4.0));
    let resp = ui.put(
        edit,
        egui::TextEdit::singleline(text)
            .id(egui::Id::new(id))
            .frame(false)
            .password(password)
            .char_limit(if at_prefix || id.ends_with("user") { 20 } else { 64 })
            .font(FontId::proportional(16.0))
            .text_color(ZINC_50)
            .vertical_align(egui::Align::Center),
    );
    ui.add_space(16.0);
    resp
}

fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), if enabled { Sense::click() } else { Sense::hover() });
    let fill = if !enabled {
        ZINC_50.gamma_multiply(0.5)
    } else if resp.hovered() {
        Color32::from_rgb(228, 228, 231)
    } else {
        ZINC_50
    };
    ui.painter().rect_filled(r, Rounding::same(8.0), fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(16.0), Color32::from_rgb(9, 9, 11));
    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn text_link(ui: &mut egui::Ui, text: &str) -> bool {
    ui.vertical_centered(|ui| {
        ui.add(egui::Label::new(RichText::new(text).size(14.0).color(TEXT_MUTED)).sense(Sense::click()))
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
    })
    .inner
}

fn valid_username(u: &str) -> bool {
    (3..=20).contains(&u.chars().count()) && u.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// O passo depois do provedor (`CompleteOAuthSignupForm`). `true` = a pessoa cancelou.
pub fn render_ticket_step(app: &mut GoLiveLiteApp, ui: &mut egui::Ui) -> bool {
    let atx = app.auth_tx.clone();
    let ctx = app.egui_ctx.clone();
    let Some(t) = app.oauth.as_mut().and_then(|o| o.ticket.as_mut()) else {
        return false;
    };
    let provider = provider_label(&t.provider);
    let mut cancel = false;
    let mut submit_signup = false;
    let mut submit_claim = false;

    if t.claiming {
        ui.label(RichText::new("Entrar na conta que você já tem").size(18.0).strong().color(ZINC_50));
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "Confirme sua senha e o {provider} fica conectado a ela — da próxima vez, o botão entra direto."
                ))
                .size(14.0)
                .color(TEXT_MUTED),
            )
            .wrap(),
        );
        ui.add_space(16.0);
        field(ui, "Usuário", &mut t.claim_user, "oauth_claim_user", false, false, false);
        let pw = field(ui, "Senha", &mut t.claim_pass, "oauth_claim_pass", true, false, t.error.is_some());
        if let Some(ref e) = t.error {
            ui.add_space(-10.0);
            ui.label(RichText::new(e).size(14.0).color(RED_400));
            ui.add_space(10.0);
        }
        let can = !t.in_flight && !t.claim_user.trim().is_empty() && !t.claim_pass.is_empty();
        let enter = pw.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if primary_button(ui, if t.in_flight { "Entrando..." } else { "Entrar e conectar" }, can) || (enter && can) {
            submit_claim = true;
        }
        ui.add_space(12.0);
        if text_link(ui, "Voltar") {
            t.claiming = false;
            t.error = None;
        }
    } else {
        ui.label(RichText::new("Quase lá").size(18.0).strong().color(ZINC_50));
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(format!("Conectado com {provider}. Escolha como você vai aparecer no Go Live."))
                    .size(14.0)
                    .color(TEXT_MUTED),
            )
            .wrap(),
        );
        ui.add_space(16.0);
        field(ui, "Nome de exibição", &mut t.display_name, "oauth_display_name", false, false, false);
        let u = field(ui, "Usuário", &mut t.username, "oauth_username", false, true, t.error.is_some());
        if u.changed() {
            t.username = t.username.trim_start_matches('@').to_string();
            t.error = None;
        }
        if let Some(ref e) = t.error {
            ui.add_space(-10.0);
            ui.label(RichText::new(e).size(14.0).color(RED_400));
            ui.add_space(10.0);
        }
        let can = !t.in_flight && !t.username.trim().is_empty() && !t.display_name.trim().is_empty();
        let enter = u.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if primary_button(ui, if t.in_flight { "Criando..." } else { "Criar conta" }, can) || (enter && can) {
            submit_signup = true;
        }
        ui.add_space(16.0);
        // "Já tem conta no GoLive? Entrar nela" (`AuthSwitch`)
        ui.vertical_centered(|ui| {
            ui.horizontal(|ui| {
                let w = ui.fonts(|f| {
                    f.layout_no_wrap("Já tem conta no GoLive? Entrar nela".into(), FontId::proportional(14.0), TEXT_MUTED).size().x
                });
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new("Já tem conta no GoLive?").size(14.0).color(TEXT_MUTED));
                if ui
                    .add(egui::Label::new(RichText::new("Entrar nela").size(14.0).strong().color(TEXT_PRIMARY)).sense(Sense::click()))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    t.claiming = true;
                    if !t.username.trim().is_empty() {
                        t.claim_user = t.username.trim().to_string();
                    }
                    t.error = None;
                }
            });
        });
        ui.add_space(12.0);
        if text_link(ui, "Cancelar") {
            cancel = true;
        }
    }

    if submit_signup {
        let user = t.username.trim().to_string();
        let display = t.display_name.trim().to_string();
        if !valid_username(&user) {
            t.error = Some("Usuário deve ter 3 a 20 letras, números ou _.".into());
        } else if display.is_empty() {
            t.error = Some("Escolha um nome de exibição.".into());
        } else {
            t.in_flight = true;
            t.error = None;
            let ticket = t.ticket.clone();
            spawn_step(atx, ctx, move |ws| oauth_complete_signup(ws, &ticket, &user, &display));
        }
    } else if submit_claim {
        t.in_flight = true;
        t.error = None;
        let (ticket, user, pass) = (t.ticket.clone(), t.claim_user.trim().to_string(), t.claim_pass.clone());
        spawn_step(atx, ctx, move |ws| oauth_link_existing(ws, &ticket, &user, &pass));
    }
    if cancel {
        if let Some(o) = app.oauth.as_mut() {
            o.ticket = None;
        }
    }
    cancel
}

fn spawn_step(
    atx: tokio::sync::mpsc::UnboundedSender<AuthTaskResult>,
    ctx: egui::Context,
    job: impl FnOnce(&str) -> Result<(String, crate::net::auth::AccountInfo), String> + Send + 'static,
) {
    let _ = std::thread::Builder::new().name("golive-oauth-step".into()).spawn(move || {
        let ws = signaling_ws_url();
        let res = match job(&ws) {
            Ok((tok, acc)) => AuthTaskResult::LoginOk(tok, acc),
            Err(e) => AuthTaskResult::OAuthStepErr(e),
        };
        let _ = atx.send(res);
        ctx.request_repaint();
    });
}


// react-icons: FcGoogle (viewBox 48) e FaApple (viewBox 384x512).
const GOOGLE_Y: &str = "M43.611 20.083H42V20H24v8h11.303c-1.649 4.657-6.08 8-11.303 8c-6.627 0-12-5.373-12-12c0-6.627 5.373-12 12-12c3.059 0 5.842 1.154 7.961 3.039l5.657-5.657C34.046 6.053 29.268 4 24 4C12.955 4 4 12.955 4 24c0 11.045 8.955 20 20 20c11.045 0 20-8.955 20-20C44 22.659 43.862 21.35 43.611 20.083z";
const GOOGLE_R: &str = "M6.306 14.691l6.571 4.819C14.655 15.108 18.961 12 24 12c3.059 0 5.842 1.154 7.961 3.039l5.657-5.657C34.046 6.053 29.268 4 24 4C16.318 4 9.656 8.337 6.306 14.691z";
const GOOGLE_G: &str = "M24 44c5.166 0 9.86-1.977 13.409-5.192l-6.19-5.238C29.211 35.091 26.715 36 24 36c-5.202 0-9.619-3.317-11.283-7.946l-6.522 5.025C9.505 39.556 16.227 44 24 44z";
const GOOGLE_B: &str = "M43.611 20.083H42V20H24v8h11.303c-0.792 2.237-2.231 4.166-4.087 5.571c0.001-0.001 0.002-0.001 0.003-0.002l6.19 5.238C36.971 39.205 44 34 44 24C44 22.659 43.862 21.35 43.611 20.083z";
const APPLE: &str = "M318.7 268.7c-.2-36.7 16.4-64.4 50-84.8-18.8-26.9-47.2-41.7-84.7-44.6-35.5-2.8-74.3 20.7-88.5 20.7-15 0-49.4-19.7-76.4-19.7C63.3 141.2 4 184.8 4 273.5q0 39.3 14.4 81.2c12.8 36.7 59 126.7 107.2 125.2 25.2-.6 43-17.9 75.8-17.9 31.8 0 48.3 17.9 76.4 17.9 48.6-.7 90.4-82.5 102.6-119.3-65.2-30.7-61.7-90-61.7-91.9zm-56.6-164.2c27.3-32.4 24.8-61.9 24-72.5-24.1 1.4-52 16.4-67.9 34.9-17.5 19.8-27.8 44.3-25.6 71.9 26.1 2 49.9-11.4 69.5-34.3z";

#[cfg(test)]
mod tests {
    use super::valid_username;

    #[test]
    fn username_rule_matches_site() {
        assert!(valid_username("ana_b1"));
        assert!(!valid_username("ab"));
        assert!(!valid_username("ana b"));
        assert!(!valid_username("abcdefghijklmnopqrstu"));
    }
}
