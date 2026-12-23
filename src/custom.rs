use std::thread::{self, JoinHandle};
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;

use crate::config::CustomModule;
use crate::worker::Cancel;
use crate::{Message, util};

const CUSTOM_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const CUSTOM_STDOUT_LIMIT: usize = 64 * 1024;
const CUSTOM_LINE_CHAR_LIMIT: usize = 1024;

pub fn spawn_workers(
    tx: UnboundedSender<Message>,
    modules: &[CustomModule],
    generation: usize,
    cancel: Cancel,
) -> Vec<JoinHandle<()>> {
    modules
        .iter()
        .enumerate()
        .filter_map(|(index, module)| {
            let tx = tx.clone();
            let command = module.command.clone();
            let interval_ms = module.interval_ms;
            let cancel = cancel.clone();
            let name = module.name.clone();
            thread::Builder::new()
                .name(format!("custom-{name}"))
                .spawn(move || run_worker(tx, cancel, generation, index, command, interval_ms))
                .ok()
        })
        .collect()
}

fn run_worker(
    tx: UnboundedSender<Message>,
    cancel: Cancel,
    generation: usize,
    index: usize,
    command: String,
    interval_ms: u64,
) {
    let mut last = String::new();
    let mut last_error: Option<String> = None;
    loop {
        if cancel.is_cancelled() || tx.is_closed() {
            break;
        }
        let text = match util::run_sh_capture(&command, CUSTOM_COMMAND_TIMEOUT, CUSTOM_STDOUT_LIMIT)
        {
            Ok(output) if output.success => {
                last_error = None;
                output
                    .stdout
                    .split(|byte| *byte == b'\n')
                    .map(|line| String::from_utf8_lossy(line).trim().to_string())
                    .find(|line| !line.is_empty())
                    .map(|line| line.chars().take(CUSTOM_LINE_CHAR_LIMIT).collect())
                    .unwrap_or_default()
            }
            Ok(_) => {
                let message = "command exited with a non-zero status".to_string();
                if last_error.as_deref() != Some(message.as_str()) {
                    eprintln!("retushell: custom module `{command}`: {message}");
                    last_error = Some(message);
                }
                String::new()
            }
            Err(error) => {
                let message = error.to_string();
                if last_error.as_deref() != Some(message.as_str()) {
                    eprintln!("retushell: custom module `{command}` failed: {message}");
                    last_error = Some(message);
                }
                String::new()
            }
        };
        if text != last {
            let _ = tx.unbounded_send(Message::Custom(generation, index, text.clone()));
            last = text;
        }
        if cancel.wait(Duration::from_millis(interval_ms)) {
            break;
        }
    }
}
