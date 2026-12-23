use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

use crate::Message;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MprisInfo {
    pub bus_name: String,
    pub player: String,
    pub status: String,
    pub artist: String,
    pub title: String,
    pub album: String,
    pub art_url: Option<String>,
    pub track_id: Option<String>,
    pub shuffle: Option<bool>,
    pub loop_status: Option<String>,
    pub position_us: i64,
    pub length_us: Option<i64>,
    pub can_control: bool,
    pub can_go_next: bool,
    pub can_go_previous: bool,
}

impl MprisInfo {
    pub fn label(&self) -> Option<String> {
        let icon = match self.status.as_str() {
            "Playing" => "",
            "Paused" => "󰐊",
            _ => return None,
        };
        if self.artist.is_empty() {
            Some(format!("{icon} {}", self.title))
        } else {
            Some(format!("{icon} {} - {}", self.artist, self.title))
        }
    }

    pub fn status_icon(&self) -> &'static str {
        match self.status.as_str() {
            "Playing" => "",
            "Paused" => "󰐊",
            "Stopped" => "",
            _ => "?",
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self.status.as_str() {
            "Playing" => "Playing",
            "Paused" => "Paused",
            "Stopped" => "Stopped",
            _ => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MprisAction {
    PlayPause,
    Next,
    Previous,
}

impl MprisAction {
    fn method(self) -> &'static str {
        match self {
            MprisAction::PlayPause => "PlayPause",
            MprisAction::Next => "Next",
            MprisAction::Previous => "Previous",
        }
    }
}

pub fn spawn_worker(tx: UnboundedSender<Message>, selected: Arc<Mutex<Option<String>>>) {
    thread::Builder::new()
        .name("mpris".into())
        .spawn(move || {
            let mut last: Option<(Option<MprisInfo>, Vec<MprisInfo>)> = None;
            let mut preferred: Option<String> = None;
            let mut identities: HashMap<String, String> = HashMap::new();
            let mut connection: Option<Connection> = None;

            loop {
                if connection.is_none() {
                    connection = Connection::session().ok();
                }
                let selected_name = selected.lock().ok().and_then(|value| value.clone());
                let preferred_name = selected_name.as_deref().or(preferred.as_deref());
                let snapshot = match connection.as_ref() {
                    Some(conn) => match poll(conn, preferred_name, &mut identities) {
                        Ok(snapshot) => snapshot,
                        Err(_) => {
                            connection = None;
                            identities.clear();
                            (None, Vec::new())
                        }
                    },
                    None => (None, Vec::new()),
                };

                if selected_name.is_none() {
                    if let Some(info) = &snapshot.0 {
                        preferred = Some(info.bus_name.clone());
                    }
                } else if let Some(info) = &snapshot.0 {
                    preferred = Some(info.bus_name.clone());
                }

                if last.as_ref() != Some(&snapshot) {
                    let _ = tx.unbounded_send(Message::Mpris {
                        current: snapshot.0.clone(),
                        players: snapshot.1.clone(),
                    });
                    last = Some(snapshot);
                }
                thread::sleep(Duration::from_millis(500));
            }
        })
        .ok();
}

pub fn control(bus_name: String, action: MprisAction) {
    thread::spawn(move || {
        let Ok(connection) = Connection::session() else {
            return;
        };
        if let Err(error) = connection.call_method(
            Some(bus_name.as_str()),
            "/org/mpris/MediaPlayer2",
            Some("org.mpris.MediaPlayer2.Player"),
            action.method(),
            &(),
        ) {
            eprintln!(
                "retushell: mpris {} on {bus_name} failed: {error}",
                action.method()
            );
        }
    });
}

pub fn seek(bus_name: String, track_id: String, position_us: i64) {
    thread::spawn(move || {
        let Ok(connection) = Connection::session() else {
            return;
        };
        let Ok(track) = zbus::zvariant::ObjectPath::try_from(track_id.as_str()) else {
            eprintln!("retushell: mpris invalid track id {track_id}");
            return;
        };
        if let Err(error) = connection.call_method(
            Some(bus_name.as_str()),
            "/org/mpris/MediaPlayer2",
            Some("org.mpris.MediaPlayer2.Player"),
            "SetPosition",
            &(track, position_us),
        ) {
            eprintln!("retushell: mpris SetPosition on {bus_name} failed: {error}");
        }
    });
}

pub fn set_shuffle(bus_name: String, shuffle: bool) {
    thread::spawn(move || {
        let Ok(connection) = Connection::session() else {
            return;
        };
        let Ok(proxy) = Proxy::new(
            &connection,
            bus_name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        ) else {
            return;
        };
        if let Err(error) = proxy.set_property("Shuffle", shuffle) {
            eprintln!("retushell: mpris Shuffle on {bus_name} failed: {error}");
        }
    });
}

pub fn set_loop_status(bus_name: String, loop_status: String) {
    thread::spawn(move || {
        let Ok(connection) = Connection::session() else {
            return;
        };
        let Ok(proxy) = Proxy::new(
            &connection,
            bus_name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        ) else {
            return;
        };
        if let Err(error) = proxy.set_property("LoopStatus", loop_status.as_str()) {
            eprintln!("retushell: mpris LoopStatus on {bus_name} failed: {error}");
        }
    });
}

fn poll(
    conn: &Connection,
    preferred: Option<&str>,
    identities: &mut HashMap<String, String>,
) -> zbus::Result<(Option<MprisInfo>, Vec<MprisInfo>)> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn)?;
    let names = dbus.list_names()?;

    let mut ranked: Vec<((u8, u8), MprisInfo)> = Vec::new();
    for name in names {
        let name = name.as_str();
        if !name.starts_with("org.mpris.MediaPlayer2.")
            || name == "org.mpris.MediaPlayer2.playerctld"
        {
            continue;
        }

        let Ok(proxy) = Proxy::new(
            conn,
            name,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        ) else {
            continue;
        };

        let Ok(status) = proxy
            .get_property::<String>("PlaybackStatus")
            .or_else(|_| proxy.get_property::<String>("Status"))
        else {
            continue;
        };
        let priority = match status.as_str() {
            "Playing" => 0u8,
            "Paused" => 1u8,
            "Stopped" => 2u8,
            _ => continue,
        };

        let metadata = proxy
            .get_property::<HashMap<String, OwnedValue>>("Metadata")
            .unwrap_or_default();
        let artist = metadata
            .get("xesam:artist")
            .and_then(owned_to_string_list)
            .or_else(|| metadata.get("artist").and_then(owned_to_string_list))
            .map(|artists| artists.join(", "))
            .unwrap_or_default();
        let title = metadata
            .get("xesam:title")
            .and_then(owned_to_string)
            .or_else(|| metadata.get("title").and_then(owned_to_string))
            .unwrap_or_default();
        let album = metadata
            .get("xesam:album")
            .and_then(owned_to_string)
            .or_else(|| metadata.get("album").and_then(owned_to_string))
            .unwrap_or_default();
        let art_url = metadata
            .get("mpris:artUrl")
            .and_then(owned_to_string)
            .or_else(|| metadata.get("artUrl").and_then(owned_to_string))
            .filter(|url| !url.is_empty());
        let track_id = metadata
            .get("mpris:trackid")
            .and_then(owned_to_track_id)
            .or_else(|| metadata.get("trackid").and_then(owned_to_track_id));

        let length_us = metadata
            .get("mpris:length")
            .and_then(owned_to_i64)
            .or_else(|| metadata.get("length").and_then(owned_to_i64))
            .filter(|length| *length > 0);

        let raw_position = proxy
            .get_property::<i64>("Position")
            .or_else(|_| {
                proxy
                    .get_property::<u64>("Position")
                    .map(|position| position.min(i64::MAX as u64) as i64)
            })
            .unwrap_or(0);
        // Quantize to whole seconds so the worker only emits while a second
        // actually changes instead of on every poll.
        let position_us = raw_position.max(0) / 1_000_000 * 1_000_000;

        let can_control = proxy.get_property::<bool>("CanControl").unwrap_or(true);
        let can_go_next = proxy.get_property::<bool>("CanGoNext").unwrap_or(false);
        let can_go_previous = proxy
            .get_property::<bool>("CanGoPrevious")
            .unwrap_or(false);
        let shuffle = proxy.get_property::<bool>("Shuffle").ok();
        let loop_status = proxy.get_property::<String>("LoopStatus").ok();

        let player = identities
            .entry(name.to_string())
            .or_insert_with(|| player_identity(conn, name))
            .clone();

        let info = MprisInfo {
            bus_name: name.to_string(),
            player,
            status,
            artist,
            title,
            album,
            art_url,
            track_id,
            shuffle,
            loop_status,
            position_us,
            length_us,
            can_control,
            can_go_next,
            can_go_previous,
        };

        let tie = u8::from(preferred != Some(name));
        ranked.push(((priority, tie), info));
    }

    ranked.sort_by_key(|(rank, _)| *rank);
    let players: Vec<MprisInfo> = ranked.iter().map(|(_, info)| info.clone()).collect();
    let current = players.first().cloned();
    Ok((current, players))
}

fn player_identity(conn: &Connection, bus_name: &str) -> String {
    let identity = Proxy::new(
        conn,
        bus_name,
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2",
    )
    .ok()
    .and_then(|proxy| proxy.get_property::<String>("Identity").ok())
    .map(|identity| identity.trim().to_string())
    .filter(|identity| !identity.is_empty());

    identity.unwrap_or_else(|| friendly_player_name(bus_name))
}

fn friendly_player_name(bus_name: &str) -> String {
    let suffix = bus_name
        .strip_prefix("org.mpris.MediaPlayer2.")
        .unwrap_or(bus_name);
    let base = suffix.split('.').next().unwrap_or(suffix);
    let base = base.strip_suffix("_wrapper").unwrap_or(base);
    let mut chars = base.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Media player".to_string(),
    }
}

fn owned_to_string(value: &OwnedValue) -> Option<String> {
    String::try_from(value.try_clone().ok()?).ok()
}

fn owned_to_string_list(value: &OwnedValue) -> Option<Vec<String>> {
    let value = value.try_clone().ok()?;
    Vec::<String>::try_from(value).ok()
}

fn owned_to_i64(value: &OwnedValue) -> Option<i64> {
    let value = value.try_clone().ok()?;
    i64::try_from(value.try_clone().ok()?)
        .ok()
        .or_else(|| u64::try_from(value).ok().and_then(|number| i64::try_from(number).ok()))
}

fn owned_to_track_id(value: &OwnedValue) -> Option<String> {
    let value = value.try_clone().ok()?;
    if let Ok(path) = zbus::zvariant::OwnedObjectPath::try_from(value.try_clone().ok()?) {
        return Some(path.to_string());
    }
    String::try_from(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_names_are_readable() {
        assert_eq!(
            friendly_player_name("org.mpris.MediaPlayer2.firefox.instance_1_211"),
            "Firefox"
        );
        assert_eq!(
            friendly_player_name("org.mpris.MediaPlayer2.TelegramDesktop._77c07b"),
            "TelegramDesktop"
        );
    }

    #[test]
    fn status_helpers() {
        let mut info = MprisInfo {
            bus_name: "org.mpris.MediaPlayer2.test".into(),
            player: "Test".into(),
            status: "Playing".into(),
            artist: "Artist".into(),
            title: "Title".into(),
            album: String::new(),
            art_url: None,
            track_id: None,
            shuffle: None,
            loop_status: None,
            position_us: 0,
            length_us: None,
            can_control: true,
            can_go_next: true,
            can_go_previous: true,
        };
        assert_eq!(info.label().as_deref(), Some(" Artist - Title"));
        info.status = "Stopped".into();
        assert_eq!(info.label(), None);
        assert_eq!(info.status_label(), "Stopped");
    }
}
