use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use iced::Color;
use serde::Deserialize;

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../config.example.toml");
pub const DEFAULT_FONT_FAMILY: &str = "Mononoki Nerd Font Propo";
pub const DEFAULT_FONT_SIZE: f32 = 13.0;
pub const DEFAULT_BAR_HEIGHT: u32 = 28;
pub const DEFAULT_TOOLTIP_DELAY_MS: u64 = 350;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleId {
    Workspaces,
    Mpris,
    Window,
    Mode,
    Clock,
    Pulseaudio,
    Cpu,
    Memory,
    Tray,
    Network,
    Language,
}

impl ModuleId {
    pub const ALL: [ModuleId; 11] = [
        ModuleId::Workspaces,
        ModuleId::Mpris,
        ModuleId::Window,
        ModuleId::Mode,
        ModuleId::Clock,
        ModuleId::Pulseaudio,
        ModuleId::Cpu,
        ModuleId::Memory,
        ModuleId::Tray,
        ModuleId::Network,
        ModuleId::Language,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            ModuleId::Workspaces => "workspaces",
            ModuleId::Mpris => "mpris",
            ModuleId::Window => "window",
            ModuleId::Mode => "mode",
            ModuleId::Clock => "clock",
            ModuleId::Pulseaudio => "pulseaudio",
            ModuleId::Cpu => "cpu",
            ModuleId::Memory => "memory",
            ModuleId::Tray => "tray",
            ModuleId::Network => "network",
            ModuleId::Language => "language",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "sway/workspaces" | "workspaces" => Some(ModuleId::Workspaces),
            "mpris" => Some(ModuleId::Mpris),
            "sway/window" | "window" => Some(ModuleId::Window),
            "sway/mode" | "mode" => Some(ModuleId::Mode),
            "clock" => Some(ModuleId::Clock),
            "pulseaudio" | "pulse" => Some(ModuleId::Pulseaudio),
            "cpu" => Some(ModuleId::Cpu),
            "memory" => Some(ModuleId::Memory),
            "tray" => Some(ModuleId::Tray),
            "network" => Some(ModuleId::Network),
            "sway/language" | "language" => Some(ModuleId::Language),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub background: Color,
    pub foreground: Color,
    pub light: Color,
    pub border: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: Color::from_rgb8(0x10, 0x10, 0x10),
            foreground: Color::from_rgb8(0xB9, 0xB9, 0xB9),
            light: Color::from_rgb8(0xF7, 0xF7, 0xF7),
            border: Color::from_rgb8(0x52, 0x52, 0x52),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FontConfig {
    pub family: &'static str,
    pub size: f32,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Modules {
    pub left: Vec<ModuleId>,
    pub center: Vec<ModuleId>,
    pub right: Vec<ModuleId>,
}

impl Default for Modules {
    fn default() -> Self {
        Self {
            left: vec![ModuleId::Workspaces, ModuleId::Mpris],
            center: vec![ModuleId::Window],
            right: vec![
                ModuleId::Mode,
                ModuleId::Clock,
                ModuleId::Pulseaudio,
                ModuleId::Cpu,
                ModuleId::Memory,
                ModuleId::Tray,
                ModuleId::Network,
                ModuleId::Language,
            ],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub output: Option<String>,
    pub height: u32,
    pub tooltip_delay_ms: u64,
    pub font: FontConfig,
    pub colors: Colors,
    pub modules: Modules,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            output: None,
            height: DEFAULT_BAR_HEIGHT,
            tooltip_delay_ms: DEFAULT_TOOLTIP_DELAY_MS,
            font: FontConfig {
                family: leak(DEFAULT_FONT_FAMILY.to_string()),
                size: DEFAULT_FONT_SIZE,
                path: None,
            },
            colors: Colors::default(),
            modules: Modules::default(),
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawConfig {
    general: RawGeneral,
    font: RawFont,
    colors: RawColors,
    modules: RawModules,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawGeneral {
    output: Option<String>,
    height: Option<u32>,
    tooltip_delay_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawFont {
    family: Option<String>,
    size: Option<f32>,
    path: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawColors {
    #[serde(alias = "base", alias = "surface", alias = "bg")]
    background: Option<String>,
    #[serde(alias = "text", alias = "subtle", alias = "fg")]
    foreground: Option<String>,
    #[serde(alias = "accent")]
    light: Option<String>,
    #[serde(alias = "overlay", alias = "muted", alias = "dim")]
    border: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawModules {
    left: Option<Vec<String>>,
    center: Option<Vec<String>>,
    right: Option<Vec<String>>,
}

pub fn load(explicit_path: Option<&Path>) -> Result<Config, String> {
    let env_path = env::var_os("RETUSHELL_CONFIG")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let explicit = explicit_path.is_some() || env_path.is_some();
    let path = match explicit_path {
        Some(path) => Some(path.to_path_buf()),
        None => env_path.or_else(default_config_path),
    };

    let Some(path) = path else {
        return Ok(Config::default());
    };
    load_path(&path, explicit)
}

fn load_path(path: &Path, explicit: bool) -> Result<Config, String> {
    if !path.exists() {
        if explicit {
            return Err(format!("config file not found: {}", path.display()));
        }
        if let Err(error) = create_default_config(path) {
            eprintln!(
                "retushell: could not create default config at {}: {error}",
                path.display()
            );
        }
        return Ok(Config::default());
    }

    let contents = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    parse(&contents).map_err(|error| format!("{}: {error}", path.display()))
}

fn create_default_config(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create config directory: {error}"))?;
    }
    let mut file = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(format!("failed to create file: {error}")),
    };
    file.write_all(DEFAULT_CONFIG_TOML.as_bytes())
        .map_err(|error| format!("failed to write file: {error}"))?;
    eprintln!("retushell: created default config at {}", path.display());
    Ok(())
}

pub fn parse(contents: &str) -> Result<Config, String> {
    let raw: RawConfig = toml::from_str(contents).map_err(|error| error.to_string())?;
    let defaults = Config::default();

    let height = raw.general.height.unwrap_or(defaults.height);
    if !(1..=512).contains(&height) {
        return Err(format!(
            "general.height must be between 1 and 512 (got {height})"
        ));
    }

    let tooltip_delay_ms = raw
        .general
        .tooltip_delay_ms
        .unwrap_or(defaults.tooltip_delay_ms);

    let font_size = raw.font.size.unwrap_or(defaults.font.size);
    if !font_size.is_finite() || font_size <= 0.0 || font_size > 128.0 {
        return Err(format!(
            "font.size must be a finite number between 0 and 128 (got {font_size})"
        ));
    }

    let font_family = raw
        .font
        .family
        .unwrap_or_else(|| DEFAULT_FONT_FAMILY.to_string());
    let font_family = font_family.trim();
    if font_family.is_empty() {
        return Err("font.family must not be empty".to_string());
    }

    let font_path = raw.font.path.and_then(|path| {
        let path = path.trim();
        if path.is_empty() {
            None
        } else {
            Some(expand_tilde(path))
        }
    });

    let colors = Colors {
        background: parse_color("colors.background", raw.colors.background, defaults.colors.background)?,
        foreground: parse_color("colors.foreground", raw.colors.foreground, defaults.colors.foreground)?,
        light: parse_color("colors.light", raw.colors.light, defaults.colors.light)?,
        border: parse_color("colors.border", raw.colors.border, defaults.colors.border)?,
    };

    let modules = Modules {
        left: parse_modules(raw.modules.left, &defaults.modules.left, "left")?,
        center: parse_modules(raw.modules.center, &defaults.modules.center, "center")?,
        right: parse_modules(raw.modules.right, &defaults.modules.right, "right")?,
    };

    Ok(Config {
        output: raw
            .general
            .output
            .map(|output| output.trim().to_string())
            .filter(|output| !output.is_empty()),
        height,
        tooltip_delay_ms,
        font: FontConfig {
            family: leak(font_family.to_string()),
            size: font_size,
            path: font_path,
        },
        colors,
        modules,
    })
}

fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

fn default_config_path() -> Option<PathBuf> {
    if let Some(config_home) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(config_home).join("retushell/config.toml"));
    }
    env::var_os("HOME").map(|home| PathBuf::from(home).join(".config/retushell/config.toml"))
}

fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

fn parse_color(key: &str, value: Option<String>, default: Color) -> Result<Color, String> {
    let Some(value) = value else {
        return Ok(default);
    };
    let value = value.trim();
    let hex = value.strip_prefix('#').unwrap_or(value);
    let rgb = match hex.len() {
        3 => {
            let mut bytes = [0u8; 3];
            for (index, character) in hex.chars().enumerate() {
                let digit = character.to_digit(16).ok_or_else(|| {
                    format!("{key}: invalid hex color `{value}` (expected #RRGGBB)")
                })? as u8;
                bytes[index] = digit * 17;
            }
            bytes
        }
        6 => {
            let mut bytes = [0u8; 3];
            for index in 0..3 {
                bytes[index] = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
                    .map_err(|_| format!("{key}: invalid hex color `{value}` (expected #RRGGBB)"))?;
            }
            bytes
        }
        _ => {
            return Err(format!(
                "{key}: invalid hex color `{value}` (expected #RRGGBB)"
            ));
        }
    };
    Ok(Color::from_rgb8(rgb[0], rgb[1], rgb[2]))
}

fn parse_modules(
    raw: Option<Vec<String>>,
    default: &[ModuleId],
    region: &str,
) -> Result<Vec<ModuleId>, String> {
    let Some(raw) = raw else {
        return Ok(default.to_vec());
    };
    raw.into_iter()
        .map(|name| {
            ModuleId::parse(&name).ok_or_else(|| {
                let valid = ModuleId::ALL
                    .iter()
                    .map(|module| module.name())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("unknown module `{name}` in modules.{region} (valid modules: {valid})")
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_waybar_nix() {
        let config = Config::default();
        assert_eq!(config.height, 28);
        assert_eq!(config.font.family, "Mononoki Nerd Font Propo");
        assert_eq!(config.font.size, 13.0);
        assert_eq!(config.modules.left, vec![ModuleId::Workspaces, ModuleId::Mpris]);
        assert_eq!(config.modules.center, vec![ModuleId::Window]);
        assert_eq!(
            config.modules.right,
            vec![
                ModuleId::Mode,
                ModuleId::Clock,
                ModuleId::Pulseaudio,
                ModuleId::Cpu,
                ModuleId::Memory,
                ModuleId::Tray,
                ModuleId::Network,
                ModuleId::Language,
            ]
        );
    }

    #[test]
    fn parses_overrides() {
        let config = parse(
            r##"
            [general]
            height = 34
            output = "DP-1"

            [font]
            family = "Iosevka Nerd Font"
            size = 15

            [colors]
            background = "#000000"
            text = "#ffffff"
            light = "#eee"
            overlay = "#333"

            [modules]
            left = ["clock", "sway/workspaces"]
            center = ["window", "mpris"]
            right = ["network", "cpu"]
            "##,
        )
        .expect("valid config");
        assert_eq!(config.height, 34);
        assert_eq!(config.output.as_deref(), Some("DP-1"));
        assert_eq!(config.font.family, "Iosevka Nerd Font");
        assert_eq!(config.font.size, 15.0);
        assert_eq!(config.colors.background, Color::from_rgb8(0, 0, 0));
        assert_eq!(config.colors.foreground, Color::from_rgb8(255, 255, 255));
        assert_eq!(config.colors.light, Color::from_rgb8(0xee, 0xee, 0xee));
        assert_eq!(config.colors.border, Color::from_rgb8(0x33, 0x33, 0x33));
        assert_eq!(
            config.modules.left,
            vec![ModuleId::Clock, ModuleId::Workspaces]
        );
        assert_eq!(
            config.modules.center,
            vec![ModuleId::Window, ModuleId::Mpris]
        );
        assert_eq!(
            config.modules.right,
            vec![ModuleId::Network, ModuleId::Cpu]
        );
    }

    #[test]
    fn rejects_unknown_module() {
        let error = parse(
            r#"
            [modules]
            left = ["not-a-module"]
            "#,
        )
        .unwrap_err();
        assert!(error.contains("unknown module `not-a-module`"));
    }

    #[test]
    fn rejects_invalid_color() {
        let error = parse(
            r##"
            [colors]
            background = "#xyzxyz"
            "##,
        )
        .unwrap_err();
        assert!(error.contains("colors.background"));
    }

    #[test]
    fn example_config_matches_defaults() {
        let example = parse(DEFAULT_CONFIG_TOML).expect("example config parses");
        let defaults = Config::default();
        assert_eq!(example.height, defaults.height);
        assert_eq!(example.tooltip_delay_ms, defaults.tooltip_delay_ms);
        assert_eq!(example.font.family, defaults.font.family);
        assert_eq!(example.font.size, defaults.font.size);
        assert_eq!(example.colors.background, defaults.colors.background);
        assert_eq!(example.colors.foreground, defaults.colors.foreground);
        assert_eq!(example.colors.light, defaults.colors.light);
        assert_eq!(example.colors.border, defaults.colors.border);
        assert_eq!(example.modules.left, defaults.modules.left);
        assert_eq!(example.modules.center, defaults.modules.center);
        assert_eq!(example.modules.right, defaults.modules.right);
    }

    #[test]
    fn creates_default_config_when_missing() {
        let dir = env::temp_dir().join(format!("retushell-config-test-{}", std::process::id()));
        let path = dir.join("retushell/config.toml");
        let _ = fs::remove_dir_all(&dir);

        let config = load_path(&path, false).expect("loads defaults");
        assert_eq!(config.height, DEFAULT_BAR_HEIGHT);
        assert!(path.is_file());
        let written = fs::read_to_string(&path).expect("writes template");
        assert!(written.contains("Mononoki Nerd Font Propo"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explicit_missing_config_is_an_error() {
        let path = env::temp_dir().join(format!(
            "retushell-config-does-not-exist-{}.toml",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        let error = load_path(&path, true).unwrap_err();
        assert!(error.contains("config file not found"));
    }
}
