use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;

use crate::config::Intervals;
use crate::{Message, util};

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

pub fn spawn_worker(tx: UnboundedSender<Message>, intervals: Intervals) {
    thread::Builder::new()
        .name("pulseaudio".into())
        .spawn(move || {
            let mut last: Option<AudioState> = None;
            let mut description = String::new();
            let mut next_description = Instant::now();
            loop {
                let now = Instant::now();
                if now >= next_description {
                    if let Some(new_description) = read_sink_description() {
                        description = new_description;
                    }
                    next_description =
                        now + Duration::from_millis(intervals.audio_description_ms);
                }
                if let Some(state) = read_state(description.clone()) {
                    if last.as_ref() != Some(&state) {
                        let _ = tx.unbounded_send(Message::Audio(state.clone()));
                        last = Some(state);
                    }
                }
                thread::sleep(Duration::from_millis(intervals.audio_ms));
            }
        })
        .ok();
}

fn read_state(description: String) -> Option<AudioState> {
    let output = util::command("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let muted = text.contains("[MUTED]");
    let fraction = text
        .split_whitespace()
        .find_map(|token| token.parse::<f64>().ok())?;
    let volume = (fraction * 100.0).round().clamp(0.0, 255.0) as u8;
    Some(AudioState {
        volume,
        muted,
        description,
    })
}

fn read_sink_description() -> Option<String> {
    let output = util::command("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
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

pub fn step_volume(up: bool, step: u8) {
    let step = if up {
        format!("{step}%+")
    } else {
        format!("{step}%-")
    };
    let _ = util::command("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &step, "-l", "1.0"])
        .status();
}

pub fn open_mixer(command: &str) {
    if let Err(error) = util::command("sh").args(["-c", command]).spawn() {
        eprintln!("retushell: failed to launch `{command}`: {error}");
    }
}
