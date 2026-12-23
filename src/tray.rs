use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use zbus::blocking::Connection;
use zbus::interface;
use zbus::message::Header;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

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
    pub menu: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    pub has_submenu: bool,
    pub toggle_state: Option<i32>,
    pub children: Vec<MenuItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ItemAddr {
    service: String,
    path: String,
}

#[derive(Debug, Clone, PartialEq)]
struct RawItem {
    addr: ItemAddr,
    id: String,
    title: String,
    icon: Option<TrayIcon>,
    menu: Option<String>,
}

struct Watcher {
    items: Arc<Mutex<Vec<ItemAddr>>>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&mut self, service: &str, #[zbus(header)] header: Header<'_>) {
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let (service, path) = if service.starts_with('/') {
            (sender, service.to_string())
        } else {
            (service.to_string(), "/StatusNotifierItem".to_string())
        };
        if service.is_empty() {
            return;
        }
        let addr = ItemAddr { service, path };
        if let Ok(mut items) = self.items.lock()
            && !items.contains(&addr)
        {
            items.push(addr);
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

    // Keep the StatusNotifierWatcher name on its own connection and thread.
    // If that connection drops, reacquire it without touching the item list
    // that drives the bar icons.
    let watcher_items = items.clone();
    let watcher_tx = tx.clone();
    thread::Builder::new()
        .name("tray-watcher".into())
        .spawn(move || run_watcher(watcher_items, watcher_tx))
        .ok();

    let mut connection: Option<Connection> = None;
    let mut cache: HashMap<ItemAddr, RawItem> = HashMap::new();
    let mut last_items: Vec<TrayItem> = Vec::new();
    let mut icon_cache: HashMap<(String, String), Option<TrayIcon>> = HashMap::new();
    let mut second: u64 = 0;

    loop {
        if connection.is_none() {
            connection = Connection::session().ok();
        }

        let addresses = items.lock().map(|items| items.clone()).unwrap_or_default();
        let mut raw_items = Vec::new();
        let mut dead = Vec::new();
        let mut connection_failed = false;

        if let Some(conn) = connection.as_ref() {
            for addr in &addresses {
                match fetch_item(conn, addr, &mut icon_cache) {
                    Ok(raw) => {
                        cache.insert(addr.clone(), raw.clone());
                        raw_items.push(raw);
                    }
                    Err(_) => match dbus_name_has_owner(conn, &addr.service) {
                        Some(true) => {
                            // Temporary failure while the app is still alive:
                            // keep showing the last known icon instead of
                            // making the tray item disappear.
                            if let Some(cached) = cache.get(addr) {
                                raw_items.push(cached.clone());
                            }
                        }
                        Some(false) => {
                            dead.push(addr.clone());
                        }
                        None => {
                            connection_failed = true;
                            if let Some(cached) = cache.get(addr) {
                                raw_items.push(cached.clone());
                            }
                        }
                    },
                }
                if connection_failed {
                    break;
                }
            }
        } else {
            connection_failed = true;
        }

        if connection_failed {
            // Keep cached icons on screen while the daemon connection restarts.
            raw_items = addresses
                .iter()
                .filter_map(|addr| cache.get(addr).cloned())
                .collect();
            connection = None;
        } else if !dead.is_empty() {
            if let Ok(mut items) = items.lock() {
                items.retain(|addr| !dead.contains(addr));
            }
            for addr in &dead {
                cache.remove(addr);
            }
        }

        let tray_items: Vec<TrayItem> = raw_items
            .iter()
            .map(|raw| TrayItem {
                id: raw.id.clone(),
                title: raw.title.clone(),
                service: raw.addr.service.clone(),
                path: raw.addr.path.clone(),
                icon: raw.icon.clone(),
                menu: raw.menu.clone(),
            })
            .collect();
        if tray_items != last_items {
            let _ = tx.unbounded_send(Message::Tray(tray_items.clone()));
            last_items = tray_items;
        }

        // Icon theme lookups can create new icon files in the meantime; periodically
        // clear the negative cache.
        if second.is_multiple_of(30) {
            icon_cache.retain(|_, value| value.is_some());
        }
        second += 1;
        thread::sleep(Duration::from_secs(1));
    }
}

fn run_watcher(items: Arc<Mutex<Vec<ItemAddr>>>, tx: UnboundedSender<Message>) {
    loop {
        if tx.is_closed() {
            return;
        }
        let watcher = Watcher {
            items: items.clone(),
        };
        let connection = match zbus::blocking::connection::Builder::session()
            .and_then(|builder| builder.name(WATCHER_BUS))
            .and_then(|builder| builder.serve_at(WATCHER_PATH, watcher))
            .and_then(|builder| builder.build())
        {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!(
                    "retushell: could not own {WATCHER_BUS} (another tray host running?): {error}"
                );
                thread::sleep(Duration::from_secs(3));
                continue;
            }
        };

        loop {
            thread::sleep(Duration::from_secs(2));
            if tx.is_closed() {
                return;
            }
            let unique_name = connection.unique_name().map(ToString::to_string);
            let owner = connection
                .call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "GetNameOwner",
                    &(WATCHER_BUS,),
                )
                .ok()
                .and_then(|reply| reply.body().deserialize::<String>().ok());
            if owner.is_none() || owner != unique_name {
                eprintln!("retushell: tray watcher connection lost; reacquiring");
                break;
            }
        }
    }
}

fn dbus_name_has_owner(conn: &Connection, name: &str) -> Option<bool> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .ok()?;
    reply.body().deserialize::<bool>().ok()
}

fn fetch_item(
    conn: &Connection,
    addr: &ItemAddr,
    icon_cache: &mut HashMap<(String, String), Option<TrayIcon>>,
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
    let menu = props.get("Menu").and_then(prop_object_path);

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
                resolve_icon_file(icon_name, theme_path).and_then(|path| source_from_path(&path))
            })
            .clone()
    });

    Ok(RawItem {
        addr: addr.clone(),
        id,
        title,
        icon,
        menu,
    })
}

fn prop_string(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let value = props.get(key)?.try_clone().ok()?;
    String::try_from(value).ok()
}

fn prop_object_path(value: &OwnedValue) -> Option<String> {
    let value = value.try_clone().ok()?;
    let path = OwnedObjectPath::try_from(value).ok()?;
    let path = path.to_string();
    (!path.is_empty() && path != "/").then_some(path)
}

type Pixmap = (i32, i32, Vec<u8>);

fn pixmap_from_props(props: &HashMap<String, OwnedValue>) -> Option<TrayIcon> {
    let (width, height, rgba) = pixmap_rgba_from_props(props)?;
    Some(TrayIcon::Image(iced::widget::image::Handle::from_rgba(
        width, height, rgba,
    )))
}

fn pixmap_rgba_from_props(props: &HashMap<String, OwnedValue>) -> Option<(u32, u32, Vec<u8>)> {
    let value = props.get("IconPixmap")?.try_clone().ok()?;
    let pixmaps: Vec<Pixmap> = Vec::try_from(value).ok()?;
    let best = pixmaps
        .into_iter()
        .filter(|(width, height, data)| {
            *width > 0 && *height > 0 && data.len() >= (*width as usize) * (*height as usize) * 4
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
    for pixel in data[..pixel_count * 4].as_chunks::<4>().0 {
        // SNI IconPixmap is ARGB32 in network byte order.
        rgba.extend_from_slice(&[pixel[1], pixel[2], pixel[3], pixel[0]]);
    }
    Some((width, height, rgba))
}

fn source_from_path(path: &Path) -> Option<TrayIcon> {
    let path_string = path.to_string_lossy().into_owned();
    if path_string.to_ascii_lowercase().ends_with(".svg")
        || path_string.to_ascii_lowercase().ends_with(".svgz")
    {
        return Some(TrayIcon::Svg(iced::widget::svg::Handle::from_path(
            path_string,
        )));
    }

    // Decode raster icons ourselves. iced_tiny_skia 0.14 panics if a lazily
    // loaded path image fails once and is then rendered again, so only hand it
    // fully validated RGBA data. Icons are cached as ready TrayIcons so their
    // handles keep stable ids across polling ticks.
    let decoded = ::image::open(path).ok()?.into_rgba8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    Some(TrayIcon::Image(iced::widget::image::Handle::from_rgba(
        width,
        height,
        decoded.into_raw(),
    )))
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
        "apps",
        "status",
        "tray",
        "panel",
        "devices",
        "places",
        "notifications",
        "actions",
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

pub fn fetch_menu(service: &str, menu_path: &str) -> Result<Vec<MenuItem>, String> {
    let connection = Connection::session().map_err(|error| error.to_string())?;
    let _ = connection.call_method(
        Some(service),
        menu_path,
        Some("com.canonical.dbusmenu"),
        "AboutToShow",
        &(0i32,),
    );

    let reply = connection
        .call_method(
            Some(service),
            menu_path,
            Some("com.canonical.dbusmenu"),
            "GetLayout",
            &(0i32, -1i32, Vec::<String>::new()),
        )
        .map_err(|error| error.to_string())?;
    let body = reply.body();
    type MenuLayout<'a> = (u32, (i32, HashMap<String, Value<'a>>, Vec<Value<'a>>));
    let (_revision, (root_id, properties, children)): MenuLayout<'_> =
        body.deserialize().map_err(|error| error.to_string())?;

    let mut parsed_properties = MenuProperties::default();
    for (key, value) in &properties {
        apply_menu_property(&mut parsed_properties, key, value);
    }
    let _ = root_id;
    let children: Vec<MenuItem> = children.iter().filter_map(parse_menu_node).collect();
    Ok(children)
}

#[derive(Default)]
struct MenuProperties {
    label: String,
    enabled: bool,
    visible: bool,
    separator: bool,
    has_children_display: bool,
    toggle_state: Option<i32>,
}

fn apply_menu_property(properties: &mut MenuProperties, key: &str, value: &Value<'_>) {
    let value = unwrap_value(value);
    match key {
        "label" => {
            if let Value::Str(text) = value {
                properties.label = clean_menu_label(text.as_str());
            }
        }
        "enabled" => {
            if let Value::Bool(flag) = value {
                properties.enabled = *flag;
            }
        }
        "visible" => {
            if let Value::Bool(flag) = value {
                properties.visible = *flag;
            }
        }
        "type" => {
            if let Value::Str(kind) = value {
                properties.separator = kind.as_str() == "separator";
            }
        }
        "children-display" => {
            if let Value::Str(display) = value {
                properties.has_children_display = display.as_str() == "submenu";
            }
        }
        "toggle-state" => {
            properties.toggle_state = match value {
                Value::I32(state) => Some(*state),
                Value::U32(state) => Some(*state as i32),
                Value::I64(state) => Some(*state as i32),
                Value::U64(state) => Some(*state as i32),
                _ => None,
            };
        }
        _ => {}
    }
}

fn parse_menu_node(value: &Value<'_>) -> Option<MenuItem> {
    let value = unwrap_value(value);
    let Value::Structure(structure) = value else {
        return None;
    };
    let fields = structure.fields();
    if fields.len() < 3 {
        return None;
    }
    let Value::I32(id) = unwrap_value(&fields[0]) else {
        return None;
    };
    let Value::Dict(dict) = unwrap_value(&fields[1]) else {
        return None;
    };

    let mut properties = MenuProperties {
        enabled: true,
        visible: true,
        ..MenuProperties::default()
    };
    for (key, value) in dict.iter() {
        if let Value::Str(key) = unwrap_value(key) {
            apply_menu_property(&mut properties, key.as_str(), value);
        }
    }

    let children: Vec<MenuItem> = match unwrap_value(&fields[2]) {
        Value::Array(array) => array
            .iter()
            .filter_map(|child| parse_menu_node(child))
            .collect(),
        _ => Vec::new(),
    };
    let has_submenu = properties.has_children_display || !children.is_empty();

    Some(MenuItem {
        id: *id,
        label: properties.label,
        enabled: properties.enabled,
        visible: properties.visible,
        separator: properties.separator,
        has_submenu,
        toggle_state: properties.toggle_state,
        children,
    })
}

fn unwrap_value<'a, 'b>(value: &'a Value<'b>) -> &'a Value<'b> {
    match value {
        Value::Value(inner) => unwrap_value(inner),
        other => other,
    }
}

fn clean_menu_label(label: &str) -> String {
    let mut result = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                result.push('_');
            }
        } else {
            result.push(character);
        }
    }
    result
}

pub fn menu_event(service: String, menu_path: String, item_id: i32) {
    thread::spawn(move || {
        let Ok(connection) = Connection::session() else {
            return;
        };
        let data = Value::from(0i32);
        if let Err(error) = connection.call_method(
            Some(service.as_str()),
            menu_path.as_str(),
            Some("com.canonical.dbusmenu"),
            "Event",
            &(item_id, "clicked", data, 0u32),
        ) {
            eprintln!("retushell: dbusmenu click on {service} failed: {error}");
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn menu_props(entries: &[(&str, Value<'static>)]) -> HashMap<String, Value<'static>> {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.try_clone().unwrap()))
            .collect()
    }

    #[test]
    fn parses_dbusmenu_submenu_and_properties() {
        let child_props = menu_props(&[
            ("label", Value::from("_Copy")),
            ("enabled", Value::from(true)),
            ("visible", Value::from(true)),
            ("toggle-state", Value::from(1i32)),
        ]);
        let child = Value::new((7i32, child_props, Vec::<Value<'static>>::new()));

        let separator_props = menu_props(&[
            ("type", Value::from("separator")),
            ("visible", Value::from(true)),
        ]);
        let separator = Value::new((8i32, separator_props, Vec::<Value<'static>>::new()));

        let parent_props = menu_props(&[
            ("label", Value::from("_File__Name")),
            ("enabled", Value::from(true)),
            ("visible", Value::from(true)),
            ("children-display", Value::from("submenu")),
        ]);
        let parent = Value::new((1i32, parent_props, vec![child, separator]));

        let parsed = parse_menu_node(&parent).expect("menu root");
        assert_eq!(parsed.id, 1);
        assert_eq!(parsed.label, "File_Name");
        assert!(parsed.enabled);
        assert!(parsed.has_submenu);
        assert_eq!(parsed.children.len(), 2);
        assert_eq!(parsed.children[0].label, "Copy");
        assert_eq!(parsed.children[0].toggle_state, Some(1));
        assert!(parsed.children[1].separator);
    }

    #[test]
    fn hidden_and_disabled_menu_items_are_preserved() {
        let props = menu_props(&[
            ("label", Value::from("Disabled")),
            ("enabled", Value::from(false)),
            ("visible", Value::from(false)),
        ]);
        let item = Value::new((3i32, props, Vec::<Value<'static>>::new()));
        let parsed = parse_menu_node(&item).expect("menu item");
        assert!(!parsed.enabled);
        assert!(!parsed.visible);
    }

    #[test]
    fn menu_labels_unescape_accelerators() {
        assert_eq!(clean_menu_label("_Open"), "Open");
        assert_eq!(clean_menu_label("Save __As"), "Save _As");
    }

    #[test]
    fn icon_pixmap_prefers_nearest_16px_and_converts_argb() {
        let small: Vec<u8> = [0xff, 0x10, 0x20, 0x30].repeat(4);
        let pixmaps: Vec<(i32, i32, Vec<u8>)> =
            vec![(2, 2, small), (1, 1, vec![0x80, 0xaa, 0xbb, 0xcc])];
        let owned: OwnedValue = Value::from(pixmaps).try_into().expect("owned pixmap list");
        let mut props = HashMap::new();
        props.insert("IconPixmap".to_string(), owned);
        let (width, height, rgba) = pixmap_rgba_from_props(&props).expect("pixmap");
        assert_eq!((width, height), (2, 2));
        assert_eq!(&rgba[..4], &[0x10, 0x20, 0x30, 0xff]);
    }

    #[test]
    fn invalid_raster_icon_is_rejected_before_rendering() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/art image.png");
        assert!(source_from_path(&path).is_none());

        let valid = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/valid.png");
        assert!(matches!(source_from_path(&valid), Some(TrayIcon::Image(_))));
    }
}
