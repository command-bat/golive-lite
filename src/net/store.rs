//! Modificacao "Loja de cosmeticos": Loja de Pontos (nomes, banners e molduras).

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use crate::net::http_client::{request_json, url_encode_component};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CosmeticProduct {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub price: u64,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub collection: Option<String>,
    #[serde(default = "default_true")]
    pub for_sale: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CosmeticsCatalogResponse {
    #[serde(default)]
    pub catalog: Vec<CosmeticProduct>,
    #[serde(default)]
    pub owned_cosmetics: Vec<String>,
    #[serde(default)]
    pub equipped_name_color: Option<String>,
    #[serde(default)]
    pub equipped_profile_color: Option<String>,
    #[serde(default)]
    pub equipped_avatar_decoration: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuyCosmeticResult {
    #[serde(default)]
    pub points: u64,
    #[serde(default)]
    pub owned_cosmetics: Vec<String>,
    #[serde(default)]
    pub equipped_name_color: Option<String>,
    #[serde(default)]
    pub equipped_profile_color: Option<String>,
    #[serde(default)]
    pub equipped_avatar_decoration: Option<String>,
}

pub enum StoreEvent {
    CatalogLoaded(Result<CosmeticsCatalogResponse, String>),
    CosmeticBought {
        product_id: String,
        res: Result<BuyCosmeticResult, String>,
    },
    CosmeticEquipped(Result<(Option<String>, Option<String>, Option<String>), String>),
}

pub fn rarity_label_and_rgb(price: u64) -> (&'static str, [u8; 3]) {
    if price >= 1000 {
        ("Lendário", [245, 158, 11])
    } else if price >= 600 {
        ("Épico", [139, 92, 246])
    } else if price >= 300 {
        ("Raro", [14, 165, 233])
    } else {
        ("Comum", [161, 161, 170])
    }
}

pub fn visible_in_store(item: &CosmeticProduct, owned: &HashSet<String>) -> bool {
    item.for_sale || owned.contains(&item.id)
}

pub fn shelf_title_pt(kind: &str, collection: &str) -> &'static str {
    match collection {
        "" => match kind {
            "avatar_decoration" => "Molduras",
            _ => "Cores sólidas",
        },
        "gradient" => "Degradês",
        "effect" => "Animados",
        "pattern" => "Padrões",
        "anniversary" => "Aniversário & Especiais",
        _ => "Coleção",
    }
}

/// Extrai cores hex (`#rgb`, `#rrggbb`) ou `rgb(r,g,b)` de valores CSS ou gradientes.
pub fn extract_css_colors(raw: &str) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() && (end - start) < 8 {
                end += 1;
            }
            let hex = &raw[start..end];
            if hex.len() >= 6 {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&hex[0..2], 16),
                    u8::from_str_radix(&hex[2..4], 16),
                    u8::from_str_radix(&hex[4..6], 16),
                ) {
                    out.push([r, g, b]);
                }
            } else if hex.len() == 3 {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&hex[0..1], 16),
                    u8::from_str_radix(&hex[1..2], 16),
                    u8::from_str_radix(&hex[2..3], 16),
                ) {
                    out.push([r * 17, g * 17, b * 17]);
                }
            }
            i = end;
            continue;
        }
        if raw[i..].starts_with("rgb(") {
            if let Some(close_rel) = raw[i + 4..].find(')') {
                let inner = &raw[i + 4..i + 4 + close_rel];
                let parts: Vec<u8> = inner
                    .split(',')
                    .take(3)
                    .filter_map(|p| p.trim().parse::<u8>().ok())
                    .collect();
                if parts.len() == 3 {
                    out.push([parts[0], parts[1], parts[2]]);
                }
                i = i + 4 + close_rel + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub fn spawn_load_store(
    token: Option<String>,
    tx: mpsc::UnboundedSender<StoreEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-store-load".into())
        .spawn(move || {
            let cat = request_json("GET", "/cosmetics", token.as_deref(), None).and_then(|v| {
                serde_json::from_value::<CosmeticsCatalogResponse>(v)
                    .map_err(|e| format!("Falha ao ler cosméticos: {e}"))
            });
            let _ = tx.send(StoreEvent::CatalogLoaded(cat));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_buy_cosmetic(
    product_id: String,
    token: String,
    tx: mpsc::UnboundedSender<StoreEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-store-buy".into())
        .spawn(move || {
            let path = format!("/cosmetics/{}/buy", url_encode_component(&product_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({}))).and_then(|v| {
                serde_json::from_value::<BuyCosmeticResult>(v)
                    .map_err(|e| format!("Falha ao processar compra: {e}"))
            });
            let _ = tx.send(StoreEvent::CosmeticBought { product_id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_equip_cosmetic(
    product_id: Option<String>,
    target_type: String,
    token: String,
    tx: mpsc::UnboundedSender<StoreEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-store-equip".into())
        .spawn(move || {
            let body = json!({ "productId": product_id, "targetType": target_type });
            let res = request_json("POST", "/cosmetics/equip", Some(&token), Some(&body)).map(|v| {
                (
                    v.get("equippedNameColor").and_then(|x| x.as_str()).map(str::to_string),
                    v.get("equippedProfileColor").and_then(|x| x.as_str()).map(str::to_string),
                    v.get("equippedAvatarDecoration").and_then(|x| x.as_str()).map(str::to_string),
                )
            });
            let _ = tx.send(StoreEvent::CosmeticEquipped(res));
            ctx.request_repaint();
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{extract_css_colors, rarity_label_and_rgb, visible_in_store, CosmeticProduct};

    #[test]
    fn maps_price_bands_to_rarity() {
        assert_eq!(rarity_label_and_rgb(100).0, "Comum");
        assert_eq!(rarity_label_and_rgb(300).0, "Raro");
        assert_eq!(rarity_label_and_rgb(600).0, "Épico");
        assert_eq!(rarity_label_and_rgb(1200).0, "Lendário");
    }

    #[test]
    fn extracts_colors_from_gradients_and_hex() {
        assert_eq!(extract_css_colors("#10b981"), vec![[16, 185, 129]]);
        assert_eq!(
            extract_css_colors("linear-gradient(135deg, #f59e0b 0%, rgb(244, 63, 94) 100%)"),
            vec![[245, 158, 11], [244, 63, 94]]
        );
    }

    #[test]
    fn visible_in_store_keeps_owned_even_when_off_sale() {
        let off_sale = CosmeticProduct {
            id: "old_item".into(),
            kind: "name_color".into(),
            label: "Antigo".into(),
            price: 500,
            value: "#ffffff".into(),
            collection: None,
            for_sale: false,
        };
        assert!(!visible_in_store(&off_sale, &HashSet::new()));
        let mut owned = HashSet::new();
        owned.insert("old_item".into());
        assert!(visible_in_store(&off_sale, &owned));
    }
}
