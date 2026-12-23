use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use iced::Color;
use palette::{FromColor, Hsl, Lighten, Srgb};
use serde::Deserialize;

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../config.example.toml");
pub const DEFAULT_FONT_FAMILY: &str = "Mononoki Nerd Font Propo";
pub const DEFAULT_FONT_SIZE: f32 = 13.0;
pub const DEFAULT_BAR_HEIGHT: u32 = 28;
pub const DEFAULT_TOOLTIP_DELAY_MS: u64 = 350;
pub const DEFAULT_CLOCK_FORMAT: &str = " %I:%M %p";
pub const DEFAULT_CLOCK_ALT_FORMAT: &str = " %A | %e %B";
pub const DEFAULT_VOLUME_STEP: u8 = 1;
pub const DEFAULT_MIXER_COMMAND: &str = "foot -e wiremix";
pub const DEFAULT_NETWORK_CLICK_COMMAND: &str = "foot -e iwctl";
pub const DEFAULT_TRAY_ICON_SIZE: u32 = 13;
pub const DEFAULT_TRAY_SPACING: u32 = 10;
pub const DEFAULT_CLOCK_INTERVAL_MS: u64 = 500;
pub const DEFAULT_SYSTEM_INTERVAL_MS: u64 = 1_000;
pub const DEFAULT_NETWORK_INTERVAL_MS: u64 = 3_000;
pub const DEFAULT_AUDIO_INTERVAL_MS: u64 = 500;
pub const DEFAULT_AUDIO_DESCRIPTION_INTERVAL_MS: u64 = 10_000;
pub const DEFAULT_MPRIS_PADDING: u32 = 12;
pub const DEFAULT_BORDER_WIDTH: u32 = 1;
pub const DEFAULT_BORDER_RADIUS: u32 = 0;
pub const DEFAULT_UNDERLINE_HEIGHT: u32 = 2;
pub const DEFAULT_MODULE_PADDING_X: u32 = 10;
pub const DEFAULT_MODULE_PADDING_Y: u32 = 2;
pub const DEFAULT_WORKSPACE_PADDING_X: u32 = 8;
pub const DEFAULT_WORKSPACE_MIN_WIDTH: u32 = 24;
pub const DEFAULT_TOOLTIP_PADDING_X: u32 = 10;
pub const DEFAULT_TOOLTIP_PADDING_Y: u32 = 8;
pub const DEFAULT_TRAY_MENU_PADDING: u32 = 6;
pub const DEFAULT_TRAY_MENU_ITEM_PADDING: u32 = 10;
pub const DEFAULT_TOOLTIP_MAX_WIDTH: u32 = 320;
pub const DEFAULT_URGENT_FOREGROUND: u32 = 0xE0_6C_75;
pub const DEFAULT_BATTERY_WARNING: u8 = 20;
pub const DEFAULT_BATTERY_CRITICAL: u8 = 10;
pub const DEFAULT_CUSTOM_INTERVAL_MS: u64 = 30_000;
pub const DEFAULT_MPRIS_ART_SIZE: u32 = 64;
const MIN_INTERVAL_MS: u64 = 50;
const MAX_INTERVAL_MS: u64 = 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleId {
    Workspaces,
    Mpris,
    Window,
    Mode,
    Clock,
    Pulseaudio,
    Microphone,
    Battery,
    Cpu,
    Memory,
    Tray,
    Network,
    Language,
    Custom(usize),
}

impl ModuleId {
    pub const ALL: [ModuleId; 13] = [
        ModuleId::Workspaces,
        ModuleId::Mpris,
        ModuleId::Window,
        ModuleId::Mode,
        ModuleId::Clock,
        ModuleId::Pulseaudio,
        ModuleId::Microphone,
        ModuleId::Battery,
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
            ModuleId::Microphone => "microphone",
            ModuleId::Battery => "battery",
            ModuleId::Cpu => "cpu",
            ModuleId::Memory => "memory",
            ModuleId::Tray => "tray",
            ModuleId::Network => "network",
            ModuleId::Language => "language",
            ModuleId::Custom(_) => "custom",
        }
    }

    fn parse(value: &str, custom: &[CustomModule]) -> Option<Self> {
        match value.trim() {
            "sway/workspaces" | "workspaces" => Some(ModuleId::Workspaces),
            "mpris" => Some(ModuleId::Mpris),
            "sway/window" | "window" => Some(ModuleId::Window),
            "sway/mode" | "mode" => Some(ModuleId::Mode),
            "clock" => Some(ModuleId::Clock),
            "pulseaudio" | "pulse" => Some(ModuleId::Pulseaudio),
            "microphone" | "mic" => Some(ModuleId::Microphone),
            "battery" | "bat" => Some(ModuleId::Battery),
            "cpu" => Some(ModuleId::Cpu),
            "memory" => Some(ModuleId::Memory),
            "tray" => Some(ModuleId::Tray),
            "network" => Some(ModuleId::Network),
            "sway/language" | "language" => Some(ModuleId::Language),
            name => {
                let custom_name = name
                    .strip_prefix("custom.")
                    .or_else(|| name.strip_prefix("custom:"))?;
                custom
                    .iter()
                    .position(|module| module.name == custom_name)
                    .map(ModuleId::Custom)
            }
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
    pub family: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockConfig {
    pub format: String,
    pub alt_format: String,
}

#[derive(Debug, Clone)]
pub struct AudioConfig {
    pub volume_step: u8,
    pub mixer_command: String,
}

#[derive(Debug, Clone)]
pub struct NetworkConfig {
    pub click_command: String,
}

#[derive(Debug, Clone, Copy)]
pub struct TrayConfig {
    pub icon_size: u32,
    pub spacing: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleConfig {
    pub border_width: u32,
    pub corner_radius: u32,
    pub underline_height: u32,
    pub module_padding_x: u32,
    pub module_padding_y: u32,
    pub workspace_padding_x: u32,
    pub workspace_min_width: u32,
    pub tooltip_padding_x: u32,
    pub tooltip_padding_y: u32,
    pub tray_menu_padding: u32,
    pub tray_menu_item_padding: u32,
    pub tooltip_max_width: u32,
    pub urgent_foreground: Color,
    pub hover_background: Color,
    pub pressed_background: Color,
    pub disabled_foreground: Color,
}

impl StyleConfig {
    fn from_colors(colors: Colors) -> Self {
        Self {
            border_width: DEFAULT_BORDER_WIDTH,
            corner_radius: DEFAULT_BORDER_RADIUS,
            underline_height: DEFAULT_UNDERLINE_HEIGHT,
            module_padding_x: DEFAULT_MODULE_PADDING_X,
            module_padding_y: DEFAULT_MODULE_PADDING_Y,
            workspace_padding_x: DEFAULT_WORKSPACE_PADDING_X,
            workspace_min_width: DEFAULT_WORKSPACE_MIN_WIDTH,
            tooltip_padding_x: DEFAULT_TOOLTIP_PADDING_X,
            tooltip_padding_y: DEFAULT_TOOLTIP_PADDING_Y,
            tray_menu_padding: DEFAULT_TRAY_MENU_PADDING,
            tray_menu_item_padding: DEFAULT_TRAY_MENU_ITEM_PADDING,
            tooltip_max_width: DEFAULT_TOOLTIP_MAX_WIDTH,
            urgent_foreground: Color::from_rgb8(
                ((DEFAULT_URGENT_FOREGROUND >> 16) & 0xFF) as u8,
                ((DEFAULT_URGENT_FOREGROUND >> 8) & 0xFF) as u8,
                (DEFAULT_URGENT_FOREGROUND & 0xFF) as u8,
            ),
            hover_background: lighten_color(colors.border, 0.08),
            pressed_background: lighten_color(colors.border, 0.16),
            disabled_foreground: colors.border,
        }
    }
}

impl Default for StyleConfig {
    fn default() -> Self {
        Self::from_colors(Colors::default())
    }
}

fn lighten_color(color: Color, factor: f32) -> Color {
    let hsl = Hsl::from_color(Srgb::new(color.r, color.g, color.b));
    let rgb = Srgb::from_color(hsl.lighten(factor));
    Color {
        r: rgb.red.clamp(0.0, 1.0),
        g: rgb.green.clamp(0.0, 1.0),
        b: rgb.blue.clamp(0.0, 1.0),
        a: color.a,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MprisConfig {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub padding: u32,
    pub show_player: bool,
    pub show_album: bool,
    pub show_progress: bool,
    pub show_controls: bool,
    pub show_art: bool,
    pub art_size: u32,
    pub show_shuffle_loop: bool,
    pub show_player_picker: bool,
    pub close_on_unfocused: bool,
}

impl Default for MprisConfig {
    fn default() -> Self {
        Self {
            width: None,
            height: None,
            padding: DEFAULT_MPRIS_PADDING,
            show_player: false,
            show_album: true,
            show_progress: true,
            show_controls: true,
            show_art: true,
            art_size: DEFAULT_MPRIS_ART_SIZE,
            show_shuffle_loop: true,
            show_player_picker: true,
            close_on_unfocused: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BatteryConfig {
    pub warning: u8,
    pub critical: u8,
    pub click_command: Option<String>,
}

impl Default for BatteryConfig {
    fn default() -> Self {
        Self {
            warning: DEFAULT_BATTERY_WARNING,
            critical: DEFAULT_BATTERY_CRITICAL,
            click_command: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CpuConfig {
    pub click_command: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryConfig {
    pub click_command: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CustomModule {
    pub name: String,
    pub command: String,
    pub interval_ms: u64,
    pub click_command: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Intervals {
    pub clock_ms: u64,
    pub system_ms: u64,
    pub network_ms: u64,
    pub audio_ms: u64,
    pub audio_description_ms: u64,
}

impl Default for Intervals {
    fn default() -> Self {
        Self {
            clock_ms: DEFAULT_CLOCK_INTERVAL_MS,
            system_ms: DEFAULT_SYSTEM_INTERVAL_MS,
            network_ms: DEFAULT_NETWORK_INTERVAL_MS,
            audio_ms: DEFAULT_AUDIO_INTERVAL_MS,
            audio_description_ms: DEFAULT_AUDIO_DESCRIPTION_INTERVAL_MS,
        }
    }
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            format: DEFAULT_CLOCK_FORMAT.to_string(),
            alt_format: DEFAULT_CLOCK_ALT_FORMAT.to_string(),
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            volume_step: DEFAULT_VOLUME_STEP,
            mixer_command: DEFAULT_MIXER_COMMAND.to_string(),
        }
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            click_command: DEFAULT_NETWORK_CLICK_COMMAND.to_string(),
        }
    }
}

impl Default for TrayConfig {
    fn default() -> Self {
        Self {
            icon_size: DEFAULT_TRAY_ICON_SIZE,
            spacing: DEFAULT_TRAY_SPACING,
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
    pub clock: ClockConfig,
    pub audio: AudioConfig,
    pub network: NetworkConfig,
    pub tray: TrayConfig,
    pub intervals: Intervals,
    pub mpris: MprisConfig,
    pub style: StyleConfig,
    pub battery: BatteryConfig,
    pub cpu: CpuConfig,
    pub memory: MemoryConfig,
    pub custom: Vec<CustomModule>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            output: None,
            height: DEFAULT_BAR_HEIGHT,
            tooltip_delay_ms: DEFAULT_TOOLTIP_DELAY_MS,
            font: FontConfig {
                family: DEFAULT_FONT_FAMILY.to_string(),
                size: DEFAULT_FONT_SIZE,
                path: None,
            },
            colors: Colors::default(),
            modules: Modules::default(),
            clock: ClockConfig::default(),
            audio: AudioConfig::default(),
            network: NetworkConfig::default(),
            tray: TrayConfig::default(),
            intervals: Intervals::default(),
            mpris: MprisConfig::default(),
            style: StyleConfig::default(),
            battery: BatteryConfig {
                warning: DEFAULT_BATTERY_WARNING,
                critical: DEFAULT_BATTERY_CRITICAL,
                click_command: None,
            },
            cpu: CpuConfig::default(),
            memory: MemoryConfig::default(),
            custom: Vec::new(),
        }
    }
}

/// Classifies how a newly parsed configuration differs from the running one.
///
/// * `startup_only`: fields baked into the layer surface, font atlas, or
///   placement when the process starts. They are preserved from the running
///   config until retushell is restarted.
/// * worker fields: polling workers that need to be cancelled and respawned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReloadChanges {
    pub startup_only: bool,
    pub clock_worker: bool,
    pub system_worker: bool,
    pub audio_worker: bool,
    pub custom_workers: bool,
}

impl ReloadChanges {
    pub fn worker_restart_required(self) -> bool {
        self.clock_worker || self.system_worker || self.audio_worker || self.custom_workers
    }
}

impl Config {
    pub fn reload_changes(&self, next: &Config) -> ReloadChanges {
        ReloadChanges {
            startup_only: self.output != next.output
                || self.height != next.height
                || self.font.family != next.font.family
                || self.font.size != next.font.size
                || self.font.path != next.font.path,
            clock_worker: self.clock != next.clock
                || self.intervals.clock_ms != next.intervals.clock_ms,
            system_worker: self.intervals.system_ms != next.intervals.system_ms
                || self.intervals.network_ms != next.intervals.network_ms,
            audio_worker: self.intervals.audio_ms != next.intervals.audio_ms
                || self.intervals.audio_description_ms != next.intervals.audio_description_ms,
            custom_workers: !custom_modules_equal(&self.custom, &next.custom),
        }
    }

    /// Restores fields that cannot be changed without recreating the layer
    /// surface/process, so the rest of a reload can still be applied safely.
    pub fn preserve_startup_fields(&mut self, running: &Config) {
        self.output = running.output.clone();
        self.height = running.height;
        self.font = running.font.clone();
    }
}

fn custom_modules_equal(left: &[CustomModule], right: &[CustomModule]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.name == right.name
                && left.command == right.command
                && left.interval_ms == right.interval_ms
        })
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawConfig {
    general: RawGeneral,
    font: RawFont,
    colors: RawColors,
    modules: RawModules,
    clock: RawClock,
    audio: RawAudio,
    network: RawNetwork,
    tray: RawTray,
    intervals: RawIntervals,
    mpris: RawMpris,
    style: RawStyle,
    battery: RawBattery,
    cpu: RawCpu,
    memory: RawMemory,
    custom: BTreeMap<String, RawCustomModule>,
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
struct RawClock {
    format: Option<String>,
    alt_format: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawAudio {
    volume_step: Option<u8>,
    mixer_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawNetwork {
    click_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawTray {
    icon_size: Option<u32>,
    spacing: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawIntervals {
    clock_ms: Option<u64>,
    system_ms: Option<u64>,
    network_ms: Option<u64>,
    audio_ms: Option<u64>,
    audio_description_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawMpris {
    width: Option<u32>,
    height: Option<u32>,
    padding: Option<u32>,
    show_player: Option<bool>,
    show_album: Option<bool>,
    show_progress: Option<bool>,
    show_controls: Option<bool>,
    show_art: Option<bool>,
    art_size: Option<u32>,
    show_shuffle_loop: Option<bool>,
    show_player_picker: Option<bool>,
    close_on_unfocused: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawBattery {
    warning: Option<u8>,
    critical: Option<u8>,
    click_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawCpu {
    click_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawMemory {
    click_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawCustomModule {
    command: Option<String>,
    interval_ms: Option<u64>,
    click_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawStyle {
    border_width: Option<u32>,
    corner_radius: Option<u32>,
    underline_height: Option<u32>,
    module_padding_x: Option<u32>,
    module_padding_y: Option<u32>,
    workspace_padding_x: Option<u32>,
    workspace_min_width: Option<u32>,
    tooltip_padding_x: Option<u32>,
    tooltip_padding_y: Option<u32>,
    tray_menu_padding: Option<u32>,
    tray_menu_item_padding: Option<u32>,
    tooltip_max_width: Option<u32>,
    urgent_foreground: Option<String>,
    #[serde(alias = "hover", alias = "hover_bg")]
    hover_background: Option<String>,
    #[serde(alias = "pressed", alias = "pressed_bg")]
    pressed_background: Option<String>,
    #[serde(alias = "disabled", alias = "disabled_fg")]
    disabled_foreground: Option<String>,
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
    let (path, explicit) = resolve_config_path_inner(explicit_path);
    let Some(path) = path else {
        return Ok(Config::default());
    };
    load_path(&path, explicit)
}

pub fn resolve_config_path(explicit_path: Option<&Path>) -> Option<PathBuf> {
    resolve_config_path_inner(explicit_path).0
}

fn resolve_config_path_inner(explicit_path: Option<&Path>) -> (Option<PathBuf>, bool) {
    let env_path = env::var_os("RETUSHELL_CONFIG")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let explicit = explicit_path.is_some() || env_path.is_some();
    let path = match explicit_path {
        Some(path) => Some(path.to_path_buf()),
        None => env_path.or_else(default_config_path),
    };
    (path, explicit)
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
        background: parse_color(
            "colors.background",
            raw.colors.background,
            defaults.colors.background,
        )?,
        foreground: parse_color(
            "colors.foreground",
            raw.colors.foreground,
            defaults.colors.foreground,
        )?,
        light: parse_color("colors.light", raw.colors.light, defaults.colors.light)?,
        border: parse_color("colors.border", raw.colors.border, defaults.colors.border)?,
    };

    let mut custom = Vec::with_capacity(raw.custom.len());
    for (name, raw_custom) in raw.custom {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("custom module name must not be empty".to_string());
        }
        let command = parse_command(&format!("custom.{name}.command"), raw_custom.command, "")?;
        let interval_ms = parse_interval(
            &format!("custom.{name}.interval_ms"),
            raw_custom.interval_ms,
            DEFAULT_CUSTOM_INTERVAL_MS,
        )?;
        let click_command = parse_optional_command(
            &format!("custom.{name}.click_command"),
            raw_custom.click_command,
        )?;
        custom.push(CustomModule {
            name,
            command,
            interval_ms,
            click_command,
        });
    }

    let modules = Modules {
        left: parse_modules(raw.modules.left, &defaults.modules.left, "left", &custom)?,
        center: parse_modules(
            raw.modules.center,
            &defaults.modules.center,
            "center",
            &custom,
        )?,
        right: parse_modules(raw.modules.right, &defaults.modules.right, "right", &custom)?,
    };

    let clock = ClockConfig {
        format: parse_clock_format("clock.format", raw.clock.format, &defaults.clock.format)?,
        alt_format: parse_clock_format(
            "clock.alt_format",
            raw.clock.alt_format,
            &defaults.clock.alt_format,
        )?,
    };

    let volume_step = raw.audio.volume_step.unwrap_or(defaults.audio.volume_step);
    if !(1..=100).contains(&volume_step) {
        return Err(format!(
            "audio.volume_step must be between 1 and 100 (got {volume_step})"
        ));
    }
    let mixer_command = parse_command(
        "audio.mixer_command",
        raw.audio.mixer_command,
        &defaults.audio.mixer_command,
    )?;
    let click_command = parse_command(
        "network.click_command",
        raw.network.click_command,
        &defaults.network.click_command,
    )?;

    let icon_size = raw.tray.icon_size.unwrap_or(defaults.tray.icon_size);
    if !(1..=128).contains(&icon_size) {
        return Err(format!(
            "tray.icon_size must be between 1 and 128 (got {icon_size})"
        ));
    }
    let spacing = raw.tray.spacing.unwrap_or(defaults.tray.spacing);
    if spacing > 64 {
        return Err(format!(
            "tray.spacing must be between 0 and 64 (got {spacing})"
        ));
    }

    let intervals = Intervals {
        clock_ms: parse_interval(
            "intervals.clock_ms",
            raw.intervals.clock_ms,
            defaults.intervals.clock_ms,
        )?,
        system_ms: parse_interval(
            "intervals.system_ms",
            raw.intervals.system_ms,
            defaults.intervals.system_ms,
        )?,
        network_ms: parse_interval(
            "intervals.network_ms",
            raw.intervals.network_ms,
            defaults.intervals.network_ms,
        )?,
        audio_ms: parse_interval(
            "intervals.audio_ms",
            raw.intervals.audio_ms,
            defaults.intervals.audio_ms,
        )?,
        audio_description_ms: parse_interval(
            "intervals.audio_description_ms",
            raw.intervals.audio_description_ms,
            defaults.intervals.audio_description_ms,
        )?,
    };

    let mpris_width = raw.mpris.width;
    if let Some(width) = mpris_width
        && !(160..=2000).contains(&width)
    {
        return Err(format!(
            "mpris.width must be between 160 and 2000 (got {width})"
        ));
    }
    let mpris_height = raw.mpris.height;
    if let Some(height) = mpris_height
        && !(80..=1200).contains(&height)
    {
        return Err(format!(
            "mpris.height must be between 80 and 1200 (got {height})"
        ));
    }
    let mpris_padding = raw.mpris.padding.unwrap_or(defaults.mpris.padding);
    if mpris_padding > 64 {
        return Err(format!(
            "mpris.padding must be between 0 and 64 (got {mpris_padding})"
        ));
    }
    let mpris_art_size = raw.mpris.art_size.unwrap_or(defaults.mpris.art_size);
    if !(16..=256).contains(&mpris_art_size) {
        return Err(format!(
            "mpris.art_size must be between 16 and 256 (got {mpris_art_size})"
        ));
    }
    let mpris = MprisConfig {
        width: mpris_width,
        height: mpris_height,
        padding: mpris_padding,
        show_player: raw.mpris.show_player.unwrap_or(defaults.mpris.show_player),
        show_album: raw.mpris.show_album.unwrap_or(defaults.mpris.show_album),
        show_progress: raw
            .mpris
            .show_progress
            .unwrap_or(defaults.mpris.show_progress),
        show_controls: raw
            .mpris
            .show_controls
            .unwrap_or(defaults.mpris.show_controls),
        show_art: raw.mpris.show_art.unwrap_or(defaults.mpris.show_art),
        art_size: mpris_art_size,
        show_shuffle_loop: raw
            .mpris
            .show_shuffle_loop
            .unwrap_or(defaults.mpris.show_shuffle_loop),
        show_player_picker: raw
            .mpris
            .show_player_picker
            .unwrap_or(defaults.mpris.show_player_picker),
        close_on_unfocused: raw
            .mpris
            .close_on_unfocused
            .unwrap_or(defaults.mpris.close_on_unfocused),
    };

    let battery_warning = raw.battery.warning.unwrap_or(defaults.battery.warning);
    if battery_warning > 100 {
        return Err(format!(
            "battery.warning must be between 0 and 100 (got {battery_warning})"
        ));
    }
    let battery_critical = raw.battery.critical.unwrap_or(defaults.battery.critical);
    if battery_critical > 100 {
        return Err(format!(
            "battery.critical must be between 0 and 100 (got {battery_critical})"
        ));
    }
    if battery_critical > battery_warning {
        return Err(format!(
            "battery.critical ({battery_critical}) must not exceed battery.warning ({battery_warning})"
        ));
    }
    let battery = BatteryConfig {
        warning: battery_warning,
        critical: battery_critical,
        click_command: parse_optional_command("battery.click_command", raw.battery.click_command)?,
    };
    let cpu = CpuConfig {
        click_command: parse_optional_command("cpu.click_command", raw.cpu.click_command)?,
    };
    let memory = MemoryConfig {
        click_command: parse_optional_command("memory.click_command", raw.memory.click_command)?,
    };

    let default_style = StyleConfig::from_colors(colors);
    let style = StyleConfig {
        border_width: parse_bounded_u32(
            "style.border_width",
            raw.style.border_width,
            default_style.border_width,
            0,
            32,
        )?,
        corner_radius: parse_bounded_u32(
            "style.corner_radius",
            raw.style.corner_radius,
            default_style.corner_radius,
            0,
            64,
        )?,
        underline_height: parse_bounded_u32(
            "style.underline_height",
            raw.style.underline_height,
            default_style.underline_height,
            0,
            16,
        )?,
        module_padding_x: parse_bounded_u32(
            "style.module_padding_x",
            raw.style.module_padding_x,
            default_style.module_padding_x,
            0,
            64,
        )?,
        module_padding_y: parse_bounded_u32(
            "style.module_padding_y",
            raw.style.module_padding_y,
            default_style.module_padding_y,
            0,
            64,
        )?,
        workspace_padding_x: parse_bounded_u32(
            "style.workspace_padding_x",
            raw.style.workspace_padding_x,
            default_style.workspace_padding_x,
            0,
            64,
        )?,
        workspace_min_width: parse_bounded_u32(
            "style.workspace_min_width",
            raw.style.workspace_min_width,
            default_style.workspace_min_width,
            0,
            512,
        )?,
        tooltip_padding_x: parse_bounded_u32(
            "style.tooltip_padding_x",
            raw.style.tooltip_padding_x,
            default_style.tooltip_padding_x,
            0,
            64,
        )?,
        tooltip_padding_y: parse_bounded_u32(
            "style.tooltip_padding_y",
            raw.style.tooltip_padding_y,
            default_style.tooltip_padding_y,
            0,
            64,
        )?,
        tray_menu_padding: parse_bounded_u32(
            "style.tray_menu_padding",
            raw.style.tray_menu_padding,
            default_style.tray_menu_padding,
            0,
            64,
        )?,
        tray_menu_item_padding: parse_bounded_u32(
            "style.tray_menu_item_padding",
            raw.style.tray_menu_item_padding,
            default_style.tray_menu_item_padding,
            0,
            64,
        )?,
        tooltip_max_width: parse_bounded_u32(
            "style.tooltip_max_width",
            raw.style.tooltip_max_width,
            default_style.tooltip_max_width,
            80,
            2000,
        )?,
        urgent_foreground: parse_color(
            "style.urgent_foreground",
            raw.style.urgent_foreground,
            default_style.urgent_foreground,
        )?,
        hover_background: parse_color(
            "style.hover_background",
            raw.style.hover_background,
            default_style.hover_background,
        )?,
        pressed_background: parse_color(
            "style.pressed_background",
            raw.style.pressed_background,
            default_style.pressed_background,
        )?,
        disabled_foreground: parse_color(
            "style.disabled_foreground",
            raw.style.disabled_foreground,
            default_style.disabled_foreground,
        )?,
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
            family: font_family.to_string(),
            size: font_size,
            path: font_path,
        },
        colors,
        modules,
        clock,
        audio: AudioConfig {
            volume_step,
            mixer_command,
        },
        network: NetworkConfig { click_command },
        tray: TrayConfig { icon_size, spacing },
        intervals,
        mpris,
        style,
        battery,
        cpu,
        memory,
        custom,
    })
}

fn parse_clock_format(key: &str, value: Option<String>, default: &str) -> Result<String, String> {
    let format = value.unwrap_or_else(|| default.to_string());
    if format.trim().is_empty() {
        return Err(format!("{key} must not be empty"));
    }
    if chrono::format::StrftimeItems::new(&format)
        .any(|item| matches!(item, chrono::format::Item::Error))
    {
        return Err(format!("{key}: invalid chrono format string `{format}`"));
    }
    Ok(format)
}

fn parse_command(key: &str, value: Option<String>, default: &str) -> Result<String, String> {
    let command = value.unwrap_or_else(|| default.to_string());
    let command = command.trim();
    if command.is_empty() {
        return Err(format!("{key} must not be empty"));
    }
    Ok(command.to_string())
}

fn parse_optional_command(_key: &str, value: Option<String>) -> Result<Option<String>, String> {
    let Some(command) = value else {
        return Ok(None);
    };
    let command = command.trim();
    if command.is_empty() {
        return Ok(None);
    }
    Ok(Some(command.to_string()))
}

fn parse_interval(key: &str, value: Option<u64>, default: u64) -> Result<u64, String> {
    let interval = value.unwrap_or(default);
    if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&interval) {
        return Err(format!(
            "{key} must be between {MIN_INTERVAL_MS} and {MAX_INTERVAL_MS} ms (got {interval})"
        ));
    }
    Ok(interval)
}

fn parse_bounded_u32(
    key: &str,
    value: Option<u32>,
    default: u32,
    min: u32,
    max: u32,
) -> Result<u32, String> {
    let value = value.unwrap_or(default);
    if !(min..=max).contains(&value) {
        return Err(format!(
            "{key} must be between {min} and {max} (got {value})"
        ));
    }
    Ok(value)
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
    } else if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(path)
}

fn parse_color(key: &str, value: Option<String>, default: Color) -> Result<Color, String> {
    let Some(value) = value else {
        return Ok(default);
    };
    let value = value.trim();
    let color =
        csscolorparser::parse(value).map_err(|_| format!("{key}: invalid CSS color `{value}`"))?;
    Ok(Color {
        r: color.r.clamp(0.0, 1.0),
        g: color.g.clamp(0.0, 1.0),
        b: color.b.clamp(0.0, 1.0),
        a: color.a.clamp(0.0, 1.0),
    })
}

fn parse_modules(
    raw: Option<Vec<String>>,
    default: &[ModuleId],
    region: &str,
    custom: &[CustomModule],
) -> Result<Vec<ModuleId>, String> {
    let Some(raw) = raw else {
        return Ok(default.to_vec());
    };
    raw.into_iter()
        .map(|name| {
            ModuleId::parse(&name, custom).ok_or_else(|| {
                let mut valid = ModuleId::ALL
                    .iter()
                    .map(|module| module.name().to_string())
                    .collect::<Vec<_>>();
                valid.extend(
                    custom
                        .iter()
                        .map(|module| format!("custom.{}", module.name)),
                );
                let valid = valid.join(", ");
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
        assert_eq!(
            config.modules.left,
            vec![ModuleId::Workspaces, ModuleId::Mpris]
        );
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

            [clock]
            format = "%H:%M"
            alt_format = "%Y-%m-%d"

            [audio]
            volume_step = 5
            mixer_command = "pavucontrol"

            [network]
            click_command = "nm-connection-editor"

            [tray]
            icon_size = 16
            spacing = 6

            [intervals]
            clock_ms = 250
            system_ms = 2000
            network_ms = 5000
            audio_ms = 750
            audio_description_ms = 15000

            [mpris]
            width = 420
            height = 220
            padding = 16
            show_player = true
            show_album = false
            show_progress = false
            show_controls = false
            close_on_unfocused = true

            [style]
            border_width = 2
            corner_radius = 6
            underline_height = 3
            module_padding_x = 12
            module_padding_y = 4
            workspace_padding_x = 10
            workspace_min_width = 30
            tooltip_padding_x = 14
            tooltip_padding_y = 12
            tray_menu_padding = 8
            tray_menu_item_padding = 12
            hover = "rgb(10, 20, 30)"
            pressed = "hsl(0, 0%, 50%)"
            disabled = "rebeccapurple"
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
        assert_eq!(config.modules.right, vec![ModuleId::Network, ModuleId::Cpu]);
        assert_eq!(config.clock.format, "%H:%M");
        assert_eq!(config.clock.alt_format, "%Y-%m-%d");
        assert_eq!(config.audio.volume_step, 5);
        assert_eq!(config.audio.mixer_command, "pavucontrol");
        assert_eq!(config.network.click_command, "nm-connection-editor");
        assert_eq!(config.tray.icon_size, 16);
        assert_eq!(config.tray.spacing, 6);
        assert_eq!(config.intervals.clock_ms, 250);
        assert_eq!(config.intervals.system_ms, 2000);
        assert_eq!(config.intervals.network_ms, 5000);
        assert_eq!(config.intervals.audio_ms, 750);
        assert_eq!(config.intervals.audio_description_ms, 15000);
        assert_eq!(config.mpris.width, Some(420));
        assert_eq!(config.mpris.height, Some(220));
        assert_eq!(config.mpris.padding, 16);
        assert!(config.mpris.show_player);
        assert!(!config.mpris.show_album);
        assert!(!config.mpris.show_progress);
        assert!(!config.mpris.show_controls);
        assert!(config.mpris.close_on_unfocused);
        assert_eq!(config.style.border_width, 2);
        assert_eq!(config.style.corner_radius, 6);
        assert_eq!(config.style.underline_height, 3);
        assert_eq!(config.style.module_padding_x, 12);
        assert_eq!(config.style.module_padding_y, 4);
        assert_eq!(config.style.workspace_padding_x, 10);
        assert_eq!(config.style.workspace_min_width, 30);
        assert_eq!(config.style.tooltip_padding_x, 14);
        assert_eq!(config.style.tooltip_padding_y, 12);
        assert_eq!(config.style.tray_menu_padding, 8);
        assert_eq!(config.style.tray_menu_item_padding, 12);
        assert_eq!(config.style.hover_background, Color::from_rgb8(10, 20, 30));
        assert_eq!(
            config.style.pressed_background,
            Color::from_rgb(0.5, 0.5, 0.5)
        );
        assert_eq!(
            config.style.disabled_foreground,
            Color::from_rgb8(0x66, 0x33, 0x99)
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
        assert_eq!(example.clock.format, defaults.clock.format);
        assert_eq!(example.clock.alt_format, defaults.clock.alt_format);
        assert_eq!(example.audio.volume_step, defaults.audio.volume_step);
        assert_eq!(example.audio.mixer_command, defaults.audio.mixer_command);
        assert_eq!(
            example.network.click_command,
            defaults.network.click_command
        );
        assert_eq!(example.tray.icon_size, defaults.tray.icon_size);
        assert_eq!(example.tray.spacing, defaults.tray.spacing);
        assert_eq!(example.intervals.clock_ms, defaults.intervals.clock_ms);
        assert_eq!(example.intervals.system_ms, defaults.intervals.system_ms);
        assert_eq!(example.intervals.network_ms, defaults.intervals.network_ms);
        assert_eq!(example.intervals.audio_ms, defaults.intervals.audio_ms);
        assert_eq!(
            example.intervals.audio_description_ms,
            defaults.intervals.audio_description_ms
        );
        assert_eq!(example.mpris.width, defaults.mpris.width);
        assert_eq!(example.mpris.height, defaults.mpris.height);
        assert_eq!(example.mpris.padding, defaults.mpris.padding);
        assert_eq!(example.mpris.show_player, defaults.mpris.show_player);
        assert_eq!(example.mpris.show_album, defaults.mpris.show_album);
        assert_eq!(example.mpris.show_progress, defaults.mpris.show_progress);
        assert_eq!(example.mpris.show_controls, defaults.mpris.show_controls);
        assert_eq!(
            example.mpris.close_on_unfocused,
            defaults.mpris.close_on_unfocused
        );
        assert_eq!(example.style, defaults.style);
        assert_eq!(example.mpris.show_art, defaults.mpris.show_art);
        assert_eq!(example.mpris.art_size, defaults.mpris.art_size);
        assert_eq!(
            example.mpris.show_shuffle_loop,
            defaults.mpris.show_shuffle_loop
        );
        assert_eq!(
            example.mpris.show_player_picker,
            defaults.mpris.show_player_picker
        );
        assert_eq!(example.battery.warning, defaults.battery.warning);
        assert_eq!(example.battery.critical, defaults.battery.critical);
        assert_eq!(
            example.battery.click_command,
            defaults.battery.click_command
        );
        assert_eq!(example.cpu.click_command, defaults.cpu.click_command);
        assert_eq!(example.memory.click_command, defaults.memory.click_command);
        assert!(example.custom.is_empty());
    }

    #[test]
    fn parses_custom_modules_and_daily_driver_options() {
        let config = parse(
            r#"
            [modules]
            left = ["battery", "microphone", "custom.hello", "custom:weather"]

            [battery]
            warning = 25
            critical = 15
            click_command = "upower -d"

            [cpu]
            click_command = "foot -e btop"

            [memory]
            click_command = "foot -e htop"

            [style]
            tooltip_max_width = 400
            urgent_foreground = "red"

            [mpris]
            show_art = false
            art_size = 96
            show_shuffle_loop = false
            show_player_picker = false

            [custom.hello]
            command = "echo hello"
            interval_ms = 5000
            click_command = "notify-send hello"

            [custom.weather]
            command = "echo sunny"
            "#,
        )
        .expect("valid config");
        assert_eq!(
            config.modules.left,
            vec![
                ModuleId::Battery,
                ModuleId::Microphone,
                ModuleId::Custom(0),
                ModuleId::Custom(1),
            ]
        );
        assert_eq!(config.battery.warning, 25);
        assert_eq!(config.battery.critical, 15);
        assert_eq!(config.battery.click_command.as_deref(), Some("upower -d"));
        assert_eq!(config.cpu.click_command.as_deref(), Some("foot -e btop"));
        assert_eq!(config.memory.click_command.as_deref(), Some("foot -e htop"));
        assert_eq!(config.style.tooltip_max_width, 400);
        assert_eq!(config.style.urgent_foreground, Color::from_rgb8(255, 0, 0));
        assert!(!config.mpris.show_art);
        assert_eq!(config.mpris.art_size, 96);
        assert!(!config.mpris.show_shuffle_loop);
        assert!(!config.mpris.show_player_picker);
        assert_eq!(config.custom.len(), 2);
        assert_eq!(config.custom[0].name, "hello");
        assert_eq!(config.custom[0].command, "echo hello");
        assert_eq!(config.custom[0].interval_ms, 5000);
        assert_eq!(
            config.custom[0].click_command.as_deref(),
            Some("notify-send hello")
        );
        assert_eq!(config.custom[1].name, "weather");
        assert_eq!(config.custom[1].interval_ms, DEFAULT_CUSTOM_INTERVAL_MS);
        assert_eq!(config.custom[1].click_command, None);
    }

    #[test]
    fn accepts_css_colors_and_derives_state_colors() {
        let config = parse(
            r#"
            [colors]
            background = "black"
            foreground = "rgb(255 255 255 / 50%)"
            border = "hsl(0 0% 32%)"

            [style]
            hover = "oklch(0.5 0.1 200)"
            "#,
        )
        .expect("valid css colors");
        assert_eq!(config.colors.background, Color::from_rgb8(0, 0, 0));
        assert_eq!(config.colors.foreground.r, 1.0);
        assert_eq!(config.colors.foreground.a, 0.5);
        assert_eq!(config.colors.border, Color::from_rgb(0.32, 0.32, 0.32));
        let derived = StyleConfig::from_colors(config.colors);
        assert!(
            config.style.hover_background != derived.hover_background,
            "explicit style.hover should override derived default"
        );
        assert_eq!(config.style.pressed_background, derived.pressed_background);
        assert!(config.style.hover_background.r > 0.0 || config.style.hover_background.g > 0.0);
    }

    #[test]
    fn rejects_invalid_new_options() {
        let error = parse("[clock]\nformat = \"%Q\"\n").unwrap_err();
        assert!(error.contains("clock.format"));

        let error = parse("[audio]\nvolume_step = 0\n").unwrap_err();
        assert!(error.contains("audio.volume_step"));

        let error = parse("[audio]\nmixer_command = \"  \"\n").unwrap_err();
        assert!(error.contains("audio.mixer_command"));

        let error = parse("[network]\nclick_command = \"\"\n").unwrap_err();
        assert!(error.contains("network.click_command"));

        let error = parse("[tray]\nicon_size = 0\n").unwrap_err();
        assert!(error.contains("tray.icon_size"));

        let error = parse("[tray]\nspacing = 65\n").unwrap_err();
        assert!(error.contains("tray.spacing"));

        let error = parse("[intervals]\nsystem_ms = 10\n").unwrap_err();
        assert!(error.contains("intervals.system_ms"));

        let error = parse("[intervals]\naudio_ms = 4000000\n").unwrap_err();
        assert!(error.contains("intervals.audio_ms"));

        let error = parse("[mpris]\nwidth = 100\n").unwrap_err();
        assert!(error.contains("mpris.width"));

        let error = parse("[mpris]\nheight = 50\n").unwrap_err();
        assert!(error.contains("mpris.height"));

        let error = parse("[mpris]\npadding = 65\n").unwrap_err();
        assert!(error.contains("mpris.padding"));

        let error = parse("[style]\nborder_width = 33\n").unwrap_err();
        assert!(error.contains("style.border_width"));

        let error = parse("[style]\ncorner_radius = 65\n").unwrap_err();
        assert!(error.contains("style.corner_radius"));

        let error = parse("[style]\nworkspace_min_width = 513\n").unwrap_err();
        assert!(error.contains("style.workspace_min_width"));

        let error = parse("[style]\nhover = \"not-a-color\"\n").unwrap_err();
        assert!(error.contains("style.hover_background"));

        let error = parse("[style]\ntooltip_max_width = 50\n").unwrap_err();
        assert!(error.contains("style.tooltip_max_width"));

        let error = parse("[mpris]\nart_size = 8\n").unwrap_err();
        assert!(error.contains("mpris.art_size"));

        let error = parse("[battery]\nwarning = 10\ncritical = 20\n").unwrap_err();
        assert!(error.contains("battery.critical"));

        let error = parse("[battery]\nwarning = 101\n").unwrap_err();
        assert!(error.contains("battery.warning"));

        let config = parse("[cpu]\nclick_command = \"   \"\n").expect("empty activates nothing");
        assert_eq!(config.cpu.click_command, None);

        let error = parse("[custom.foo]\ncommand = \"   \"\n").unwrap_err();
        assert!(error.contains("custom.foo.command"));

        let error = parse("[custom.foo]\ncommand = \"true\"\ninterval_ms = 10\n").unwrap_err();
        assert!(error.contains("custom.foo.interval_ms"));

        let error = parse("[modules]\nleft = [\"custom.missing\"]\n").unwrap_err();
        assert!(error.contains("unknown module `custom.missing`"));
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

    #[test]
    fn classifies_live_and_worker_reload_changes() {
        let base = Config::default();
        let mut colors = base.clone();
        colors.colors.foreground = Color::from_rgb8(1, 2, 3);
        assert_eq!(
            base.reload_changes(&colors),
            ReloadChanges::default(),
            "colors apply live without restarting workers"
        );

        let mut startup = base.clone();
        startup.height = 40;
        startup.font.family = "Other Font".into();
        let changes = base.reload_changes(&startup);
        assert!(changes.startup_only);
        assert!(!changes.worker_restart_required());

        let mut clock = base.clone();
        clock.clock.format = "%H:%M".into();
        assert!(base.reload_changes(&clock).clock_worker);
        let mut clock_interval = base.clone();
        clock_interval.intervals.clock_ms = 1000;
        assert!(base.reload_changes(&clock_interval).clock_worker);
        let mut system_interval = base.clone();
        system_interval.intervals.network_ms = 9000;
        assert!(base.reload_changes(&system_interval).system_worker);
        let mut audio_interval = base.clone();
        audio_interval.intervals.audio_ms = 250;
        assert!(base.reload_changes(&audio_interval).audio_worker);

        let mut custom = base.clone();
        custom.custom.push(CustomModule {
            name: "weather".into(),
            command: "echo sunny".into(),
            interval_ms: 60_000,
            click_command: None,
        });
        let changes = base.reload_changes(&custom);
        assert!(changes.custom_workers);
        let mut click_only = custom.clone();
        click_only.custom[0].click_command = Some("echo click".into());
        assert!(!custom.reload_changes(&click_only).custom_workers);
    }

    #[test]
    fn reload_preserves_startup_fields_only() {
        let running = Config::default();
        let mut next = parse(
            r##"
            [general]
            height = 44
            output = "HDMI-A-1"
            [font]
            family = "Other"
            size = 18
            [colors]
            background = "#000000"
            "##,
        )
        .unwrap();
        next.preserve_startup_fields(&running);
        assert_eq!(next.height, running.height);
        assert_eq!(next.output, running.output);
        assert_eq!(next.font.family, running.font.family);
        assert_eq!(next.font.size, running.font.size);
        assert_eq!(next.colors.background, Color::from_rgb8(0, 0, 0));
    }
}
