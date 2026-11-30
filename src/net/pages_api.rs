//! Modificacao "Paginas do Go Live": Salas Publicas, Mapa de Salas, Chamados e Diretorio de Bots.
//!
//! Os formatos seguem a API: `GET /rooms` (`signaling.ts`, `roomsSnapshot`), `GET /groups/map`,
//! `GET /chamados` (`chamadoRoutes.ts`, `toWire`) e `GET /bots` (`groupRoutes.ts`).

use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::net::http_client::{request_json, url_encode_component};

/// `null` vira o valor padrao (um campo nulo nao derruba a lista inteira).
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomLocation {
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lng: f64,
    #[serde(default)]
    pub label: Option<String>,
}

/// Uma sala de `rooms`: `{ handle, peopleCount, micCount, screenCount, cameraCount, location, description, category }`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicRoomItem {
    #[serde(default, alias = "handle")]
    pub name: String,
    #[serde(default, deserialize_with = "nullable")]
    pub description: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default, alias = "peopleCount", alias = "members", alias = "count")]
    pub user_count: u64,
    #[serde(default)]
    pub mic_count: u64,
    #[serde(default)]
    pub screen_count: u64,
    #[serde(default)]
    pub camera_count: u64,
    #[serde(default)]
    pub video_source_count: u64,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub member_limit: Option<u32>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default)]
    pub capture_protected: bool,
    #[serde(default)]
    pub owner_name: Option<String>,
    #[serde(default)]
    pub location: Option<RoomLocation>,
}

/// Uma sala de voz de grupo publico (`groupRooms`): `{ handle, peopleCount, group: {id, name}, channel: {name} }`.
#[derive(Debug, Clone, Default)]
pub struct PublicGroupRoomItem {
    pub room_name: String,
    pub group_id: String,
    pub group_name: String,
    pub group_icon: Option<String>,
    pub channel_name: Option<String>,
    pub user_count: u64,
    pub mic_count: u64,
    pub screen_count: u64,
}

fn s_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn group_room_from(v: &Value) -> Option<PublicGroupRoomItem> {
    let group = v.get("group")?;
    Some(PublicGroupRoomItem {
        room_name: s_of(v, "handle"),
        group_id: s_of(group, "id"),
        group_name: s_of(group, "name"),
        group_icon: group.get("iconUrl").and_then(|x| x.as_str()).map(str::to_string),
        channel_name: v.get("channel").and_then(|c| c.get("name")).and_then(|x| x.as_str()).map(str::to_string),
        user_count: v.get("peopleCount").and_then(|x| x.as_u64()).unwrap_or(0),
        mic_count: v.get("micCount").and_then(|x| x.as_u64()).unwrap_or(0),
        screen_count: v.get("screenCount").and_then(|x| x.as_u64()).unwrap_or(0),
    })
    .filter(|g| !g.room_name.is_empty())
}

/// Um grupo no mapa (`/groups/map`): `{ id, name, memberCount, onlineCount, location: {lat, lng} }`.
#[derive(Debug, Clone, Default)]
pub struct GroupMapPin {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub lat: f64,
    pub lng: f64,
    pub location_label: Option<String>,
    pub count: u64,
    pub online: u64,
}

fn map_pin_from(v: &Value) -> Option<GroupMapPin> {
    let loc = v.get("location")?;
    Some(GroupMapPin {
        id: s_of(v, "id"),
        name: s_of(v, "name"),
        category: None,
        lat: loc.get("lat").and_then(|x| x.as_f64())?,
        lng: loc.get("lng").and_then(|x| x.as_f64())?,
        location_label: loc.get("label").and_then(|x| x.as_str()).map(str::to_string),
        count: v.get("memberCount").and_then(|x| x.as_u64()).unwrap_or(0),
        online: v.get("onlineCount").and_then(|x| x.as_u64()).unwrap_or(0),
    })
}

/// Quem chama e quem disse "to dentro" (`WireUser`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChamadoUser {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChamadoLivePerson {
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChamadoLive {
    #[serde(default)]
    pub people_count: u64,
    #[serde(default)]
    pub people: Vec<ChamadoLivePerson>,
}

/// Um chamado (`toWire`): tipo (play/watch/talk/study), o que vai rolar, frase, vagas (0 = sem
/// limite), quem chama, quem vai, a sala (so enquanto aberto) e quem ja esta nela.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChamadoItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default, deserialize_with = "nullable")]
    pub what: String,
    #[serde(default, deserialize_with = "nullable")]
    pub note: String,
    #[serde(default)]
    pub slots: u64,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub expires_at: u64,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub author: Option<ChamadoUser>,
    #[serde(default)]
    pub going: Vec<ChamadoUser>,
    #[serde(default)]
    pub going_count: u64,
    #[serde(default)]
    pub live: Option<ChamadoLive>,
}

impl ChamadoItem {
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }
    pub fn author_id(&self) -> &str {
        self.author.as_ref().map(|a| a.id.as_str()).unwrap_or("")
    }
    pub fn author_name(&self) -> &str {
        self.author.as_ref().map(|a| a.display_name.as_str()).unwrap_or("")
    }
    pub fn im_going(&self, me: &str) -> bool {
        !me.is_empty() && self.going.iter().any(|u| u.id == me)
    }
    /// `chamadoSpotsLeft`: vagas que sobram (o autor conta como uma), `None` sem limite.
    pub fn spots_left(&self) -> Option<u64> {
        (self.slots > 0).then(|| self.slots.saturating_sub(1 + self.going_count))
    }
    /// `chamadoFull`: a sala ja tem tanta gente quanto as vagas.
    pub fn full(&self) -> bool {
        self.slots > 0 && self.live.as_ref().map_or(0, |l| l.people_count) >= self.slots
    }
}

/// Um bot do diretorio: `{ id, username, displayName, avatarUrl, bio, flags, groupCount, online }`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotItem {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub username: String,
    #[serde(default, deserialize_with = "nullable")]
    pub display_name: String,
    #[serde(default, alias = "bio")]
    pub description: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub commands_count: u64,
    #[serde(default, alias = "groupCount")]
    pub rooms_count: u64,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub verified: bool,
}

pub enum PagesEvent {
    RoomsLoaded(Result<(Vec<PublicRoomItem>, Vec<PublicGroupRoomItem>), String>),
    MapLoaded(Result<(Vec<PublicRoomItem>, Vec<GroupMapPin>), String>),
    ChamadosLoaded(Result<Vec<ChamadoItem>, String>),
    /// `Ok(Some(handle))` quando um chamado novo foi aberto (o autor entra na sala dele).
    ChamadoMutated(Result<Option<String>, String>),
    ChamadoReported(Result<(), String>),
    BotsLoaded(Result<(Vec<BotItem>, u64, bool, bool), String>),
    BotInstalled(Result<String, String>),
}

pub fn spawn_fetch_rooms(token: Option<String>, tx: mpsc::UnboundedSender<PagesEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-pages-rooms".into())
        .spawn(move || {
            let res = request_json("GET", "/rooms", token.as_deref(), None).and_then(|v| {
                let rooms: Vec<PublicRoomItem> = serde_json::from_value(
                    v.get("rooms").cloned().unwrap_or_else(|| json!([])),
                )
                .map_err(|e| format!("Falha ao ler salas: {e}"))?;
                let group_rooms = v
                    .get("groupRooms")
                    .and_then(|g| g.as_array())
                    .map(|a| a.iter().filter_map(group_room_from).collect())
                    .unwrap_or_default();
                Ok((rooms, group_rooms))
            });
            let _ = tx.send(PagesEvent::RoomsLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_fetch_map(token: Option<String>, tx: mpsc::UnboundedSender<PagesEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-pages-map".into())
        .spawn(move || {
            let rooms_res = request_json("GET", "/rooms", token.as_deref(), None).and_then(|v| {
                serde_json::from_value::<Vec<PublicRoomItem>>(
                    v.get("rooms").cloned().unwrap_or_else(|| json!([])),
                )
                .map_err(|e| format!("Falha ao ler salas no mapa: {e}"))
            });
            let groups = request_json("GET", "/groups/map", token.as_deref(), None)
                .ok()
                .and_then(|v| v.get("groups").and_then(|g| g.as_array()).map(|a| a.iter().filter_map(map_pin_from).collect()))
                .unwrap_or_default();
            let _ = tx.send(PagesEvent::MapLoaded(rooms_res.map(|r| (r, groups))));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_fetch_chamados(token: Option<String>, tx: mpsc::UnboundedSender<PagesEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-pages-chamados".into())
        .spawn(move || {
            let res = request_json("GET", "/chamados", token.as_deref(), None).and_then(|v| {
                let arr = v.get("chamados").cloned().unwrap_or_else(|| json!([]));
                serde_json::from_value::<Vec<ChamadoItem>>(arr).map_err(|e| format!("Falha ao ler chamados: {e}"))
            });
            let _ = tx.send(PagesEvent::ChamadosLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

/// `POST /chamados` com `{ kind, what, note, slots, durationMin }`; responde com o chamado (e a sala).
#[allow(clippy::too_many_arguments)]
pub fn spawn_create_chamado(
    kind: String,
    what: String,
    note: String,
    slots: u64,
    duration_min: u64,
    token: String,
    tx: mpsc::UnboundedSender<PagesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-chamado-new".into())
        .spawn(move || {
            let body = json!({
                "kind": kind,
                "what": what.trim(),
                "note": note.trim(),
                "slots": slots,
                "durationMin": duration_min,
            });
            let res = request_json("POST", "/chamados", Some(&token), Some(&body)).map(|v| {
                v.get("chamado")
                    .unwrap_or(&v)
                    .get("handle")
                    .and_then(|h| h.as_str())
                    .map(str::to_string)
            });
            let _ = tx.send(PagesEvent::ChamadoMutated(res));
            ctx.request_repaint();
        })
        .ok();
}

/// `PUT /chamados/:id/going` com `{ going: true|false }`.
pub fn spawn_toggle_chamado_going(
    id: String,
    going: bool,
    token: String,
    tx: mpsc::UnboundedSender<PagesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-chamado-go".into())
        .spawn(move || {
            let path = format!("/chamados/{}/going", url_encode_component(&id));
            let res = request_json("PUT", &path, Some(&token), Some(&json!({ "going": going }))).map(|_| None);
            let _ = tx.send(PagesEvent::ChamadoMutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_end_chamado(
    id: String,
    token: String,
    tx: mpsc::UnboundedSender<PagesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-chamado-end".into())
        .spawn(move || {
            let path = format!("/chamados/{}/end", url_encode_component(&id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({}))).map(|_| None);
            let _ = tx.send(PagesEvent::ChamadoMutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_fetch_bots(
    query: String,
    sort: String,
    offset: u64,
    tx: mpsc::UnboundedSender<PagesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-pages-bots".into())
        .spawn(move || {
            let path = format!(
                "/bots?sort={}&q={}&offset={}&limit=24",
                url_encode_component(&sort),
                url_encode_component(query.trim()),
                offset
            );
            let res = request_json("GET", &path, None, None).and_then(|v| {
                let bots: Vec<BotItem> = serde_json::from_value(
                    v.get("bots").cloned().unwrap_or_else(|| json!([])),
                )
                .map_err(|e| format!("Falha ao ler bots: {e}"))?;
                let total = v.get("total").and_then(|x| x.as_u64()).unwrap_or(bots.len() as u64);
                let has_more = v.get("hasMore").and_then(|x| x.as_bool()).unwrap_or(false);
                Ok((bots, total, has_more, offset > 0))
            });
            let _ = tx.send(PagesEvent::BotsLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_report_chamado(
    id: String,
    reason: String,
    token: String,
    tx: mpsc::UnboundedSender<PagesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-chamado-report".into())
        .spawn(move || {
            let path = format!("/chamados/{}/report", url_encode_component(&id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "reason": reason.trim() }))).map(|_| ());
            let _ = tx.send(PagesEvent::ChamadoReported(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_install_bot_to_group(
    group_id: String,
    bot_id: String,
    token: String,
    tx: mpsc::UnboundedSender<PagesEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-bot-install".into())
        .spawn(move || {
            let path = format!("/groups/{}/bots", url_encode_component(&group_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "botId": bot_id })))
                .map(|_| "Bot adicionado ao grupo!".to_string());
            let _ = tx.send(PagesEvent::BotInstalled(res));
            ctx.request_repaint();
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::PublicRoomItem;

    #[test]
    fn parses_room_location_from_json() {
        let json = serde_json::json!({
            "name": "cafe-dev",
            "description": "Conversa",
            "userCount": 4,
            "location": { "lat": -23.55, "lng": -46.63, "label": "Sao Paulo" }
        });
        let item: PublicRoomItem = serde_json::from_value(json).expect("valid room");
        assert_eq!(item.name, "cafe-dev");
        assert_eq!(item.user_count, 4);
        assert_eq!(item.location.unwrap().label.as_deref(), Some("Sao Paulo"));
    }
}
