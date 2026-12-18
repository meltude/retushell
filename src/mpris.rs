use std::collections::HashMap;
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

use crate::Message;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MprisInfo {
    pub status: String,
    pub artist: String,
    pub title: String,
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
}

pub fn spawn_worker(tx: UnboundedSender<Message>) {
    thread::Builder::new()
        .name("mpris".into())
        .spawn(move || {
            let mut last: Option<Option<MprisInfo>> = None;
            // `Some(None)` means "we already reported no player".
            let mut connection: Option<Connection> = None;
            loop {
                if connection.is_none() {
                    connection = Connection::session().ok();
                }
                let info: Option<MprisInfo> = match connection.as_ref() {
                    Some(conn) => match poll(conn) {
                        Ok(info) => info,
                        Err(_) => {
                            connection = None;
                            None
                        }
                    },
                    None => None,
                };
                if last.as_ref() != Some(&info) {
                    let _ = tx.unbounded_send(Message::Mpris(info.clone()));
                    last = Some(info);
                }
                thread::sleep(Duration::from_millis(750));
            }
        })
        .ok();
}

fn poll(conn: &Connection) -> zbus::Result<Option<MprisInfo>> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn)?;
    let names = dbus.list_names()?;

    let mut best: Option<(u8, MprisInfo)> = None;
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

        let info = MprisInfo {
            status,
            artist,
            title,
        };
        if info.status == "Stopped" {
            continue;
        }

        if best.as_ref().is_none_or(|(best_priority, _)| priority < *best_priority) {
            best = Some((priority, info));
        }
        if priority == 0 {
            break;
        }
    }

    Ok(best.map(|(_, info)| info))
}

fn owned_to_string(value: &OwnedValue) -> Option<String> {
    String::try_from(value.try_clone().ok()?).ok()
}

fn owned_to_string_list(value: &OwnedValue) -> Option<Vec<String>> {
    let value = value.try_clone().ok()?;
    Vec::<String>::try_from(value).ok()
}
