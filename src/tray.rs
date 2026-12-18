use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use zbus::blocking::Connection;
use zbus::message::Header;
use zbus::zvariant::OwnedValue;
use zbus::interface;

use crate::Message;

const WATCHER_BUS: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";

#[derive(Debug, Clone, PartialEq)]
pub enum TrayIcon {
    Image(iced::widget::image::Handle),
    Svg(iced::widget::svg::Handle),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrayItem {
    pub id: String,
    pub title: String,
    pub service: String,
    pub path: String,
    pub icon: Option<TrayIcon>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ItemAddr {
    service: String,
    path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum IconSource {
    Rgba {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    ImagePath(String),
    SvgPath(String),
}

impl IconSource {
    fn to_icon(&self) -> TrayIcon {
        match self {
            IconSource::Rgba {
                width,
                height,
                rgba,
            } => TrayIcon::Image(iced::widget::image::Handle::from_rgba(
                *width,
                *height,
                rgba.clone(),
            )),
            IconSource::ImagePath(path) => {
                TrayIcon::Image(iced::widget::image::Handle::from_path(path))
            }
            IconSource::SvgPath(path) => {
                TrayIcon::Svg(iced::widget::svg::Handle::from_path(path))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RawItem {
    addr: ItemAddr,
    id: String,
    title: String,
    icon: Option<IconSource>,
}

struct Watcher {
    items: Arc<Mutex<Vec<ItemAddr>>>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(
        &mut self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
    ) {
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let (service, path) = if service.starts_with('/') {
            (sender, service.to_string())
        } else {
            (
                service.to_string(),
                "/StatusNotifierItem".to_string(),
            )
        };
        if service.is_empty() {
            return;
        }
        let addr = ItemAddr { service, path };
        if let Ok(mut items) = self.items.lock() {
            if !items.contains(&addr) {
                items.push(addr);
            }
        }
    }

    fn register_status_notifier_host(&mut self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items
            .lock()
            .map(|items| items.iter().map(|item| item.service.clone()).collect())
            .unwrap_or_default()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

pub fn spawn_worker(tx: UnboundedSender<Message>) {
    thread::Builder::new()
        .name("tray".into())
        .spawn(move || run_tray(tx))
        .ok();
}

fn run_tray(tx: UnboundedSender<Message>) {
    let items = Arc::new(Mutex::new(Vec::<ItemAddr>::new()));

    let conn = loop {
        let watcher = Watcher {
            items: items.clone(),
        };
        match zbus::blocking::connection::Builder::session()
            .and_then(|builder| builder.name(WATCHER_BUS))
            .and_then(|builder| builder.serve_at(WATCHER_PATH, watcher))
            .and_then(|builder| builder.build())
        {
            Ok(conn) => break conn,
            Err(error) => {
                if tx.is_closed() {
                    return;
                }
                eprintln!(
                    "retushell: could not own {WATCHER_BUS} (another tray host running?): {error}"
                );
                thread::sleep(Duration::from_secs(3));
                if let Ok(conn) = Connection::session() {
                    // Somebody else owns the watcher; at least serve the connection.
                    drop(conn);
                }
            }
        }
    };

    let mut last_raw: Vec<RawItem> = Vec::new();
    let mut last_items: Vec<TrayItem> = Vec::new();
    let mut icon_cache: HashMap<(String, String), Option<IconSource>> = HashMap::new();
    let mut second: u64 = 0;

    loop {
        let addresses = items.lock().map(|items| items.clone()).unwrap_or_default();
        let mut raw_items = Vec::new();
        let mut dead = Vec::new();

        for addr in addresses {
            match fetch_item(&conn, &addr, &mut icon_cache) {
                Ok(raw) => raw_items.push(raw),
                Err(_) => dead.push(addr),
            }
        }

        if !dead.is_empty() {
            if let Ok(mut items) = items.lock() {
                items.retain(|addr| !dead.contains(addr));
            }
        }

        if raw_items != last_raw {
            let tray_items: Vec<TrayItem> = raw_items
                .iter()
                .map(|raw| TrayItem {
                    id: raw.id.clone(),
                    title: raw.title.clone(),
                    service: raw.addr.service.clone(),
                    path: raw.addr.path.clone(),
                    icon: raw.icon.as_ref().map(IconSource::to_icon),
                })
                .collect();
            if tray_items != last_items || raw_items != last_raw {
                let _ = tx.unbounded_send(Message::Tray(tray_items.clone()));
                last_items = tray_items;
            }
            last_raw = raw_items;
        }

        // Icon theme lookups can create new icon files in the meantime; periodically
        // clear the negative cache.
        if second % 30 == 0 {
            icon_cache.retain(|_, value| value.is_some());
        }
        second += 1;
        thread::sleep(Duration::from_secs(1));
    }
}

fn fetch_item(
    conn: &Connection,
    addr: &ItemAddr,
    icon_cache: &mut HashMap<(String, String), Option<IconSource>>,
) -> zbus::Result<RawItem> {
    let reply = conn.call_method(
        Some(addr.service.as_str()),
        addr.path.as_str(),
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &(ITEM_INTERFACE,),
    )?;
    let props: HashMap<String, OwnedValue> = reply.body().deserialize()?;

    let id = prop_string(&props, "Id")
        .or_else(|| prop_string(&props, "Title"))
        .unwrap_or_default();
    let title = prop_string(&props, "Title").unwrap_or_default();

    let icon = pixmap_from_props(&props).or_else(|| {
        let icon_name = prop_string(&props, "IconName")
            .filter(|name| !name.is_empty())
            .or_else(|| prop_string(&props, "AttentionIconName"))
            .unwrap_or_default();
        if icon_name.is_empty() {
            return None;
        }
        let theme_path = prop_string(&props, "IconThemePath").unwrap_or_default();
        let key = (icon_name, theme_path);
        icon_cache
            .entry(key)
            .or_insert_with_key(|(icon_name, theme_path)| {
                resolve_icon_file(icon_name, theme_path)
                    .map(|path| source_from_path(&path))
            })
            .clone()
    });

    Ok(RawItem {
        addr: addr.clone(),
        id,
        title,
        icon,
    })
}

fn prop_string(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let value = props.get(key)?.try_clone().ok()?;
    String::try_from(value).ok()
}

type Pixmap = (i32, i32, Vec<u8>);

fn pixmap_from_props(props: &HashMap<String, OwnedValue>) -> Option<IconSource> {
    let value = props.get("IconPixmap")?.try_clone().ok()?;
    let pixmaps: Vec<Pixmap> = Vec::try_from(value).ok()?;
    let best = pixmaps
        .into_iter()
        .filter(|(width, height, data)| {
            *width > 0
                && *height > 0
                && data.len() >= (*width as usize) * (*height as usize) * 4
        })
        .min_by_key(|(width, _, _)| {
            let width = *width as u32;
            if width >= 16 {
                (0u8, width - 16)
            } else {
                (1u8, 16 - width)
            }
        })?;

    let (width, height, data) = best;
    let width = width as u32;
    let height = height as u32;
    let pixel_count = (width as usize) * (height as usize);
    let mut rgba = Vec::with_capacity(pixel_count * 4);
    for pixel in data[..pixel_count * 4].chunks_exact(4) {
        // SNI IconPixmap is ARGB32 in network byte order.
        rgba.extend_from_slice(&[pixel[1], pixel[2], pixel[3], pixel[0]]);
    }
    Some(IconSource::Rgba {
        width,
        height,
        rgba,
    })
}

fn source_from_path(path: &Path) -> IconSource {
    let path = path.to_string_lossy().into_owned();
    if path.to_ascii_lowercase().ends_with(".svg") || path.to_ascii_lowercase().ends_with(".svgz") {
        IconSource::SvgPath(path)
    } else {
        IconSource::ImagePath(path)
    }
}

fn icon_roots(theme_path: &str) -> Vec<PathBuf> {
    let mut roots = Vec::new();

    for entry in theme_path.split(':').filter(|entry| !entry.is_empty()) {
        let path = PathBuf::from(entry);
        if path.join("icons").is_dir() {
            roots.push(path.join("icons"));
        }
        roots.push(path);
    }

    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join(".local/share/icons"));
        roots.push(home.join(".icons"));
        roots.push(home.join(".nix-profile/share/icons"));
    }
    if let Some(data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
        for entry in std::env::split_paths(&data_dirs) {
            if entry.join("icons").is_dir() {
                roots.push(entry.join("icons"));
            }
        }
    }
    roots.push(PathBuf::from("/run/current-system/sw/share/icons"));
    roots.push(PathBuf::from("/usr/local/share/icons"));
    roots.push(PathBuf::from("/usr/share/icons"));

    roots.retain(|root| root.is_dir());
    roots.dedup();
    roots
}

fn resolve_icon_file(icon_name: &str, theme_path: &str) -> Option<PathBuf> {
    let raw_path = Path::new(icon_name);
    if raw_path.is_absolute() && raw_path.is_file() {
        return Some(raw_path.to_path_buf());
    }

    let sizes = [
        "16x16", "22x22", "24x24", "32x32", "48x48", "64x64", "96x96", "128x128", "256x256",
        "scalable",
    ];
    let contexts = [
        "apps", "status", "tray", "panel", "devices", "places", "notifications", "actions",
    ];
    let extensions = ["png", "svg", "svgz"];

    for root in icon_roots(theme_path) {
        // theme_path can point directly at a theme directory or at a folder full
        // of icons rather than a full theme hierarchy.
        for ext in extensions {
            let direct = root.join(format!("{icon_name}.{ext}"));
            if direct.is_file() {
                return Some(direct);
            }
        }

        let mut theme_dirs = Vec::new();
        if root.join("index.theme").is_file() {
            theme_dirs.push(root.clone());
        } else if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && path.join("index.theme").is_file() {
                    theme_dirs.push(path);
                }
            }
        }

        for theme in theme_dirs {
            for size in sizes {
                for context in contexts {
                    for ext in extensions {
                        let candidate = theme
                            .join(size)
                            .join(context)
                            .join(format!("{icon_name}.{ext}"));
                        if candidate.is_file() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
    }

    // Last resort: shallow recursive search in each root.
    for root in icon_roots(theme_path) {
        if let Some(found) = find_file_recursive(&root, icon_name, &extensions, 4) {
            return Some(found);
        }
    }
    None
}

fn find_file_recursive(
    dir: &Path,
    icon_name: &str,
    extensions: &[&str],
    depth: usize,
) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            for ext in extensions {
                if name == format!("{icon_name}.{ext}") {
                    return Some(path);
                }
            }
        }
    }
    for subdir in subdirs {
        if let Some(found) = find_file_recursive(&subdir, icon_name, extensions, depth - 1) {
            return Some(found);
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub enum TrayClick {
    Primary,
    Secondary,
    ContextMenu,
}

pub fn activate(service: String, path: String, click: TrayClick) {
    thread::spawn(move || {
        let Ok(conn) = Connection::session() else {
            return;
        };
        let method = match click {
            TrayClick::Primary => "Activate",
            TrayClick::Secondary => "SecondaryActivate",
            TrayClick::ContextMenu => "ContextMenu",
        };
        let _ = conn.call_method(
            Some(service.as_str()),
            path.as_str(),
            Some(ITEM_INTERFACE),
            method,
            &(0i32, 0i32),
        );
    });
}
