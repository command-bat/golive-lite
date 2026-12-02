//! Presentes do Go Live (Core): resgatar um codigo (`GiftClaimDialog`) e presentear um plano
//! via Pix (`GiftPlanDialog`). Mesmas rotas do site (`lib/premiumApi.ts`):
//! `GET /premium/gift/code/:code`, `POST /premium/gift/code/:code/redeem`,
//! `POST /premium/gift/pix`, `GET /premium/gift/:id` e `GET /premium/gifts`.
//!
//! Tudo por evento (abrir, clicar): uma thread curta por pedido, nada fica rodando.

use std::sync::mpsc::Sender;

use serde_json::{json, Value};

use crate::net::http_client::{http_base, request_json, url_encode_component};

/// O que esta atras de um codigo de presente.
#[derive(Clone, Debug, Default)]
pub struct GiftInfo {
    pub code: String,
    pub status: String,
    pub plan_id: String,
    pub plan_title: String,
    pub plan_description: String,
    pub days: u64,
    pub hours: u64,
    pub test_gift: bool,
    pub trial_only: bool,
    pub cosmetic: bool,
    pub from_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct GiftCharge {
    pub payment_id: String,
    pub gift_id: String,
    pub qr_code: Option<String>,
    pub qr_code_base64: Option<String>,
    pub qr_code_image_url: Option<String>,
    pub code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct MyGift {
    pub code: String,
    pub plan_title: String,
    pub days: u64,
}

#[derive(Clone, Debug)]
pub struct PersonHit {
    pub id: String,
    pub username: String,
    pub display_name: String,
}

pub enum GiftEvent {
    Looked(Option<GiftInfo>),
    /// Ok(fim do periodo em ms, 0 = sem data) | Err((mensagem, motivo)).
    Redeemed(Result<u64, (String, String)>),
    Plans(Vec<crate::net::pro::PremiumPlan>),
    MyGifts(Vec<MyGift>),
    People(String, Vec<PersonHit>),
    /// Err((mensagem, precisa de e-mail, precisa de CPF/CNPJ)).
    Charged(Result<GiftCharge, (String, bool, bool)>),
    Status { status: String, code: Option<String> },
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn u(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(|x| x.as_u64()).unwrap_or(0)
}

/// Normaliza o que a pessoa digitou/colou (igual ao `submitDraft` do site): aceita o link
/// `/gift/<codigo>` inteiro, tira espacos e tracos e poe em maiusculas.
pub fn normalize_code(raw: &str) -> String {
    let mut t = raw.trim().to_string();
    if let Some(i) = t.to_ascii_lowercase().rfind("/gift/") {
        t = t[i + 6..].to_string();
    }
    if let Some(i) = t.find(['/', '?', '#']) {
        t.truncate(i);
    }
    t.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(|c| c.to_uppercase())
        .collect()
}

pub fn gift_link(code: &str) -> String {
    format!("https://golive.nemtudo.me/gift/{code}")
}

fn parse_info(v: &Value) -> GiftInfo {
    let from = v.get("from").filter(|f| f.is_object());
    GiftInfo {
        code: s(v, "code"),
        status: s(v, "status"),
        plan_id: s(v, "planId"),
        plan_title: s(v, "planTitle"),
        plan_description: s(v, "planDescription"),
        days: u(v, "days"),
        hours: u(v, "hours"),
        test_gift: v.get("testGift").and_then(|x| x.as_bool()).unwrap_or(false),
        trial_only: v.get("trialOnly").and_then(|x| x.as_bool()).unwrap_or(false),
        cosmetic: v.get("cosmetic").is_some_and(|c| c.is_object()),
        from_name: from.map(|f| s(f, "displayName")).filter(|x| !x.is_empty()),
    }
}

fn spawn(name: &str, job: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(job);
}

pub fn lookup(code: String, tx: Sender<GiftEvent>, ctx: egui::Context) {
    spawn("golive-gift-lookup", move || {
        let path = format!("/premium/gift/code/{}", url_encode_component(&code));
        let res = request_json("GET", &path, None, None)
            .ok()
            .filter(|v| v.get("planId").is_some() || v.get("code").is_some())
            .map(|v| parse_info(&v));
        let _ = tx.send(GiftEvent::Looked(res));
        ctx.request_repaint();
    });
}

/// `POST .../redeem` lendo o corpo do erro, porque o `reason` decide a frase da tela.
pub fn redeem(code: String, token: String, tx: Sender<GiftEvent>, ctx: egui::Context) {
    spawn("golive-gift-redeem", move || {
        let url = format!(
            "{}/premium/gift/code/{}/redeem",
            http_base(),
            url_encode_component(&code)
        );
        let Ok(agent) = crate::net::auth::build_http_agent(std::time::Duration::from_secs(15)) else {
            let _ = tx.send(GiftEvent::Redeemed(Err(("Sem conexão com o servidor.".into(), "unknown".into()))));
            ctx.request_repaint();
            return;
        };
        let res = match agent
            .post(&url)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Accept-Language", "pt-BR")
            .call()
        {
            Ok(r) => {
                let v: Value = r.into_json().unwrap_or(Value::Null);
                if v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
                    if let Some(url) = v.get("checkoutUrl").and_then(|x| x.as_str()) {
                        // Periodo gratis: o cartao e cadastrado no navegador.
                        crate::ui::external_link::request(url);
                    }
                    Ok(u(&v, "currentPeriodEnd"))
                } else {
                    Err((
                        v.get("error").and_then(|x| x.as_str()).unwrap_or("Não foi possível resgatar agora.").to_string(),
                        s(&v, "reason"),
                    ))
                }
            }
            Err(ureq::Error::Status(_, r)) => {
                let v: Value = r.into_json().unwrap_or(Value::Null);
                Err((
                    v.get("error").and_then(|x| x.as_str()).unwrap_or("Não foi possível resgatar agora.").to_string(),
                    s(&v, "reason"),
                ))
            }
            Err(_) => Err(("Sem conexão com o servidor.".to_string(), "unknown".to_string())),
        };
        let _ = tx.send(GiftEvent::Redeemed(res));
        ctx.request_repaint();
    });
}

pub fn load_plans_and_gifts(token: String, tx: Sender<GiftEvent>, ctx: egui::Context) {
    spawn("golive-gift-plans", move || {
        let plans = request_json("GET", "/premium/plans?personal=1", Some(&token), None)
            .ok()
            .and_then(|v| v.get("plans").cloned())
            .and_then(|a| serde_json::from_value::<Vec<crate::net::pro::PremiumPlan>>(a).ok())
            .unwrap_or_default();
        let _ = tx.send(GiftEvent::Plans(plans));
        let mine = request_json("GET", "/premium/gifts", Some(&token), None)
            .ok()
            .and_then(|v| v.get("gifts").cloned().or(Some(v)))
            .and_then(|a| a.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|g| s(g, "status") == "paid")
            .filter_map(|g| {
                let code = s(&g, "code");
                (!code.is_empty()).then(|| MyGift { code, plan_title: s(&g, "planTitle"), days: u(&g, "days") })
            })
            .collect();
        let _ = tx.send(GiftEvent::MyGifts(mine));
        ctx.request_repaint();
    });
}

pub fn search_people(query: String, token: String, tx: Sender<GiftEvent>, ctx: egui::Context) {
    spawn("golive-gift-search", move || {
        let path = format!("/social/search?q={}", url_encode_component(&query));
        let hits = request_json("GET", &path, Some(&token), None)
            .ok()
            .and_then(|v| v.get("results").and_then(|r| r.as_array()).cloned())
            .unwrap_or_default()
            .into_iter()
            .map(|h| {
                let user = h.get("user").filter(|x| x.is_object()).unwrap_or(&h).clone();
                PersonHit {
                    id: s(&user, "id"),
                    username: s(&user, "username"),
                    display_name: {
                        let d = s(&user, "displayName");
                        if d.is_empty() { s(&user, "username") } else { d }
                    },
                }
            })
            .filter(|p| !p.id.is_empty())
            .take(20)
            .collect();
        let _ = tx.send(GiftEvent::People(query, hits));
        ctx.request_repaint();
    });
}

#[allow(clippy::too_many_arguments)]
pub fn start_pix(
    to_user_id: Option<String>,
    plan_id: String,
    cycle: String,
    email: Option<String>,
    tax_id: Option<String>,
    token: String,
    tx: Sender<GiftEvent>,
    ctx: egui::Context,
) {
    spawn("golive-gift-pix", move || {
        let mut body = json!({ "planId": plan_id, "cycle": cycle });
        if let Some(id) = to_user_id {
            body["toUserId"] = json!(id);
        }
        if let Some(e) = email.filter(|x| !x.trim().is_empty()) {
            body["email"] = json!(e.trim());
        }
        if let Some(t) = tax_id.filter(|x| !x.trim().is_empty()) {
            body["taxId"] = json!(t.trim());
        }
        let url = format!("{}/premium/gift/pix", http_base());
        let sent = crate::net::auth::build_http_agent(std::time::Duration::from_secs(20)).ok().map(|agent| {
            agent
                .post(&url)
                .set("Authorization", &format!("Bearer {token}"))
                .set("Accept-Language", "pt-BR")
                .send_json(body)
        });
        let v: Value = match sent {
            Some(Ok(r)) => r.into_json().unwrap_or(Value::Null),
            Some(Err(ureq::Error::Status(_, r))) => r.into_json().unwrap_or(Value::Null),
            _ => {
                let _ = tx.send(GiftEvent::Charged(Err(("Sem conexão com o servidor.".into(), false, false))));
                ctx.request_repaint();
                return;
            }
        };
        let pid = match v.get("paymentId") {
            Some(Value::String(x)) => x.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let res = if pid.is_empty() || s(&v, "giftId").is_empty() {
            Err((
                v.get("error").and_then(|x| x.as_str()).unwrap_or("Não foi possível gerar o Pix do presente.").to_string(),
                v.get("needsEmail").and_then(|x| x.as_bool()).unwrap_or(false),
                v.get("needsTaxId").and_then(|x| x.as_bool()).unwrap_or(false),
            ))
        } else {
            Ok(GiftCharge {
                payment_id: pid,
                gift_id: s(&v, "giftId"),
                qr_code: v.get("qrCode").and_then(|x| x.as_str()).map(str::to_string),
                qr_code_base64: v.get("qrCodeBase64").and_then(|x| x.as_str()).map(str::to_string),
                qr_code_image_url: v.get("qrCodeImageUrl").and_then(|x| x.as_str()).map(str::to_string),
                code: v.get("code").and_then(|x| x.as_str()).map(str::to_string),
            })
        };
        let _ = tx.send(GiftEvent::Charged(res));
        ctx.request_repaint();
    });
}

pub fn check_status(gift_id: String, token: String, tx: Sender<GiftEvent>, ctx: egui::Context) {
    spawn("golive-gift-status", move || {
        let path = format!("/premium/gift/{}", url_encode_component(&gift_id));
        if let Ok(v) = request_json("GET", &path, Some(&token), None) {
            let _ = tx.send(GiftEvent::Status {
                status: s(&v, "status"),
                code: v.get("code").and_then(|x| x.as_str()).map(str::to_string),
            });
            ctx.request_repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::normalize_code;

    #[test]
    fn normalizes_typed_and_pasted_codes() {
        assert_eq!(normalize_code(" abcd-efgh 1234 "), "ABCDEFGH1234");
        assert_eq!(normalize_code("https://golive.nemtudo.me/gift/ab12cd?x=1"), "AB12CD");
        assert_eq!(normalize_code("golive.nemtudo.me/GIFT/xy-9/"), "XY9");
        assert_eq!(normalize_code(""), "");
    }
}
