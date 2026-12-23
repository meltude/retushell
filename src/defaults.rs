use iced::Color;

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

pub const LEFT_MODULES: &[ModuleId] = &[ModuleId::Workspaces, ModuleId::Mpris];
pub const CENTER_MODULES: &[ModuleId] = &[ModuleId::Window];
pub const RIGHT_MODULES: &[ModuleId] = &[
    ModuleId::Mode,
    ModuleId::Clock,
    ModuleId::Pulseaudio,
    ModuleId::Cpu,
    ModuleId::Memory,
    ModuleId::Tray,
    ModuleId::Network,
    ModuleId::Language,
];

pub const FONT_FAMILY: &str = "Mononoki Nerd Font Propo";
pub const FONT_SIZE: f32 = 13.0;
pub const BAR_HEIGHT: u32 = 28;
pub const TOOLTIP_DELAY_MS: u64 = 350;
pub const CLOCK_FORMAT: &str = " %I:%M %p";
pub const CLOCK_ALT_FORMAT: &str = " %A | %e %B";

pub const BACKGROUND: Color = Color::from_rgb8(0x10, 0x10, 0x10);
pub const FOREGROUND: Color = Color::from_rgb8(0xB9, 0xB9, 0xB9);
pub const LIGHT: Color = Color::from_rgb8(0xF7, 0xF7, 0xF7);
pub const BORDER: Color = Color::from_rgb8(0x52, 0x52, 0x52);
pub const URGENT_FOREGROUND: Color = Color::from_rgb8(0xE0, 0x6C, 0x75);
pub const HOVER_BACKGROUND: Color = Color {
    r: 0.375_843_14,
    g: 0.375_843_14,
    b: 0.375_843_14,
    a: 1.0,
};
pub const PRESSED_BACKGROUND: Color = Color {
    r: 0.430_117_67,
    g: 0.430_117_67,
    b: 0.430_117_67,
    a: 1.0,
};

#[derive(Debug, Clone, Copy)]
pub struct Style {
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

pub const STYLE: Style = Style {
    border_width: 1,
    corner_radius: 0,
    underline_height: 2,
    module_padding_x: 10,
    module_padding_y: 2,
    workspace_padding_x: 8,
    workspace_min_width: 24,
    tooltip_padding_x: 10,
    tooltip_padding_y: 8,
    tray_menu_padding: 6,
    tray_menu_item_padding: 10,
    tooltip_max_width: 320,
    urgent_foreground: URGENT_FOREGROUND,
    hover_background: HOVER_BACKGROUND,
    pressed_background: PRESSED_BACKGROUND,
    disabled_foreground: BORDER,
};

pub const VOLUME_STEP: u8 = 1;
pub const MIXER_COMMAND: &str = "foot -e wiremix";
pub const NETWORK_CLICK_COMMAND: &str = "foot -e iwctl";
pub const TRAY_ICON_SIZE: u32 = 13;
pub const TRAY_SPACING: u32 = 10;
pub const CLOCK_INTERVAL_MS: u64 = 500;
pub const SYSTEM_INTERVAL_MS: u64 = 1_000;
pub const NETWORK_INTERVAL_MS: u64 = 3_000;
pub const AUDIO_INTERVAL_MS: u64 = 500;
pub const AUDIO_DESCRIPTION_INTERVAL_MS: u64 = 10_000;
pub const MPRIS_PADDING: u32 = 12;
pub const MPRIS_ART_SIZE: u32 = 64;
