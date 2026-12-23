use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;

use crate::config::CustomModule;
use crate::{Message, util};

pub fn spawn_workers(tx: UnboundedSender<Message>, modules: &[CustomModule]) {
    for (index, module) in modules.iter().enumerate() {
        let tx = tx.clone();
        let command = module.command.clone();
        let interval_ms = module.interval_ms;
        thread::Builder::new()
            .name(format!("custom-{}", module.name))
            .spawn(move || {
                let mut last = String::new();
                loop {
                    let output = util::command("sh")
                        .args(["-c", command.as_str()])
                        .output();
                    let text = match output {
                        Ok(output) if output.status.success() => {
                            String::from_utf8_lossy(&output.stdout)
                                .lines()
                                .map(str::trim)
                                .find(|line| !line.is_empty())
                                .unwrap_or("")
                                .to_string()
                        }
                        Ok(_) => String::new(),
                        Err(error) => {
                            eprintln!("retushell: custom module `{command}` failed: {error}");
                            String::new()
                        }
                    };
                    if text != last {
                        let _ = tx.unbounded_send(Message::Custom(index, text.clone()));
                        last = text;
                    }
                    thread::sleep(Duration::from_millis(interval_ms));
                }
            })
            .ok();
    }
}
