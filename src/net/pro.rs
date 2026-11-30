//! Modulo Core da pagina Go Live Pro: planos, ciclos (mensal/anual), Pix e assinatura no cartao.

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::net::http_client::request_json;

fn default_true() -> bool {
    true
}

fn default_icon_id() -> String {
    "pro".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCycle {
    pub cycle: String,
    #[serde(default)]
    pub price_cents: u64,
    #[serde(default)]
    pub price_label: String,
    #[serde(default)]
    pub pix_price_cents: u64,
    #[serde(default)]
    pub pix_price_label: String,
    #[serde(default)]
    pub full_price_label: Option<String>,
    #[serde(default)]
    pub discount_percent: u64,
    #[serde(default)]
    pub monthly_equivalent_label: String,
    #[serde(default)]
    pub period_days: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PremiumPlan {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_icon_id")]
    pub icon_id: String,
    #[serde(default)]
    pub price_cents: u64,
    #[serde(default)]
    pub price_label: String,
    #[serde(default)]
    pub pix_price_cents: u64,
    #[serde(default)]
    pub pix_price_label: String,
    #[serde(default = "default_true")]
    pub pix_available: bool,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub cycles: Vec<PlanCycle>,
    #[serde(default)]
    pub purchase_points: u64,
    #[serde(default)]
    pub daily_points: u64,
    #[serde(default)]
    pub upload_limit_mb: Option<u64>,
    #[serde(default = "default_true")]
    pub available: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PixCharge {
    pub payment_id: String,
    #[serde(default)]
    pub qr_code: Option<String>,
    #[serde(default)]
    pub qr_code_base64: Option<String>,
    #[serde(default)]
    pub amount_label: String,
    #[serde(default)]
    pub days: u64,
}

pub enum ProEvent {
    PlansLoaded(Result<Vec<PremiumPlan>, String>),
    PixCreated(Result<PixCharge, String>),
    PixStatusChecked(Result<bool, String>),
    CardCheckoutUrl(Result<String, String>),
}

pub fn plan_tier_of(plan_id: &str) -> &'static str {
    match plan_id {
        "pro_ultra" => "pro_ultra",
        "premium_max" | "pro_max" => "premium_max",
        _ => "premium",
    }
}

pub fn multi_screen_limit(tier: &str) -> u32 {
    match tier {
        "pro_ultra" => 6,
        "premium_max" => 4,
        _ => 2,
    }
}

pub fn format_upload_limit_mb(mb: u64) -> String {
    if mb >= 1024 && mb % 1024 == 0 {
        format!("{} GB", mb / 1024)
    } else {
        format!("{mb} MB")
    }
}

pub fn feature_label_pt(key: &str) -> Option<&'static str> {
    match key {
        "quality_2160p" => Some("Transmita em até 4K (2160p)"),
        "quality_1440p" => Some("Transmita em 2K (1440p)"),
        "fps_120" => Some("Até 240 quadros por segundo (FPS)"),
        "bitrate_maximo" => Some("Bitrate máximo de até 32 Mbps"),
        "verified_badge" => Some("Selo de verificado e autenticidade no perfil"),
        "no_ads" => Some("Navegue e assista sem anúncios"),
        "avatar_gallery" => Some("Avatares exclusivos para foto de perfil"),
        "avatar_upload" => Some("Use qualquer imagem sua como foto de perfil"),
        "avatar_shape" => Some("Escolha o formato do seu avatar"),
        "banner_upload" => Some("Envie seu próprio banner de perfil"),
        "profile_gradient" => Some("Escolha as cores de fundo e degradê do perfil"),
        "profile_song" => Some("Coloque uma música no seu perfil"),
        "profile_group" => Some("Mostre um grupo em destaque no perfil"),
        "profile_links" => Some("Adicione links de redes sociais no perfil"),
        "room_theme" => Some("Crie temas personalizados para salas"),
        "room_theme_publish" => Some("Publique seus temas na Oficina"),
        "room_theme_set" => Some("Troque o tema de qualquer sala"),
        "room_theme_gradient" => Some("Use degradês nos seus temas"),
        "uncapped_relay" => Some("Sem limite de qualidade em conexões retransmissoras"),
        "force_relay" => Some("Oculte seu IP para todos na chamada"),
        "dedicated_turn" => Some("Servidor TURN dedicado de baixa latência"),
        "clip_no_watermark" => Some("Salve clipes sem marca d'água"),
        "call_transcript" => Some("Transcrição de voz em chamadas"),
        "live_translation" => Some("Tradução ao vivo nas chamadas"),
        "room_tools_tasks" => Some("Ferramentas avançadas de tarefas na sala"),
        "room_tools_text" => Some("Documentos colaborativos na sala"),
        "room_tools_draw" => Some("Lousa avançada com mais recursos"),
        _ => None,
    }
}

pub fn spawn_load_plans(
    token: Option<String>,
    tx: mpsc::UnboundedSender<ProEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-pro-load".into())
        .spawn(move || {
            let multi = request_json("GET", "/premium/plans", token.as_deref(), None).and_then(|v| {
                let arr = v.get("plans").cloned().unwrap_or(Value::Array(vec![]));
                serde_json::from_value::<Vec<PremiumPlan>>(arr)
                    .map_err(|e| format!("Falha ao ler planos: {e}"))
            });

            let res = match multi {
                Ok(list) if !list.is_empty() => Ok(list),
                first_res => {
                    match request_json("GET", "/premium/plan", token.as_deref(), None).and_then(|v| {
                        serde_json::from_value::<PremiumPlan>(v)
                            .map_err(|e| format!("Falha ao ler plano: {e}"))
                    }) {
                        Ok(single) => Ok(vec![single]),
                        Err(fallback_err) => match first_res {
                            Err(e) => Err(e),
                            Ok(_) => Err(fallback_err),
                        },
                    }
                }
            };

            let _ = tx.send(ProEvent::PlansLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_create_pix(
    plan_id: String,
    cycle: String,
    email: Option<String>,
    tax_id: Option<String>,
    token: String,
    tx: mpsc::UnboundedSender<ProEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-pro-pix".into())
        .spawn(move || {
            let mut body = serde_json::Map::new();
            body.insert("planId".into(), json!(plan_id));
            body.insert("cycle".into(), json!(cycle));
            if let Some(em) = email.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                body.insert("email".into(), json!(em));
            }
            if let Some(txid) = tax_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                body.insert("taxId".into(), json!(txid));
            }
            let res = request_json("POST", "/premium/pix", Some(&token), Some(&Value::Object(body)))
                .and_then(|v| {
                    serde_json::from_value::<PixCharge>(v)
                        .map_err(|e| format!("Falha ao gerar Pix: {e}"))
                });
            let _ = tx.send(ProEvent::PixCreated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_check_pix(
    payment_id: String,
    token: String,
    tx: mpsc::UnboundedSender<ProEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-pro-pix-chk".into())
        .spawn(move || {
            let res = request_json("GET", "/premium/status", Some(&token), None).map(|v| {
                let last = v.get("premium").and_then(|p| p.get("lastPaymentId"));
                let last = match last {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Number(n)) => n.to_string(),
                    _ => String::new(),
                };
                !last.is_empty() && last == payment_id
            });
            let _ = tx.send(ProEvent::PixStatusChecked(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_card_checkout(
    plan_id: String,
    cycle: String,
    token: String,
    tx: mpsc::UnboundedSender<ProEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-pro-card".into())
        .spawn(move || {
            let body = json!({ "planId": plan_id, "cycle": cycle });
            let res = request_json("POST", "/premium/subscribe", Some(&token), Some(&body)).map(|v| {
                if let Some(url) = v.get("checkoutUrl").and_then(|u| u.as_str()).filter(|s| !s.is_empty()) {
                    url.to_string()
                } else {
                    "https://golive.nemtudo.me/pro".to_string()
                }
            });
            let _ = tx.send(ProEvent::CardCheckoutUrl(res));
            ctx.request_repaint();
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::{format_upload_limit_mb, plan_tier_of, PremiumPlan};

    #[test]
    fn parses_yearly_plan_cycle_and_tiers() {
        let json = serde_json::json!({
            "id": "premium_max",
            "title": "Pro Max",
            "description": "Mais recursos",
            "iconId": "crown",
            "priceCents": 1490,
            "priceLabel": "R$ 14,90",
            "pixPriceCents": 1490,
            "pixPriceLabel": "R$ 14,90",
            "pixAvailable": true,
            "features": ["quality_2160p", "fps_120", "bitrate_maximo"],
            "cycles": [
                {
                    "cycle": "monthly",
                    "priceCents": 1490,
                    "priceLabel": "R$ 14,90",
                    "pixPriceCents": 1490,
                    "pixPriceLabel": "R$ 14,90",
                    "discountPercent": 0,
                    "monthlyEquivalentLabel": "R$ 14,90",
                    "periodDays": 30
                },
                {
                    "cycle": "yearly",
                    "priceCents": 14900,
                    "priceLabel": "R$ 149,00",
                    "pixPriceCents": 14900,
                    "pixPriceLabel": "R$ 149,00",
                    "fullPriceLabel": "R$ 178,80",
                    "discountPercent": 17,
                    "monthlyEquivalentLabel": "R$ 12,42",
                    "periodDays": 365
                }
            ],
            "purchasePoints": 2500,
            "dailyPoints": 50,
            "uploadLimitMb": 1024,
            "available": true
        });
        let plan: PremiumPlan = serde_json::from_value(json).expect("valid plan json");
        assert_eq!(plan.cycles.len(), 2);
        assert_eq!(plan.cycles[1].cycle, "yearly");
        assert_eq!(plan.cycles[1].discount_percent, 17);
        assert_eq!(plan_tier_of(&plan.id), "premium_max");
        assert_eq!(plan_tier_of("pro_ultra"), "pro_ultra");
        assert_eq!(plan_tier_of("premium"), "premium");
        assert_eq!(format_upload_limit_mb(1024), "1 GB");
        assert_eq!(format_upload_limit_mb(250), "250 MB");
    }
}
