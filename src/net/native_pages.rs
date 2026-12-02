//! Cliente HTTP REST e roteador de URLs para a modificacao "Telas Completas & Sem Links Externos" (`mod_telas_completas`).
//! Conecta todas as rotas do site Go Live (recuperacao de senha, central da conta /me, notificacoes,
//! conexoes OAuth, emojis pessoais, exclusao de conta, cancelamento/retencao Pro, vitrine de insignias,
//! portal de devs/bots, denuncia de tema, parceiro/anuncio, eventos/3-meses, termos/guia/bot,
//! convites e admin) e substitui links externos por visualização nativa no app.

use std::io::Read;
use std::time::Duration;

use serde_json::{json, Value};

use crate::net::auth::build_http_agent;
use crate::net::http_client::http_base;
use crate::ui::external_link::host_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeScreen {
    ForgotPassword,
    AccountHub,
    ProManage,
    Badges,
    Developers,
    Events,
    Partner,
    GuideTerms,
    InviteReport,
    LinkInspector,
    Admin,
}

impl NativeScreen {
    pub const ALL: &'static [(NativeScreen, &'static str)] = &[
        (Self::AccountHub, "Minha Conta (/me)"),
        (Self::ProManage, "Assinatura Pro"),
        (Self::Badges, "Insígnias"),
        (Self::Developers, "Devs & Bots"),
        (Self::Events, "Eventos & 3 Meses"),
        (Self::Partner, "Parceiros & Anúncios"),
        (Self::InviteReport, "Convites & Denúncias"),
        (Self::GuideTerms, "Guia, Bot & Termos"),
        (Self::ForgotPassword, "Recuperar Senha"),
        (Self::LinkInspector, "Inspetor de Links"),
        (Self::Admin, "Administração"),
    ];

    pub fn label(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(s, _)| *s == self)
            .map(|(_, l)| *l)
            .unwrap_or("Go Live")
    }

    pub fn group(self) -> &'static str {
        match self {
            Self::AccountHub | Self::ProManage | Self::Badges | Self::ForgotPassword => "CONTA",
            Self::Events | Self::Developers | Self::Partner | Self::InviteReport => "COMUNIDADE",
            Self::GuideTerms | Self::LinkInspector | Self::Admin => "SISTEMA",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::AccountHub => "E-mail, conexões OAuth, emojis pessoais, notificações e conta.",
            Self::ProManage => "Status da assinatura Pro, renovação e opções de retenção.",
            Self::Badges => "Catálogo de insígnias e conquistas oficiais do Go Live.",
            Self::Developers => "Gerencie bots, aplicativos e tokens para a plataforma.",
            Self::Events => "Campanhas ativas, eventos especiais e promoções de 3 meses.",
            Self::Partner => "Painel de parceiros, métricas de anúncios e divulgação.",
            Self::InviteReport => "Resolva códigos de convite ou envie denúncias de tema.",
            Self::GuideTerms => "Guia rápido de transmissão, bot do Discord e termos de uso.",
            Self::ForgotPassword => "Envie solicitação ou aplique token de recuperação de senha.",
            Self::LinkInspector => "Inspecione URLs com segurança antes de abrir externamente.",
            Self::Admin => "Estatísticas da plataforma e avisos globais para usuários.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutedTarget {
    JoinRoom(String),
    OpenPro,
    OpenStore,
    OpenThemes,
    OpenPages(String),
    OpenProfile(String),
    OpenScreen {
        screen: NativeScreen,
        sub_param: Option<String>,
        url: String,
    },
}

pub fn parse_route_target(raw_url: &str) -> RoutedTarget {
    let trimmed = raw_url.trim();
    let host = host_of(trimmed).to_ascii_lowercase();
    let is_golive = host == "golive.nemtudo.me" || host == "g.nemtudo.me" || trimmed.starts_with('/');

    if !is_golive {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::LinkInspector,
            sub_param: None,
            url: trimmed.to_string(),
        };
    }

    let after_scheme = trimmed.split_once("://").map_or(trimmed, |(_, r)| r);
    let path_q = if trimmed.starts_with('/') {
        trimmed
    } else {
        after_scheme.split_once('/').map_or("/", |(_, p)| p)
    };
    let (path_raw, query) = path_q.split_once('?').unwrap_or((path_q, ""));
    let path = path_raw.split('#').next().unwrap_or(path_raw).trim_matches('/');
    let lower = path.to_ascii_lowercase();

    if lower.is_empty() {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::Events,
            sub_param: None,
            url: trimmed.to_string(),
        };
    }
    if lower == "pro" {
        return RoutedTarget::OpenPro;
    }
    if lower == "pro/cancelar" {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::ProManage,
            sub_param: None,
            url: trimmed.to_string(),
        };
    }
    if lower == "loja" || lower == "store" {
        return RoutedTarget::OpenStore;
    }
    if lower == "temas" || lower == "themes" {
        return RoutedTarget::OpenThemes;
    }
    if let Some(rest) = lower.strip_prefix("themes/") {
        if let Some(tid) = rest.strip_suffix("/report") {
            return RoutedTarget::OpenScreen {
                screen: NativeScreen::InviteReport,
                sub_param: Some(format!("theme:{tid}")),
                url: trimmed.to_string(),
            };
        }
        return RoutedTarget::OpenThemes;
    }
    if matches!(
        lower.as_str(),
        "rooms" | "salas" | "mapa" | "map" | "worldmap" | "chamado" | "chamados" | "bots" | "workshop"
    ) {
        return RoutedTarget::OpenPages(lower);
    }
    if let Some(uid) = path.strip_prefix("user/").or_else(|| path.strip_prefix("u/")) {
        return RoutedTarget::OpenProfile(uid.trim_matches('/').to_string());
    }
    if let Some(room) = path.strip_prefix("watch/") {
        let handle = room.trim_matches('/');
        if !handle.is_empty() {
            return RoutedTarget::JoinRoom(handle.to_string());
        }
    }
    if lower == "forgot-password" || lower == "reset-password" || lower == "login" {
        let tok = query_param(query, "token");
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::ForgotPassword,
            sub_param: tok,
            url: trimmed.to_string(),
        };
    }
    if lower == "me" || lower.starts_with("me/") {
        let sub = lower.strip_prefix("me/").map(str::to_string);
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::AccountHub,
            sub_param: sub,
            url: trimmed.to_string(),
        };
    }
    if lower == "badges" || lower == "insignias" {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::Badges,
            sub_param: None,
            url: trimmed.to_string(),
        };
    }
    if lower == "developers" || lower == "dev" {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::Developers,
            sub_param: None,
            url: trimmed.to_string(),
        };
    }
    if lower == "events" || lower == "3-meses" {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::Events,
            sub_param: Some(lower),
            url: trimmed.to_string(),
        };
    }
    if lower == "partner" || lower.starts_with("ad/") {
        let ad_tok = path.strip_prefix("ad/").map(|s| s.trim_matches('/').to_string());
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::Partner,
            sub_param: ad_tok,
            url: trimmed.to_string(),
        };
    }
    if lower == "terms"
        || lower == "privacy"
        || lower == "transmitir-tela-online"
        || lower == "discord-bot"
        || lower == "download"
    {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::GuideTerms,
            sub_param: Some(lower),
            url: trimmed.to_string(),
        };
    }
    if let Some(code) = path.strip_prefix("invite/") {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::InviteReport,
            sub_param: Some(format!("invite:{}", code.trim_matches('/'))),
            url: trimmed.to_string(),
        };
    }
    if lower == "admin" || lower.starts_with("admin/") {
        return RoutedTarget::OpenScreen {
            screen: NativeScreen::Admin,
            sub_param: None,
            url: trimmed.to_string(),
        };
    }

    // `g.nemtudo.me/<sala>` -> entra na sala diretamente
    if host == "g.nemtudo.me" && !path.contains('/') {
        return RoutedTarget::JoinRoom(path.to_string());
    }

    RoutedTarget::OpenScreen {
        screen: NativeScreen::LinkInspector,
        sub_param: None,
        url: trimmed.to_string(),
    }
}

fn query_param(q: &str, key: &str) -> Option<String> {
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key && !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn read_json_resp(resp: ureq::Response) -> Result<Value, String> {
    let mut s = String::new();
    let _ = resp.into_reader().take(1024 * 1024).read_to_string(&mut s);
    if s.trim().is_empty() {
        return Ok(json!({ "ok": true }));
    }
    serde_json::from_str::<Value>(&s).map_err(|e| format!("JSON invalido: {e}"))
}

fn format_err_status(code: u16, r: ureq::Response) -> String {
    let txt = r.into_string().unwrap_or_default();
    if let Ok(v) = serde_json::from_str::<Value>(&txt) {
        if let Some(err) = v.get("error").or_else(|| v.get("message")).and_then(Value::as_str) {
            return format!("HTTP {code}: {err}");
        }
    }
    format!("HTTP {code}")
}

fn authed_get(path: &str, token: Option<&str>) -> Result<Value, String> {
    let agent = build_http_agent(Duration::from_secs(12))?;
    let url = format!("{}{}", http_base(), path);
    let mut req = agent.get(&url);
    if let Some(t) = token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    match req.call() {
        Ok(r) => read_json_resp(r),
        Err(ureq::Error::Status(code, r)) => Err(format_err_status(code, r)),
        Err(ureq::Error::Transport(t)) => Err(format!("Falha de rede: {t}")),
    }
}

fn authed_json(method: &str, path: &str, token: Option<&str>, body: Value) -> Result<Value, String> {
    let agent = build_http_agent(Duration::from_secs(12))?;
    let url = format!("{}{}", http_base(), path);
    let mut req = match method {
        "PATCH" => agent.request("PATCH", &url),
        "DELETE" => agent.delete(&url),
        _ => agent.post(&url),
    };
    if let Some(t) = token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    let res = if method == "DELETE" && body.is_null() {
        req.call()
    } else {
        req.send_json(body)
    };
    match res {
        Ok(r) => read_json_resp(r),
        Err(ureq::Error::Status(code, r)) => Err(format_err_status(code, r)),
        Err(ureq::Error::Transport(t)) => Err(format!("Falha de rede: {t}")),
    }
}

// --- Password recovery ---
pub fn post_password_forgot(identifier: &str) -> Result<String, String> {
    let v = authed_json("POST", "/auth/password/forgot", None, json!({ "identifier": identifier.trim(), "email": identifier.trim() }))?;
    Ok(v.get("message")
        .and_then(Value::as_str)
        .unwrap_or("Se a conta existir, enviamos um link/código de redefinição por e-mail.")
        .to_string())
}

pub fn post_password_reset(token: &str, new_password: &str) -> Result<String, String> {
    let _ = authed_json("POST", "/auth/password/reset", None, json!({ "token": token.trim(), "password": new_password }))?;
    Ok("Senha redefinida com sucesso! Já pode entrar com a nova senha.".to_string())
}

// --- Account Hub (/me) ---
pub fn post_update_email(token: &str, email: &str) -> Result<String, String> {
    let _ = authed_json("POST", "/account/email", Some(token), json!({ "email": email.trim() }))?;
    Ok("E-mail atualizado! Verifique sua caixa de entrada.".to_string())
}

pub fn post_resend_verify_email(token: &str) -> Result<String, String> {
    let _ = authed_json("POST", "/account/email/resend", Some(token), json!({}))?;
    Ok("E-mail de verificação reenviado.".to_string())
}

pub fn fetch_account_connections(token: &str) -> Result<Value, String> {
    authed_get("/account/connections", Some(token))
}

pub fn unlink_connection(token: &str, provider: &str) -> Result<String, String> {
    let _ = authed_json("DELETE", &format!("/account/connections/{provider}"), Some(token), Value::Null)?;
    Ok(format!("Conexão {provider} removida."))
}

pub fn fetch_authorized_apps(token: &str) -> Result<Value, String> {
    authed_get("/oauth/authorized-apps", Some(token))
}

pub fn revoke_authorized_app(token: &str, client_id: &str) -> Result<String, String> {
    let _ = authed_json("DELETE", &format!("/oauth/authorized-apps/{client_id}"), Some(token), Value::Null)?;
    Ok("Aplicativo revogado.".to_string())
}

pub fn fetch_personal_emojis(token: &str) -> Result<Value, String> {
    authed_get("/account/emojis", Some(token))
}

pub fn create_personal_emoji(token: &str, name: &str, data_url: &str) -> Result<String, String> {
    let _ = authed_json(
        "POST",
        "/account/emojis",
        Some(token),
        json!({ "name": name.trim(), "image": data_url }),
    )?;
    Ok(format!("Emoji :{}: salvo!", name.trim()))
}

pub fn delete_personal_emoji(token: &str, id: &str) -> Result<String, String> {
    let _ = authed_json("DELETE", &format!("/account/emojis/{id}"), Some(token), Value::Null)?;
    Ok("Emoji removido.".to_string())
}

pub fn fetch_notification_prefs(token: &str) -> Result<Value, String> {
    authed_get("/account/notifications", Some(token))
}

pub fn patch_notification_prefs(token: &str, prefs: Value) -> Result<String, String> {
    let _ = authed_json("PATCH", "/account/notifications", Some(token), prefs)?;
    Ok("Preferências de notificação salvas.".to_string())
}

pub fn post_delete_account(token: &str, password: &str) -> Result<String, String> {
    let _ = authed_json("POST", "/account/delete", Some(token), json!({ "password": password }))?;
    Ok("Solicitação de exclusão da conta confirmada.".to_string())
}

// --- Pro Cancel / Retention ---
pub fn fetch_subscription_status(token: &str) -> Result<Value, String> {
    authed_get("/pro/subscription", Some(token))
        .or_else(|_| authed_get("/billing/subscription", Some(token)))
}

pub fn post_cancel_subscription(token: &str, reason: &str) -> Result<String, String> {
    let v = authed_json("POST", "/pro/cancel", Some(token), json!({ "reason": reason.trim() }))
        .or_else(|_| authed_json("POST", "/billing/cancel", Some(token), json!({ "reason": reason.trim() })))?;
    Ok(v.get("message")
        .and_then(Value::as_str)
        .unwrap_or("Cancelamento agendado para o fim do ciclo atual.")
        .to_string())
}

pub fn post_accept_retention(token: &str) -> Result<String, String> {
    let v = authed_json("POST", "/pro/retention", Some(token), json!({}))?;
    Ok(v.get("message")
        .and_then(Value::as_str)
        .unwrap_or("Oferta de retenção aplicada à sua assinatura!")
        .to_string())
}

// --- Badges, Devs, Events, Partner, Invite, Report, Admin ---
pub fn fetch_badges_catalog(token: Option<&str>) -> Result<Value, String> {
    authed_get("/badges", token)
}

pub fn fetch_dev_bots(token: &str) -> Result<Value, String> {
    authed_get("/developers/apps", Some(token)).or_else(|_| authed_get("/bots/mine", Some(token)))
}

pub fn create_dev_bot(token: &str, name: &str, username: &str, desc: &str) -> Result<Value, String> {
    authed_json(
        "POST",
        "/bots",
        Some(token),
        json!({ "name": name.trim(), "username": username.trim(), "description": desc.trim() }),
    )
}

pub fn reset_bot_token(token: &str, bot_id: &str) -> Result<Value, String> {
    authed_json("POST", &format!("/bots/{bot_id}/reset-token"), Some(token), json!({}))
}

pub fn delete_dev_bot(token: &str, bot_id: &str) -> Result<String, String> {
    let _ = authed_json("DELETE", &format!("/bots/{bot_id}"), Some(token), Value::Null)?;
    Ok("Bot removido.".to_string())
}

pub fn post_theme_report(token: Option<&str>, theme_id: &str, reason: &str, details: &str) -> Result<String, String> {
    let _ = authed_json(
        "POST",
        &format!("/themes/{}/report", theme_id.trim()),
        token,
        json!({ "reason": reason.trim(), "details": details.trim() }),
    )?;
    Ok("Denúncia enviada para moderação. Obrigado!".to_string())
}

pub fn fetch_ad_metrics(ad_token: &str) -> Result<Value, String> {
    authed_get(&format!("/partner/ad/{}", ad_token.trim()), None)
}

pub fn fetch_events_feed() -> Result<Value, String> {
    authed_get("/events", None)
}

pub fn resolve_invite_code(token: Option<&str>, code: &str) -> Result<Value, String> {
    authed_get(&format!("/invites/{}", code.trim()), token)
}

pub fn fetch_admin_overview(token: &str) -> Result<Value, String> {
    authed_get("/admin/stats", Some(token)).or_else(|_| authed_get("/admin/overview", Some(token)))
}

pub fn post_admin_announcement(token: &str, text: &str, color: &str) -> Result<String, String> {
    let _ = authed_json(
        "POST",
        "/admin/announcement",
        Some(token),
        json!({ "text": text.trim(), "color": color }),
    )?;
    Ok("Aviso administrativo atualizado.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_golive_urls_to_native_screens() {
        assert_eq!(
            parse_route_target("https://golive.nemtudo.me/watch/minhasala"),
            RoutedTarget::JoinRoom("minhasala".into())
        );
        assert_eq!(
            parse_route_target("https://g.nemtudo.me/priv-abc-123456"),
            RoutedTarget::JoinRoom("priv-abc-123456".into())
        );
        assert_eq!(parse_route_target("https://golive.nemtudo.me/pro"), RoutedTarget::OpenPro);
        assert_eq!(parse_route_target("https://golive.nemtudo.me/loja"), RoutedTarget::OpenStore);
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/forgot-password"),
            RoutedTarget::OpenScreen { screen: NativeScreen::ForgotPassword, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/me/notifications"),
            RoutedTarget::OpenScreen { screen: NativeScreen::AccountHub, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/pro/cancelar"),
            RoutedTarget::OpenScreen { screen: NativeScreen::ProManage, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/developers"),
            RoutedTarget::OpenScreen { screen: NativeScreen::Developers, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/3-meses"),
            RoutedTarget::OpenScreen { screen: NativeScreen::Events, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/terms"),
            RoutedTarget::OpenScreen { screen: NativeScreen::GuideTerms, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/invite/xyz99"),
            RoutedTarget::OpenScreen { screen: NativeScreen::InviteReport, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/badges"),
            RoutedTarget::OpenScreen { screen: NativeScreen::Badges, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/partner"),
            RoutedTarget::OpenScreen { screen: NativeScreen::Partner, .. }
        ));
        assert!(matches!(
            parse_route_target("https://golive.nemtudo.me/discord-bot"),
            RoutedTarget::OpenScreen { screen: NativeScreen::GuideTerms, .. }
        ));
        assert_eq!(
            parse_route_target("https://golive.nemtudo.me/chamado"),
            RoutedTarget::OpenPages("chamado".into())
        );
        assert!(matches!(
            parse_route_target("https://discord.gg/nemtudo"),
            RoutedTarget::OpenScreen { screen: NativeScreen::LinkInspector, .. }
        ));
    }
}
