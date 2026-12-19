use std::env;
use std::path::PathBuf;
use std::process::Command;

fn search_dirs() -> Vec<PathBuf> {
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
}

pub fn find_program(name: &str) -> PathBuf {
    for dir in search_dirs() {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(name)
}

pub fn command(name: &str) -> Command {
    let mut command = Command::new(find_program(name));
    if let Ok(path) = env::join_paths(search_dirs()) {
        command.env("PATH", path);
    }
    command
}
