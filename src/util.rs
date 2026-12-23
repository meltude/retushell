use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

fn search_dirs() -> &'static [PathBuf] {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRS.get_or_init(|| {
        let mut dirs = Vec::new();

        if let Some(path) = env::var_os("PATH") {
            dirs.extend(env::split_paths(&path));
        }
        if let Some(profiles) = env::var_os("NIX_PROFILES") {
            for profile in profiles.to_string_lossy().split_whitespace() {
                dirs.push(PathBuf::from(profile).join("bin"));
            }
        }
        if let Some(home) = env::var_os("HOME") {
            let home = PathBuf::from(home);
            if let Some(user) = home.file_name().and_then(|name| name.to_str()) {
                dirs.push(PathBuf::from(format!("/etc/profiles/per-user/{user}/bin")));
            }
            dirs.push(home.join(".nix-profile/bin"));
            dirs.push(home.join(".local/state/nix/profile/bin"));
            dirs.push(home.join(".local/bin"));
        }
        for fallback in [
            "/run/current-system/sw/bin",
            "/run/wrappers/bin",
            "/nix/var/nix/profiles/default/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
        ] {
            dirs.push(PathBuf::from(fallback));
        }

        let mut deduplicated = Vec::with_capacity(dirs.len());
        for dir in dirs {
            if !deduplicated.contains(&dir) {
                deduplicated.push(dir);
            }
        }
        deduplicated
    })
}

pub fn find_program(name: &str) -> PathBuf {
    static PROGRAMS: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    let cache = PROGRAMS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(programs) = cache.lock()
        && let Some(found) = programs.get(name)
    {
        return found.clone();
    }

    let mut found = PathBuf::from(name);
    for dir in search_dirs() {
        let candidate = dir.join(name);
        if candidate.is_file() {
            found = candidate;
            break;
        }
    }

    if let Ok(mut programs) = cache.lock() {
        programs.insert(name.to_string(), found.clone());
    }
    found
}

pub fn command(name: &str) -> Command {
    static PATH_ENV: OnceLock<Option<OsString>> = OnceLock::new();
    let mut command = Command::new(find_program(name));
    if let Some(path) = PATH_ENV.get_or_init(|| env::join_paths(search_dirs()).ok()) {
        command.env("PATH", path);
    }
    command
}

/// Output from a command that was run with a hard timeout and a stdout cap.
#[derive(Debug, Clone)]
pub struct BoundedOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
}

fn read_bounded<R: Read + Send + 'static>(
    mut reader: R,
    max_bytes: usize,
    tx: mpsc::Sender<(Vec<u8>, bool)>,
) {
    let mut collected = Vec::new();
    let mut truncated = false;
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                let remaining = max_bytes.saturating_sub(collected.len());
                if remaining > 0 {
                    let take = read.min(remaining);
                    collected.extend_from_slice(&chunk[..take]);
                    if take < read {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = tx.send((collected, truncated));
}

/// Runs a prepared command, capturing bounded stdout/stderr, and kills the
/// whole process group if it does not finish before `timeout`.
pub fn output_with_timeout(
    command: &mut Command,
    timeout: Duration,
    max_stdout: usize,
) -> io::Result<BoundedOutput> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    if let Some(stdout) = stdout {
        thread::spawn(move || read_bounded(stdout, max_stdout, out_tx));
    }
    if let Some(stderr) = stderr {
        // Keep stderr bounded too; callers currently only need success/stdout.
        thread::spawn(move || read_bounded(stderr, 16 * 1024, err_tx));
    }

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            // Shell commands can leave grandchildren holding the pipes open;
            // signal the whole process group before reaping the direct child.
            let pid = child.id() as i32;
            if pid > 0 {
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("command timed out after {} ms", timeout.as_millis()),
            ));
        }
        thread::sleep(Duration::from_millis(10));
    };

    let collect = |rx: &mpsc::Receiver<(Vec<u8>, bool)>| {
        rx.recv_timeout(Duration::from_millis(250))
            .unwrap_or_else(|_| (Vec::new(), false))
    };
    let (stdout, _truncated) = collect(&out_rx);
    let _ = err_rx.try_recv();
    Ok(BoundedOutput {
        success: status.success(),
        stdout,
    })
}

#[cfg(test)]
pub fn run_sh_capture(
    script: &str,
    timeout: Duration,
    max_stdout: usize,
) -> io::Result<BoundedOutput> {
    let mut command = command("sh");
    command.args(["-c", script]);
    output_with_timeout(&mut command, timeout, max_stdout)
}

/// Spawns a fire-and-forget shell command with no inherited stdio so it cannot
/// block the bar or flood the service journal.
pub fn spawn_detached_sh(script: &str) -> io::Result<()> {
    let mut command = command("sh");
    command
        .args(["-c", script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_and_caps_stdout() {
        let output =
            run_sh_capture("printf 'abcdefghij'", Duration::from_secs(2), 4).expect("runs command");
        assert!(output.success);
        assert_eq!(output.stdout, b"abcd");
    }

    #[test]
    fn kills_process_group_after_timeout() {
        let start = Instant::now();
        let error =
            run_sh_capture("sleep 5", Duration::from_millis(150), 1024).expect_err("times out");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn returns_nonzero_status_without_stdout() {
        let output = run_sh_capture("printf no; exit 3", Duration::from_secs(2), 1024)
            .expect("runs command");
        assert!(!output.success);
        assert_eq!(output.stdout, b"no");
    }
}
