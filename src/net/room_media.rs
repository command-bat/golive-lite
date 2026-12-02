//! Modificacao "Midia da Sala (Musica e Fontes de Video)" (`mod_midia_sala`):
//! Parser de links YouTube/Twitch/Kick, payloads WS sincronizados e extrapolacao de relogio.

use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMediaUrl {
    pub kind: String, // "youtube" | "twitch" | "kick"
    pub video_id: String,
    pub playlist_id: Option<String>,
}

pub fn parse_video_source_url(raw: &str) -> Option<ParsedMediaUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let url = url::Url::parse(trimmed).ok().or_else(|| {
        if trimmed.contains('.') {
            url::Url::parse(&format!("https://{trimmed}")).ok()
        } else {
            None
        }
    })?;

    let host = url.host_str()?.to_ascii_lowercase();
    if host.contains("youtu.be") {
        let vid = url.path().trim_matches('/').split('/').next()?.trim();
        if vid.is_empty() {
            return None;
        }
        let playlist_id = url
            .query_pairs()
            .find(|(k, _)| k == "list")
            .map(|(_, v)| v.to_string())
            .filter(|s| !s.is_empty());
        return Some(ParsedMediaUrl {
            kind: "youtube".into(),
            video_id: vid.into(),
            playlist_id,
        });
    }

    if host.contains("youtube.com") || host.contains("youtube-nocookie.com") {
        let mut vid = url
            .query_pairs()
            .find(|(k, _)| k == "v")
            .map(|(_, v)| v.to_string())
            .filter(|s| !s.is_empty());
        let playlist_id = url
            .query_pairs()
            .find(|(k, _)| k == "list")
            .map(|(_, v)| v.to_string())
            .filter(|s| !s.is_empty());
        if vid.is_none() {
            let segs: Vec<&str> = url.path().trim_matches('/').split('/').collect();
            if segs.len() >= 2 && matches!(segs[0], "live" | "shorts" | "embed") {
                vid = Some(segs[1].to_string());
            }
        }
        if vid.is_none() && playlist_id.is_some() {
            vid = playlist_id.clone();
        }
        let video_id = vid?;
        return Some(ParsedMediaUrl {
            kind: "youtube".into(),
            video_id,
            playlist_id,
        });
    }

    if host.contains("twitch.tv") {
        let ch = url.path().trim_matches('/').split('/').next()?.trim();
        if ch.is_empty() {
            return None;
        }
        return Some(ParsedMediaUrl {
            kind: "twitch".into(),
            video_id: ch.to_string(),
            playlist_id: None,
        });
    }

    if host.contains("kick.com") {
        let ch = url.path().trim_matches('/').split('/').next()?.trim();
        if ch.is_empty() {
            return None;
        }
        return Some(ParsedMediaUrl {
            kind: "kick".into(),
            video_id: ch.to_string(),
            playlist_id: None,
        });
    }

    None
}

pub fn extrapolate_position_seconds(
    base_pos: f64,
    playing: bool,
    playback_rate: f64,
    updated_at_ms: u64,
    server_clock_offset_ms: i64,
) -> f64 {
    if !playing || updated_at_ms == 0 {
        return base_pos.max(0.0);
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
        + server_clock_offset_ms;
    let elapsed = ((now_ms - updated_at_ms as i64).max(0) as f64) / 1000.0;
    let rate = if playback_rate > 0.1 { playback_rate } else { 1.0 };
    (base_pos + elapsed * rate).max(0.0)
}

pub fn external_watch_url(kind: &str, video_id: &str) -> String {
    match kind {
        "twitch" => format!("https://www.twitch.tv/{video_id}"),
        "kick" => format!("https://kick.com/{video_id}"),
        _ => format!("https://www.youtube.com/watch?v={video_id}"),
    }
}

/// O link que o servidor le (`msg.url`): ele mesmo tira o id do video/playlist/canal.
pub fn canonical_url(parsed: &ParsedMediaUrl) -> String {
    match (parsed.kind.as_str(), parsed.playlist_id.as_deref()) {
        ("youtube", Some(list)) if parsed.video_id.is_empty() || parsed.video_id == list => {
            format!("https://www.youtube.com/playlist?list={list}")
        }
        ("youtube", Some(list)) => format!("https://www.youtube.com/watch?v={}&list={list}", parsed.video_id),
        (kind, _) => external_watch_url(kind, &parsed.video_id),
    }
}

pub fn ws_music_set(parsed: &ParsedMediaUrl, title: Option<String>) -> Value {
    ws_music_set_with_mode(parsed, title, "owner")
}

pub fn ws_music_set_with_mode(parsed: &ParsedMediaUrl, title: Option<String>, control_mode: &str) -> Value {
    json!({
        "type": "music-set",
        "kind": parsed.kind,
        "url": canonical_url(parsed),
        "videoId": parsed.video_id,
        "title": title.unwrap_or_else(|| format!("Música ({})", parsed.video_id)),
        "controlMode": control_mode,
    })
}

pub fn ws_music_control_mode(mode: &str) -> Value {
    json!({ "type": "music-control-mode", "controlMode": mode })
}

pub fn ws_music_set_queue(tracks: Vec<Value>, control_mode: &str) -> Value {
    json!({
        "type": "music-set-queue",
        "tracks": tracks,
        "controlMode": control_mode,
    })
}

pub fn ws_music_queue_add_url(url: &str, title: Option<&str>) -> Value {
    let mut obj = json!({ "type": "music-queue-add", "url": url });
    if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
        obj["title"] = json!(t);
    }
    obj
}

pub fn ws_music_queue_add_tracks(tracks: Vec<Value>) -> Value {
    json!({ "type": "music-queue-add", "tracks": tracks })
}

pub fn ws_music_queue_remove(track_id: &str) -> Value {
    json!({ "type": "music-queue-remove", "trackId": track_id })
}

pub fn ws_music_queue_move(track_id: &str, index: usize) -> Value {
    json!({ "type": "music-queue-move", "trackId": track_id, "index": index })
}

pub fn ws_music_queue_play(music_id: &str, track_id: &str) -> Value {
    json!({ "type": "music-queue-play", "id": music_id, "trackId": track_id })
}

pub fn ws_music_queue_shuffle(shuffle: bool) -> Value {
    json!({ "type": "music-queue-shuffle", "shuffle": shuffle })
}

pub fn spawn_import_spotify_playlist(
    url: String,
    token: Option<String>,
    tx: std::sync::mpsc::Sender<Result<Vec<Value>, String>>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-spotify-import".into())
        .spawn(move || {
            let res = crate::net::http_client::request_json(
                "POST",
                "/music/import/spotify",
                token.as_deref(),
                Some(&json!({ "url": url.trim() })),
            )
            .and_then(|v| {
                v.get("tracks")
                    .and_then(|t| t.as_array())
                    .cloned()
                    .ok_or_else(|| "Nenhuma faixa encontrada na playlist.".to_string())
            });
            let _ = tx.send(res);
            ctx.request_repaint();
        })
        .ok();
}

pub fn ws_music_state(id: &str, playing: bool, position_seconds: f64, playback_rate: f64) -> Value {
    json!({
        "type": "music-state",
        "id": id,
        "playing": playing,
        "positionSeconds": position_seconds.max(0.0),
        "playbackRate": playback_rate,
    })
}

pub fn ws_music_clear() -> Value {
    json!({ "type": "music-clear" })
}

pub fn ws_video_source_add(parsed: &ParsedMediaUrl, control_mode: &str) -> Value {
    json!({
        "type": "video-source-add",
        "kind": parsed.kind,
        "url": canonical_url(parsed),
        "videoId": parsed.video_id,
        "playlistId": parsed.playlist_id,
        "controlMode": control_mode,
    })
}

pub fn ws_video_source_state_with_playlist(
    id: &str,
    playing: bool,
    position_seconds: f64,
    playback_rate: f64,
    playlist_index: Option<u32>,
) -> Value {
    let mut obj = json!({
        "type": "video-source-state",
        "id": id,
        "playing": playing,
        "positionSeconds": position_seconds.max(0.0),
        "playbackRate": playback_rate,
    });
    if let Some(idx) = playlist_index {
        obj["playlistIndex"] = json!(idx);
    }
    obj
}

pub fn ws_video_source_state(id: &str, playing: bool, position_seconds: f64, playback_rate: f64) -> Value {
    ws_video_source_state_with_playlist(id, playing, position_seconds, playback_rate, None)
}

pub fn ws_video_source_control_mode(id: &str, control_mode: &str) -> Value {
    json!({
        "type": "video-source-control-mode",
        "id": id,
        "controlMode": control_mode,
    })
}

pub fn ws_video_source_remove(id: &str) -> Value {
    json!({ "type": "video-source-remove", "id": id })
}

#[cfg(test)]
mod tests {
    use super::parse_video_source_url;

    #[test]
    fn parses_youtube_twitch_and_kick_urls() {
        let yt = parse_video_source_url("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(yt.kind, "youtube");
        assert_eq!(yt.video_id, "dQw4w9WgXcQ");

        let ytpl = parse_video_source_url("https://www.youtube.com/watch?v=abc123&list=PL999").unwrap();
        assert_eq!(ytpl.kind, "youtube");
        assert_eq!(ytpl.video_id, "abc123");
        assert_eq!(ytpl.playlist_id.as_deref(), Some("PL999"));

        let tw = parse_video_source_url("https://twitch.tv/gaules").unwrap();
        assert_eq!(tw.kind, "twitch");
        assert_eq!(tw.video_id, "gaules");

        let kk = parse_video_source_url("https://kick.com/xqc").unwrap();
        assert_eq!(kk.kind, "kick");
        assert_eq!(kk.video_id, "xqc");
    }
}
