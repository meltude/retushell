use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;

use crate::config::Intervals;
use crate::worker::Cancel;
use crate::{Message, util};

const WPCTL_TIMEOUT: Duration = Duration::from_secs(2);
const WPCTL_OUTPUT_LIMIT: usize = 64 * 1024;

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

pub fn spawn_worker(
    tx: UnboundedSender<Message>,
    intervals: Intervals,
    cancel: Cancel,
) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name("pulseaudio".into())
        .spawn(move || run_worker(tx, intervals, cancel))
        .ok()
}

fn run_worker(tx: UnboundedSender<Message>, intervals: Intervals, cancel: Cancel) {
    let mut last: Option<AudioState> = None;
    let mut last_microphone: Option<Option<MicrophoneState>> = None;
    let mut description = String::new();
    let mut source_description = String::new();
    let mut next_description = Instant::now();
    loop {
        if cancel.is_cancelled() || tx.is_closed() {
            break;
        }
        let now = Instant::now();
        if now >= next_description {
            if let Some(new_description) = read_sink_description() {
                description = new_description;
            }
            if let Some(new_description) = read_source_description() {
                source_description = new_description;
            }
            next_description = now + Duration::from_millis(intervals.audio_description_ms);
        }
        if let Some(state) = read_state(description.clone())
            && last.as_ref() != Some(&state)
        {
            let _ = tx.unbounded_send(Message::Audio(state.clone()));
            last = Some(state);
        }
        let microphone = read_microphone_state(source_description.clone());
        if last_microphone.as_ref() != Some(&microphone) {
            let _ = tx.unbounded_send(Message::Microphone(microphone.clone()));
            last_microphone = Some(microphone);
        }
        if cancel.wait(Duration::from_millis(intervals.audio_ms)) {
            break;
        }
    }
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

fn wpctl_output(args: &[&str]) -> Option<Vec<u8>> {
    let mut command = util::command("wpctl");
    command.args(args);
    let output = util::output_with_timeout(&mut command, WPCTL_TIMEOUT, WPCTL_OUTPUT_LIMIT).ok()?;
    output.success.then_some(output.stdout)
}

pub fn parse_volume_output(bytes: &[u8]) -> Option<(u8, bool)> {
    let text = String::from_utf8_lossy(bytes);
    let muted = text.contains("[MUTED]");
    let fraction = text
        .split_whitespace()
        .find_map(|token| token.parse::<f64>().ok())?;
    let volume = (fraction * 100.0).round().clamp(0.0, 255.0) as u8;
    Some((volume, muted))
}

fn read_volume(target: &str) -> Option<(u8, bool)> {
    let output = wpctl_output(&["get-volume", target])?;
    parse_volume_output(&output)
}

fn read_sink_description() -> Option<String> {
    read_description("@DEFAULT_AUDIO_SINK@")
}

fn read_source_description() -> Option<String> {
    read_description("@DEFAULT_AUDIO_SOURCE@")
}

pub fn parse_description_output(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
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

fn read_description(target: &str) -> Option<String> {
    let output = wpctl_output(&["inspect", target])?;
    parse_description_output(&output)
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
    let mut command = util::command("wpctl");
    command.args(["set-volume", target, &step, "-l", "1.0"]);
    let _ = util::output_with_timeout(&mut command, WPCTL_TIMEOUT, 1024);
}

pub fn toggle_microphone_mute() {
    let mut command = util::command("wpctl");
    command.args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]);
    let _ = util::output_with_timeout(&mut command, WPCTL_TIMEOUT, 1024);
}

pub fn open_mixer(command: &str) {
    if let Err(error) = util::spawn_detached_sh(command) {
        eprintln!("retushell: failed to launch `{command}`: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_volume_fixtures() {
        assert_eq!(
            parse_volume_output(include_bytes!("../tests/fixtures/wpctl-volume.txt")),
            Some((42, false))
        );
        assert_eq!(
            parse_volume_output(include_bytes!("../tests/fixtures/wpctl-muted.txt")),
            Some((65, true))
        );
        assert_eq!(parse_volume_output(b"Volume: 0.00"), Some((0, false)));
        assert_eq!(parse_volume_output(b"not a volume line"), None);
    }

    #[test]
    fn parses_wpctl_description_fixtures() {
        assert_eq!(
            parse_description_output(include_bytes!("../tests/fixtures/wpctl-inspect.txt")),
            Some("Built-in Audio Analog Stereo".to_string())
        );
        assert_eq!(
            parse_description_output(include_bytes!("../tests/fixtures/wpctl-inspect-device.txt")),
            Some("USB Headset".to_string())
        );
        assert_eq!(parse_description_output(b""), None);
    }

    #[test]
    fn labels_keep_previous_visible_shape() {
        let state = AudioState {
            volume: 42,
            muted: false,
            description: "Speakers".into(),
        };
        assert_eq!(state.label(), " 42%");
        assert_eq!(state.tooltip(), "Speakers");
        let mic = MicrophoneState {
            volume: 80,
            muted: true,
            description: String::new(),
        };
        assert_eq!(mic.label(), "󰍭");
        assert_eq!(mic.tooltip(), "Muted");
    }
}
