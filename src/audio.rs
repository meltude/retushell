use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;

use crate::config::Intervals;
use crate::{Message, util};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicrophoneState {
    pub volume: u8,
    pub muted: bool,
    pub description: String,
}

impl MicrophoneState {
    pub fn label(&self) -> String {
        if self.muted {
            "󰍭".to_string()
        } else {
            let icon = if self.volume < 50 { "󰍮" } else { "󰍬" };
            format!("{icon} {}%", self.volume)
        }
    }

    pub fn tooltip(&self) -> String {
        let state = if self.muted {
            "Muted".to_string()
        } else {
            format!("{}%", self.volume)
        };
        if self.description.is_empty() {
            state
        } else {
            format!("{state} - {}", self.description)
        }
    }
}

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
            let mut last_microphone: Option<Option<MicrophoneState>> = None;
            let mut description = String::new();
            let mut source_description = String::new();
            let mut next_description = Instant::now();
            loop {
                let now = Instant::now();
                if now >= next_description {
                    if let Some(new_description) = read_sink_description() {
                        description = new_description;
                    }
                    if let Some(new_description) = read_source_description() {
                        source_description = new_description;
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
                let microphone = read_microphone_state(source_description.clone());
                if last_microphone.as_ref() != Some(&microphone) {
                    let _ = tx.unbounded_send(Message::Microphone(microphone.clone()));
                    last_microphone = Some(microphone);
                }
                thread::sleep(Duration::from_millis(intervals.audio_ms));
            }
        })
        .ok();
}

fn read_state(description: String) -> Option<AudioState> {
    let (volume, muted) = read_volume("@DEFAULT_AUDIO_SINK@")?;
    Some(AudioState {
        volume,
        muted,
        description,
    })
}

fn read_microphone_state(description: String) -> Option<MicrophoneState> {
    let (volume, muted) = read_volume("@DEFAULT_AUDIO_SOURCE@")?;
    Some(MicrophoneState {
        volume,
        muted,
        description,
    })
}

fn read_volume(target: &str) -> Option<(u8, bool)> {
    let output = util::command("wpctl")
        .args(["get-volume", target])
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
    Some((volume, muted))
}

fn read_sink_description() -> Option<String> {
    read_description("@DEFAULT_AUDIO_SINK@")
}

fn read_source_description() -> Option<String> {
    read_description("@DEFAULT_AUDIO_SOURCE@")
}

fn read_description(target: &str) -> Option<String> {
    let output = util::command("wpctl")
        .args(["inspect", target])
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
    step_target_volume("@DEFAULT_AUDIO_SINK@", up, step);
}

pub fn step_microphone_volume(up: bool, step: u8) {
    step_target_volume("@DEFAULT_AUDIO_SOURCE@", up, step);
}

fn step_target_volume(target: &str, up: bool, step: u8) {
    let step = if up {
        format!("{step}%+")
    } else {
        format!("{step}%-")
    };
    let _ = util::command("wpctl")
        .args(["set-volume", target, &step, "-l", "1.0"])
        .status();
}

pub fn toggle_microphone_mute() {
    let _ = util::command("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"])
        .status();
}

pub fn open_mixer(command: &str) {
    if let Err(error) = util::command("sh").args(["-c", command]).spawn() {
        eprintln!("retushell: failed to launch `{command}`: {error}");
    }
}
