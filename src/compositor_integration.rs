use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use serde::Deserialize;
use serde_json::Value;

use crate::Message;

const RUN_COMMAND: u32 = 0;
const GET_WORKSPACES: u32 = 1;
const SUBSCRIBE: u32 = 2;
const GET_TREE: u32 = 4;
const GET_BINDING_STATE: u32 = 12;
const GET_INPUTS: u32 = 100;

const EVENT_WORKSPACE: u32 = 0x8000_0000;
const EVENT_MODE: u32 = 0x8000_0002;
const EVENT_WINDOW: u32 = 0x8000_0003;
const EVENT_INPUT: u32 = 0x8000_0015;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub name: String,
    pub output: String,
    pub focused: bool,
    pub visible: bool,
    pub urgent: bool,
}

#[derive(Debug, Deserialize)]
struct RawWorkspace {
    #[serde(default)]
    name: String,
    #[serde(default)]
    output: String,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    visible: bool,
    #[serde(default)]
    urgent: bool,
}

struct Ipc {
    stream: UnixStream,
}

impl Ipc {
    fn connect() -> io::Result<Self> {
        let path = sway_socket()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "SWAYSOCK is not set"))?;
        let stream = UnixStream::connect(path)?;
        Ok(Self { stream })
    }

    fn write_message(&mut self, ty: u32, payload: &[u8]) -> io::Result<()> {
        let mut header = [0u8; 14];
        header[..6].copy_from_slice(b"i3-ipc");
        header[6..10].copy_from_slice(&(payload.len() as u32).to_ne_bytes());
        header[10..14].copy_from_slice(&ty.to_ne_bytes());
        self.stream.write_all(&header)?;
        self.stream.write_all(payload)?;
        self.stream.flush()
    }

    fn read_message(&mut self) -> io::Result<(u32, Vec<u8>)> {
        let mut header = [0u8; 14];
        self.stream.read_exact(&mut header)?;
        if &header[..6] != b"i3-ipc" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid sway IPC magic",
            ));
        }
        let len = u32::from_ne_bytes(header[6..10].try_into().unwrap()) as usize;
        let ty = u32::from_ne_bytes(header[10..14].try_into().unwrap());
        let mut payload = vec![0u8; len];
        self.stream.read_exact(&mut payload)?;
        Ok((ty, payload))
    }

    fn request(&mut self, ty: u32, payload: &str) -> io::Result<Value> {
        self.write_message(ty, payload.as_bytes())?;
        loop {
            let (reply_ty, body) = self.read_message()?;
            if reply_ty & 0x8000_0000 != 0 {
                // Subscription events have their own connection; receiving one
                // here means the connection state is out of sync.
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "received sway event on request connection",
                ));
            }
            if reply_ty != ty {
                continue;
            }
            return serde_json::from_slice(&body)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
        }
    }
}

fn sway_socket() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("SWAYSOCK") {
        let path = PathBuf::from(path);
        if path.exists() {
            return Some(path);
        }
    }

    // Fall back to scanning the runtime dir for a sway IPC socket.
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let uid = std::env::var("UID").ok();
    let entries = std::fs::read_dir(runtime).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            name.starts_with("sway-ipc.")
                && name.ends_with(".sock")
                && uid
                    .as_deref()
                    .is_none_or(|uid| name.contains(&format!(".{uid}.")))
        })
        .collect();
    candidates.sort();
    candidates.pop()
}

pub fn run_command(command: &str) {
    let result = (|| -> io::Result<()> {
        let mut ipc = Ipc::connect()?;
        ipc.write_message(RUN_COMMAND, command.as_bytes())?;
        let _ = ipc.read_message()?;
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("retushell: sway command `{command}` failed: {error}");
    }
}

pub fn spawn_worker(tx: UnboundedSender<Message>) {
    thread::Builder::new()
        .name("sway-ipc".into())
        .spawn(move || {
            loop {
                if let Err(error) = run_worker(&tx) {
                    if tx.is_closed() {
                        return;
                    }
                    eprintln!("retushell: sway IPC disconnected: {error}");
                }
                thread::sleep(Duration::from_secs(2));
            }
        })
        .ok();
}

fn run_worker(tx: &UnboundedSender<Message>) -> io::Result<()> {
    // Keep requests and the subscription stream on separate connections.
    // Mixing them on one socket used to discard events that arrived while a
    // request was waiting for its reply.
    let mut requests = Ipc::connect()?;
    let mut events = Ipc::connect()?;

    let workspaces = requests.request(GET_WORKSPACES, "")?;
    let _ = tx.unbounded_send(Message::Workspaces(parse_workspaces(&workspaces)));

    let tree = requests.request(GET_TREE, "")?;
    let _ = tx.unbounded_send(Message::WindowTitle(focused_window_title(&tree)));

    if let Ok(mode) = requests.request(GET_BINDING_STATE, "") {
        let _ = tx.unbounded_send(Message::Mode(parse_mode(&mode)));
    }

    if let Ok(inputs) = requests.request(GET_INPUTS, "") {
        let _ = tx.unbounded_send(Message::Language(parse_language(&inputs)));
    }

    let _ = events.request(SUBSCRIBE, r#"["workspace","window","mode","input"]"#)?;

    loop {
        let (ty, body) = events.read_message()?;
        let payload: Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => continue,
        };

        match ty {
            EVENT_WORKSPACE => {
                if let Ok(workspaces) = requests.request(GET_WORKSPACES, "") {
                    let _ = tx.unbounded_send(Message::Workspaces(parse_workspaces(&workspaces)));
                }
                if let Ok(tree) = requests.request(GET_TREE, "") {
                    let _ = tx.unbounded_send(Message::WindowTitle(focused_window_title(&tree)));
                }
            }
            EVENT_WINDOW => {
                if let Ok(tree) = requests.request(GET_TREE, "") {
                    let _ = tx.unbounded_send(Message::WindowTitle(focused_window_title(&tree)));
                }
            }
            EVENT_MODE => {
                let mode = payload
                    .get("change")
                    .and_then(Value::as_str)
                    .unwrap_or("default");
                let _ = tx.unbounded_send(Message::Mode(if mode == "default" {
                    String::new()
                } else {
                    mode.to_string()
                }));
            }
            EVENT_INPUT => {
                let change = payload
                    .get("change")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let input = payload.get("input");
                let is_keyboard = input
                    .and_then(|input| input.get("type"))
                    .and_then(Value::as_str)
                    == Some("keyboard");
                if !is_keyboard {
                    continue;
                }
                if change == "added" || change == "xkb_keymap" {
                    if let Ok(inputs) = requests.request(GET_INPUTS, "") {
                        let _ = tx.unbounded_send(Message::Language(parse_language(&inputs)));
                    }
                } else if let Some(name) = input
                    .and_then(|input| input.get("xkb_active_layout_name"))
                    .and_then(Value::as_str)
                {
                    let _ = tx.unbounded_send(Message::Language(short_layout(name)));
                }
            }
            _ => {}
        }
    }
}

fn parse_workspaces(value: &Value) -> Vec<Workspace> {
    let raw: Vec<RawWorkspace> = serde_json::from_value(value.clone()).unwrap_or_default();
    let mut workspaces: Vec<Workspace> = raw
        .into_iter()
        .filter(|workspace| !workspace.name.is_empty())
        .map(|workspace| Workspace {
            name: workspace.name,
            output: workspace.output,
            focused: workspace.focused,
            visible: workspace.visible,
            urgent: workspace.urgent,
        })
        .collect();

    // GET_WORKSPACES is already in sway order, but keep it deterministic in case a
    // compositor variant returns it unsorted.
    if workspaces
        .iter()
        .any(|workspace| workspace.name.parse::<i32>().is_ok())
    {
        workspaces.sort_by_key(|workspace| workspace.name.parse::<i32>().unwrap_or(i32::MAX));
    }
    workspaces
}

fn focused_window_title(tree: &Value) -> Option<String> {
    fn find(node: &Value) -> Option<String> {
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                for child in children {
                    if let Some(title) = find(child) {
                        return Some(title);
                    }
                }
            }
        }

        let focused = node.get("focused").and_then(Value::as_bool) == Some(true);
        let ty = node.get("type").and_then(Value::as_str).unwrap_or_default();
        if focused
            && ty == "con"
            && let Some(name) = node.get("name").and_then(Value::as_str)
            && !name.is_empty()
        {
            return Some(name.to_string());
        }
        None
    }

    find(tree)
}

fn parse_mode(value: &Value) -> String {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("default");
    if name == "default" {
        String::new()
    } else {
        name.to_string()
    }
}

fn parse_language(inputs: &Value) -> String {
    let mut best_name = "";
    let mut best_layouts = 0usize;
    if let Some(inputs) = inputs.as_array() {
        for input in inputs {
            if input.get("type").and_then(Value::as_str) != Some("keyboard") {
                continue;
            }
            let layouts = input
                .get("xkb_layout_names")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if layouts >= best_layouts
                && let Some(name) = input.get("xkb_active_layout_name").and_then(Value::as_str)
            {
                best_layouts = layouts;
                best_name = name;
            }
        }
    }
    short_layout(best_name)
}

pub fn short_layout(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }

    let lowered = name.to_ascii_lowercase();
    if lowered.len() == 2 && lowered.chars().all(|c| c.is_ascii_alphabetic()) {
        return lowered;
    }

    // Sway reports the xkb registry description (e.g. "English (US)",
    // "Russian"). Translate common ones to the short codes xkb/waybar use.
    let short = match name {
        "English (US)" => "us",
        "English (UK)" => "gb",
        "Russian" => "ru",
        "German" => "de",
        "French" => "fr",
        "Spanish" => "es",
        "Italian" => "it",
        "Portuguese" => "pt",
        "Brazilian Portuguese" => "br",
        "Dutch" => "nl",
        "Polish" => "pl",
        "Czech" => "cz",
        "Slovak" => "sk",
        "Ukrainian" => "ua",
        "Belarusian" => "by",
        "Swedish" => "se",
        "Norwegian" => "no",
        "Danish" => "dk",
        "Finnish" => "fi",
        "Icelandic" => "is",
        "Turkish" => "tr",
        "Greek" => "gr",
        "Hebrew" => "il",
        "Arabic" => "ara",
        "Japanese" => "jp",
        "Korean" => "kr",
        "Chinese" => "cn",
        "Hindi" => "in",
        _ => {
            // Prefer an explicit country code in parentheses, e.g. "English (US)".
            if let Some(start) = name.rfind('(') {
                let inside = name[start + 1..]
                    .split(')')
                    .next()
                    .unwrap_or_default()
                    .trim();
                if inside.len() >= 2 && inside.chars().take(2).all(|c| c.is_ascii_alphabetic()) {
                    return inside[..2].to_ascii_lowercase();
                }
            }
            let letters: String = name
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .take(2)
                .flat_map(char::to_lowercase)
                .collect();
            return letters;
        }
    };
    short.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(path: &str) -> &'static str {
        match path {
            "sway-workspaces.json" => include_str!("../tests/fixtures/sway-workspaces.json"),
            "sway-tree.json" => include_str!("../tests/fixtures/sway-tree.json"),
            "sway-binding-state.json" => {
                include_str!("../tests/fixtures/sway-binding-state.json")
            }
            "sway-inputs.json" => include_str!("../tests/fixtures/sway-inputs.json"),
            _ => panic!("unknown fixture"),
        }
    }

    #[test]
    fn parses_sway_workspace_fixture() {
        let value: Value = serde_json::from_str(fixture("sway-workspaces.json")).unwrap();
        let workspaces = parse_workspaces(&value);
        assert_eq!(
            workspaces
                .iter()
                .map(|workspace| workspace.name.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "2", "3:web"]
        );
        assert!(workspaces.iter().any(|workspace| workspace.focused));
        assert!(workspaces.iter().any(|workspace| workspace.urgent));
    }

    #[test]
    fn parses_sway_mode_and_input_fixtures() {
        let mode: Value = serde_json::from_str(fixture("sway-binding-state.json")).unwrap();
        assert_eq!(parse_mode(&mode), "resize");
        assert_eq!(parse_mode(&serde_json::json!({"name": "default"})), "");

        let inputs: Value = serde_json::from_str(fixture("sway-inputs.json")).unwrap();
        assert_eq!(parse_language(&inputs), "us");
        assert_eq!(short_layout("Russian"), "ru");
        assert_eq!(short_layout("English (UK)"), "gb");
        assert_eq!(short_layout("??"), "");
    }

    #[test]
    fn parses_sway_window_tree_fixture() {
        let tree: Value = serde_json::from_str(fixture("sway-tree.json")).unwrap();
        assert_eq!(
            focused_window_title(&tree).as_deref(),
            Some("Focused Window")
        );
    }
}
