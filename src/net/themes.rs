//! Modificacao "Temas": oficina, temas pessoais, tema da sala e editor ao vivo.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::net::http_client::{request_json, url_encode_component};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RoomThemePalette {
    pub page: String,
    pub surface: String,
    pub raised: String,
    pub border: String,
    pub input: String,
    pub text: String,
    pub text_soft: String,
    pub muted: String,
}

impl Default for RoomThemePalette {
    fn default() -> Self {
        Self {
            page: "#101014".to_string(),
            surface: "#1a1a1f".to_string(),
            raised: "#232329".to_string(),
            border: "#313139".to_string(),
            input: "#43434d".to_string(),
            text: "#e9e9ec".to_string(),
            text_soft: "#a1a1aa".to_string(),
            muted: "#71717a".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomThemeGradient {
    pub to: String,
    pub angle: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomThemeBackground {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub dim: f32,
    #[serde(default)]
    pub blur: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RoomThemeSpec {
    #[serde(default)]
    pub palette: RoomThemePalette,
    #[serde(default = "default_accent")]
    pub accent: String,
    #[serde(default = "default_accent_text")]
    pub accent_text: String,
    #[serde(default)]
    pub gradient: Option<RoomThemeGradient>,
    #[serde(default)]
    pub background: Option<RoomThemeBackground>,
}

fn default_accent() -> String {
    "#6366f1".to_string()
}

fn default_accent_text() -> String {
    "#ffffff".to_string()
}

impl Default for RoomThemeSpec {
    fn default() -> Self {
        Self {
            palette: RoomThemePalette::default(),
            accent: default_accent(),
            accent_text: default_accent_text(),
            gradient: None,
            background: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeAuthor {
    pub id: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomTheme {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub spec: RoomThemeSpec,
    #[serde(default)]
    pub published: bool,
    #[serde(default)]
    pub price: u64,
    #[serde(default)]
    pub owned: bool,
    #[serde(default)]
    pub author_id: String,
    #[serde(default)]
    pub author: Option<ThemeAuthor>,
    #[serde(default)]
    pub likes: u64,
    #[serde(default)]
    pub liked: bool,
    #[serde(default)]
    pub uses: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkshopSort {
    Popular,
    Liked,
    Recent,
    Trending,
}

impl WorkshopSort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Popular => "popular",
            Self::Liked => "liked",
            Self::Recent => "recent",
            Self::Trending => "trending",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Popular => "Mais usados",
            Self::Liked => "Mais curtidos",
            Self::Recent => "Recentes",
            Self::Trending => "Em alta",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkshopPriceFilter {
    All,
    Free,
    Paid,
}

impl WorkshopPriceFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Free => "free",
            Self::Paid => "paid",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Free => "Gratuitos",
            Self::Paid => "Pagos",
        }
    }
}

pub enum ThemesEvent {
    WorkshopLoaded(Result<Vec<RoomTheme>, String>),
    MineLoaded(Result<Vec<RoomTheme>, String>),
    OwnedLoaded(Result<Vec<RoomTheme>, String>),
    ActiveThemeLoaded(Option<RoomTheme>),
    AppliedPersonal(Result<Option<String>, String>),
    Liked { id: String, res: Result<(bool, u64), String> },
    Bought { id: String, res: Result<(), String> },
    Saved(Result<RoomTheme, String>),
    Deleted { id: String, res: Result<(), String> },
}

pub fn parse_hex_color32(hex: &str) -> Option<egui::Color32> {
    let clean = hex.trim().strip_prefix('#')?;
    if clean.len() == 3 {
        let b = clean.as_bytes();
        let hex_nibble = |c: u8| -> Option<u8> {
            match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                b'A'..=b'F' => Some(c - b'A' + 10),
                _ => None,
            }
        };
        let r = hex_nibble(b[0])? * 17;
        let g = hex_nibble(b[1])? * 17;
        let bl = hex_nibble(b[2])? * 17;
        Some(egui::Color32::from_rgb(r, g, bl))
    } else if clean.len() == 6 || clean.len() == 8 {
        let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
        let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
        let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
        if clean.len() == 8 {
            let a = u8::from_str_radix(&clean[6..8], 16).ok()?;
            Some(egui::Color32::from_rgba_unmultiplied(r, g, b, a))
        } else {
            Some(egui::Color32::from_rgb(r, g, b))
        }
    } else {
        None
    }
}

pub fn spawn_fetch_workshop(
    sort: WorkshopSort,
    query: String,
    price: WorkshopPriceFilter,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-themes-ws".into())
        .spawn(move || {
            let mut path = format!("/themes/workshop?sort={}&offset=0&limit=36", sort.as_str());
            let q = query.trim();
            if !q.is_empty() {
                path.push_str("&q=");
                path.push_str(&url_encode_component(q));
            }
            if price != WorkshopPriceFilter::All {
                path.push_str("&price=");
                path.push_str(price.as_str());
            }
            let res = request_json("GET", &path, token.as_deref(), None).and_then(|v| {
                serde_json::from_value::<Vec<RoomTheme>>(v.get("themes").cloned().unwrap_or(Value::Array(vec![])))
                    .map_err(|e| format!("Falha ao ler temas: {e}"))
            });
            let _ = tx.send(ThemesEvent::WorkshopLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_fetch_mine_and_owned(
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-themes-mine".into())
        .spawn(move || {
            let mine = request_json("GET", "/themes/mine", token.as_deref(), None).and_then(|v| {
                serde_json::from_value::<Vec<RoomTheme>>(v.get("themes").cloned().unwrap_or(Value::Array(vec![])))
                    .map_err(|e| format!("Falha ao ler meus temas: {e}"))
            });
            let _ = tx.send(ThemesEvent::MineLoaded(mine));
            let owned = request_json("GET", "/themes/owned", token.as_deref(), None).and_then(|v| {
                serde_json::from_value::<Vec<RoomTheme>>(v.get("themes").cloned().unwrap_or(Value::Array(vec![])))
                    .map_err(|e| format!("Falha ao ler comprados: {e}"))
            });
            let _ = tx.send(ThemesEvent::OwnedLoaded(owned));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_fetch_theme_by_id(
    id: String,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-theme-one".into())
        .spawn(move || {
            let path = format!("/themes/{}", url_encode_component(&id));
            let res = request_json("GET", &path, token.as_deref(), None)
                .ok()
                .and_then(|v| v.get("theme").cloned())
                .and_then(|t| serde_json::from_value::<RoomTheme>(t).ok());
            let _ = tx.send(ThemesEvent::ActiveThemeLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_apply_personal_theme(
    theme_id: Option<String>,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-theme-apply".into())
        .spawn(move || {
            let body = json!({ "themeId": theme_id });
            let res = request_json("POST", "/themes/apply", token.as_deref(), Some(&body))
                .map(|_| theme_id);
            let _ = tx.send(ThemesEvent::AppliedPersonal(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_like_theme(
    id: String,
    liked: bool,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-theme-like".into())
        .spawn(move || {
            let path = format!("/themes/{}/like", url_encode_component(&id));
            let body = json!({ "liked": liked });
            let res = request_json("POST", &path, token.as_deref(), Some(&body)).map(|v| {
                let l = v.get("liked").and_then(|x| x.as_bool()).unwrap_or(liked);
                let cnt = v.get("likes").and_then(|x| x.as_u64()).unwrap_or(0);
                (l, cnt)
            });
            let _ = tx.send(ThemesEvent::Liked { id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_buy_theme(
    id: String,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-theme-buy".into())
        .spawn(move || {
            let path = format!("/themes/{}/buy", url_encode_component(&id));
            let res = request_json("POST", &path, token.as_deref(), Some(&json!({}))).map(|_| ());
            let _ = tx.send(ThemesEvent::Bought { id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_save_theme(
    editing_id: Option<String>,
    name: String,
    description: String,
    spec: RoomThemeSpec,
    published: bool,
    price: u64,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-theme-save".into())
        .spawn(move || {
            let (method, path) = match editing_id {
                Some(ref id) => ("PATCH", format!("/themes/{}", url_encode_component(id))),
                None => ("POST", "/themes".to_string()),
            };
            let body = json!({
                "name": name.trim(),
                "description": description.trim(),
                "spec": spec,
                "published": published,
                "price": price,
            });
            let res = request_json(method, &path, token.as_deref(), Some(&body)).and_then(|v| {
                serde_json::from_value::<RoomTheme>(v.get("theme").cloned().unwrap_or(Value::Null))
                    .map_err(|e| format!("Falha ao salvar tema: {e}"))
            });
            let _ = tx.send(ThemesEvent::Saved(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_delete_theme(
    id: String,
    token: Option<String>,
    tx: mpsc::UnboundedSender<ThemesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-theme-del".into())
        .spawn(move || {
            let path = format!("/themes/{}", url_encode_component(&id));
            let res = request_json("DELETE", &path, token.as_deref(), None).map(|_| ());
            let _ = tx.send(ThemesEvent::Deleted { id, res });
            ctx.request_repaint();
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::parse_hex_color32;
    use egui::Color32;

    #[test]
    fn parses_3_6_8_digit_hex_colors() {
        assert_eq!(parse_hex_color32("#fff"), Some(Color32::from_rgb(255, 255, 255)));
        assert_eq!(parse_hex_color32("#6366f1"), Some(Color32::from_rgb(99, 102, 241)));
        assert_eq!(
            parse_hex_color32("#10101480"),
            Some(Color32::from_rgba_unmultiplied(16, 16, 20, 128))
        );
        assert_eq!(parse_hex_color32("invalid"), None);
    }
}

#[cfg(test)]
mod parse_real_tests {
    /// `GOLIVE_THEMES_JSON=<arquivo>` com a resposta de `/themes/workshop`: todo tema tem que ser lido.
    #[test]
    #[ignore]
    fn every_workshop_theme_parses() {
        let Ok(path) = std::env::var("GOLIVE_THEMES_JSON") else { return };
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for t in v["themes"].as_array().unwrap() {
            if let Err(e) = serde_json::from_value::<super::RoomTheme>(t.clone()) {
                panic!("{}: {e}", t["id"]);
            }
        }
    }
}
