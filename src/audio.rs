use std::process::Command;
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;

use crate::Message;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioState {
    pub volume: u8,
    pub muted: bool,
    pub description: String,
}

impl AudioState {
    pub fn label(&self) -> String {
        if self.muted {
            "".to_string()
        } else {
            let icon = if self.volume < 50 { "" } else { "" };
            format!("{icon} {}%", self.volume)
        }
    }

    pub fn tooltip(&self) -> String {
        if self.description.is_empty() {
            if self.muted {
                "Muted".to_string()
            } else {
                format!("{}%", self.volume)
            }
        } else {
            self.description.clone()
        }
    }
}

pub fn spawn_worker(tx: UnboundedSender<Message>) {
    thread::Builder::new()
        .name("pulseaudio".into())
        .spawn(move || {
            let mut last: Option<AudioState> = None;
            let mut description = String::new();
            let mut tick: u64 = 0;
            loop {
                if tick % 20 == 0 {
                    if let Some(new_description) = read_sink_description() {
                        description = new_description;
                    }
                }
                let state = read_state(description.clone());
                if last.as_ref() != Some(&state) {
                    let _ = tx.unbounded_send(Message::Audio(state.clone()));
                    last = Some(state);
                }
                tick += 1;
                thread::sleep(Duration::from_millis(500));
            }
        })
        .ok();
}

fn read_state(description: String) -> AudioState {
    let output = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output();
    let Ok(output) = output else {
        return AudioState {
            volume: 0,
            muted: false,
            description,
        };
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let muted = text.contains("[MUTED]");
    let volume = text
        .split_whitespace()
        .find_map(|token| token.parse::<f64>().ok())
        .map(|fraction| (fraction * 100.0).round().clamp(0.0, 255.0) as u8)
        .unwrap_or(0);
    AudioState {
        volume,
        muted,
        description,
    }
}

fn read_sink_description() -> Option<String> {
    let output = Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut node_description = None;
    let mut device_description = None;
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix('*').unwrap_or(line).trim();
        if let Some(value) = line.strip_prefix("node.description =") {
            let value = value.trim().trim_matches('"');
            if !value.is_empty() {
                node_description = Some(value.to_string());
            }
        } else if let Some(value) = line.strip_prefix("device.description =") {
            let value = value.trim().trim_matches('"');
            if !value.is_empty() {
                device_description = Some(value.to_string());
            }
        }
    }
    node_description.or(device_description)
}

pub fn step_volume(up: bool) {
    let step = if up { "1%+" } else { "1%-" };
    let _ = Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", step, "-l", "1.0"])
        .status();
}

pub fn open_mixer() {
    if let Err(error) = Command::new("foot").args(["-e", "wiremix"]).spawn() {
        eprintln!("retushell: failed to launch foot -e wiremix: {error}");
    }
}
