mod audio;
mod compositor_integration;
mod config;
mod mpris;
mod system;
mod tray;
mod util;

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{Datelike, Local, NaiveDate};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::StreamExt;
use iced::mouse::ScrollDelta;
use iced::widget::button;
use iced::widget::container;
use iced::widget::text::Text;
use iced::widget::{
    Space, button as button_widget, column, container as container_widget, image, mouse_area,
    row, stack, svg, text as text_widget,
};
use iced::{
    Alignment, Border, Color, ContentFit, Element, Font, Length, Padding, Pixels, Shadow,
    Subscription, Task, Theme, border::Radius,
};
use iced_layershell::build_pattern::daemon;
use iced_layershell::reexport::{
    Anchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption,
};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;

use config::{Config, ModuleId};

fn main() -> iced_layershell::Result {
    let cli = match parse_args() {
        Ok(Some(cli)) => cli,
        Ok(None) => std::process::exit(0),
        Err(error) => {
            eprintln!("retushell: {error}\n\n{}", usage());
            std::process::exit(2);
        }
    };

    let config = match config::load(cli.config.as_deref()) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("retushell: config error: {error}");
            std::process::exit(1);
        }
    };

    let output = cli.output.or_else(|| config.output.clone());
    let start_mode = match &output {
        Some(output) => StartMode::TargetScreen(output.clone()),
        None => StartMode::Active,
    };
    let app_output = output.clone();
    let app_config = config.clone();

    let font_family = config.font.family;
    let font_size = config.font.size;
    let bar_height = config.height;
    let colors = config.colors;

    iced_layershell::disable_clipboard();

    let settings = Settings {
        fonts: load_fonts(&config),
        default_font: Font {
            family: iced::font::Family::Name(font_family),
            ..Font::default()
        },
        default_text_size: Pixels(font_size),
        antialiasing: true,
        layer_settings: LayerShellSettings {
            size: Some((0, bar_height)),
            exclusive_zone: bar_height as i32,
            anchor: Anchor::Top | Anchor::Left | Anchor::Right,
            layer: Layer::Top,
            margin: (0, 0, 0, 0),
            keyboard_interactivity: KeyboardInteractivity::None,
            events_transparent: false,
            start_mode,
        },
        ..Default::default()
    };

    daemon(
        move || App::new(app_output.clone(), app_config.clone()),
        "retushell",
        App::update,
        App::view,
    )
    .style(move |state: &App, _theme: &Theme| {
        // iced_tiny_skia's text damage bounds can be ~1px too tight when text
        // changes or shifts, leaving stray glyph columns behind. Alternating
        // between two visually identical background colors forces a full
        // surface redraw on content updates.
        let background_color = if state.render_toggle {
            Color {
                a: 0.999_999_94,
                ..colors.background
            }
        } else {
            colors.background
        };
        iced::theme::Style {
            background_color,
            text_color: colors.foreground,
        }
    })
    .subscription(App::subscription)
    .settings(settings)
    .run()
}

struct Cli {
    config: Option<PathBuf>,
    output: Option<String>,
}

fn parse_args() -> Result<Option<Cli>, String> {
    let mut config = None;
    let mut output = None;
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(None);
            }
            "-c" | "--config" => {
                let path = args
                    .next()
                    .ok_or_else(|| format!("{arg} requires a path"))?;
                config = Some(PathBuf::from(path));
            }
            value if value.starts_with("--config=") => {
                config = Some(PathBuf::from(&value["--config=".len()..]));
            }
            value if value.starts_with('-') => {
                return Err(format!("unknown option `{value}`"));
            }
            value => {
                if output.is_some() {
                    return Err(format!("unexpected argument `{value}`"));
                }
                output = Some(value.to_string());
            }
        }
    }

    Ok(Some(Cli { config, output }))
}

fn usage() -> &'static str {
    "Usage: retushell [OPTIONS] [OUTPUT]

Options:
  -c, --config <PATH>  Path to config.toml
  -h, --help           Show this help

Without --config, retushell reads $RETUSHELL_CONFIG, then
$XDG_CONFIG_HOME/retushell/config.toml (~/.config/retushell/config.toml)."
}

fn load_fonts(config: &Config) -> Vec<Cow<'static, [u8]>> {
    if let Some(path) = &config.font.path {
        match std::fs::read(path) {
            Ok(bytes) => return vec![Cow::Owned(bytes)],
            Err(error) => {
                eprintln!(
                    "retushell: failed to load font {}: {error}; falling back to fontconfig",
                    path.display()
                );
            }
        }
    }

    let output = util::command("fc-match")
        .args(["--format=%{file}", config.font.family])
        .output();
    if let Ok(output) = output {
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !path.is_empty() {
            if let Ok(bytes) = std::fs::read(&path) {
                return vec![Cow::Owned(bytes)];
            }
        }
    }
    Vec::new()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TooltipKind {
    Clock,
    Network,
    Language,
    Pulse,
    Cpu,
    Memory,
}

#[derive(Debug, Clone, Copy)]
struct TooltipWindow {
    id: iced::window::Id,
    kind: TooltipKind,
}

struct PendingTrayMenu {
    service: String,
    menu_path: String,
}

struct TrayMenuPopup {
    id: iced::window::Id,
    service: String,
    menu_path: String,
    levels: Vec<Vec<tray::MenuItem>>,
    anchor_x: f32,
}

struct App {
    config: Config,
    render_toggle: bool,
    bar_output: Option<String>,
    workspaces: Vec<compositor_integration::Workspace>,
    window_title: Option<String>,
    mode: String,
    language: String,
    clock_main: String,
    clock_alt: String,
    clock_alt_mode: bool,
    audio: audio::AudioState,
    cpu: u8,
    memory: u8,
    network: system::NetworkInfo,
    mpris: Option<mpris::MprisInfo>,
    tray: Vec<tray::TrayItem>,
    events: Arc<Mutex<Option<UnboundedReceiver<Message>>>>,
    sender: UnboundedSender<Message>,
    main_window: Option<iced::window::Id>,
    main_width: f32,
    cursor: Option<(f32, f32)>,
    hovered_tooltip: Option<TooltipKind>,
    hover_generation: u64,
    tooltip: Option<TooltipWindow>,
    mpris_popup: Option<iced::window::Id>,
    tray_menu: Option<TrayMenuPopup>,
    pending_tray_menu: Option<PendingTrayMenu>,
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
enum Message {
    Workspaces(Vec<compositor_integration::Workspace>),
    WindowTitle(Option<String>),
    Mode(String),
    Language(String),
    Clock { main: String, alt: String },
    Cpu(u8),
    Memory(u8),
    Network(system::NetworkInfo),
    Audio(audio::AudioState),
    Mpris(Option<mpris::MprisInfo>),
    Tray(Vec<tray::TrayItem>),
    WorkspaceClicked(String),
    ClockToggle,
    PulseClick,
    PulseScroll(bool),
    NetworkClick,
    TrayPrimary(String, String),
    TraySecondary(String, String),
    TrayContext(String, String),
    CursorMoved(iced::window::Id, f32, f32),
    WindowOpened(iced::window::Id, f32),
    WindowResized(iced::window::Id, f32),
    WindowClosed(iced::window::Id),
    TooltipEnter(TooltipKind),
    TooltipExit(TooltipKind),
    TooltipReady(TooltipKind, u64),
    MprisToggle,
    MprisClose,
    MprisControl(String, mpris::MprisAction),
    EscapePressed(iced::window::Id),
    WindowUnfocused(iced::window::Id),
    TrayMenuLoaded(
        String,
        String,
        f32,
        Result<Vec<tray::MenuItem>, String>,
    ),
    TrayMenuActivate(i32),
    TrayMenuBack,
    TrayMenuClose,
}

impl App {
    fn new(bar_output: Option<String>, config: Config) -> Self {
        let (tx, rx) = unbounded();
        compositor_integration::spawn_worker(tx.clone());
        system::spawn_workers(tx.clone(), config.clock.clone(), config.intervals);
        audio::spawn_worker(tx.clone(), config.intervals);
        mpris::spawn_worker(tx.clone());
        tray::spawn_worker(tx.clone());
        let sender = tx.clone();
        drop(tx);

        Self {
            config,
            render_toggle: false,
            bar_output,
            workspaces: Vec::new(),
            window_title: None,
            mode: String::new(),
            language: String::new(),
            clock_main: String::new(),
            clock_alt: String::new(),
            clock_alt_mode: false,
            audio: audio::AudioState {
                volume: 0,
                muted: false,
                description: String::new(),
            },
            cpu: 0,
            memory: 0,
            network: system::NetworkInfo::default(),
            mpris: None,
            tray: Vec::new(),
            events: Arc::new(Mutex::new(Some(rx))),
            sender,
            main_window: None,
            main_width: 0.0,
            cursor: None,
            hovered_tooltip: None,
            hover_generation: 0,
            tooltip: None,
            mpris_popup: None,
            tray_menu: None,
            pending_tray_menu: None,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Workspaces(workspaces) => {
                self.workspaces = workspaces;
                self.render_toggle = !self.render_toggle;
            }
            Message::WindowTitle(title) => {
                self.window_title = title;
                self.render_toggle = !self.render_toggle;
            }
            Message::Mode(mode) => {
                self.mode = mode;
                self.render_toggle = !self.render_toggle;
            }
            Message::Language(language) => {
                self.language = language;
                self.render_toggle = !self.render_toggle;
            }
            Message::Clock { main, alt } => {
                self.clock_main = main;
                self.clock_alt = alt;
                self.render_toggle = !self.render_toggle;
            }
            Message::Cpu(cpu) => {
                self.cpu = cpu;
                self.render_toggle = !self.render_toggle;
            }
            Message::Memory(memory) => {
                self.memory = memory;
                self.render_toggle = !self.render_toggle;
            }
            Message::Network(network) => {
                self.network = network;
                self.render_toggle = !self.render_toggle;
            }
            Message::Audio(audio) => {
                self.audio = audio;
                self.render_toggle = !self.render_toggle;
            }
            Message::Mpris(mpris) => {
                self.mpris = mpris;
                self.render_toggle = !self.render_toggle;
            }
            Message::Tray(tray) => {
                self.tray = tray;
                self.render_toggle = !self.render_toggle;
            }
            Message::WorkspaceClicked(name) => {
                std::thread::spawn(move || {
                    compositor_integration::run_command(&format!("workspace {name}"));
                });
            }
            Message::ClockToggle => {
                self.clock_alt_mode = !self.clock_alt_mode;
                self.render_toggle = !self.render_toggle;
            }
            Message::PulseClick => {
                let command = self.config.audio.mixer_command.clone();
                std::thread::spawn(move || audio::open_mixer(&command));
            }
            Message::PulseScroll(up) => {
                let step = self.config.audio.volume_step;
                std::thread::spawn(move || audio::step_volume(up, step));
            }
            Message::NetworkClick => {
                let command = self.config.network.click_command.clone();
                std::thread::spawn(move || {
                    if let Err(error) =
                        util::command("sh").args(["-c", command.as_str()]).spawn()
                    {
                        eprintln!("retushell: failed to launch `{command}`: {error}");
                    }
                });
            }
            Message::TrayPrimary(service, path) => {
                tray::activate(service, path, tray::TrayClick::Primary);
                if let Some(task) = self.close_tray_menu() {
                    return task;
                }
            }
            Message::TraySecondary(service, path) => {
                tray::activate(service, path, tray::TrayClick::Secondary);
                if let Some(task) = self.close_tray_menu() {
                    return task;
                }
            }
            Message::TrayContext(service, path) => {
                let close = self.close_tray_menu();
                let menu_path = self
                    .tray
                    .iter()
                    .find(|item| item.service == service && item.path == path)
                    .and_then(|item| item.menu.clone());
                if let Some(menu_path) = menu_path {
                    let anchor_x = self
                        .tray_anchor_x(&service, &path)
                        .or_else(|| self.cursor.map(|(x, _)| x))
                        .unwrap_or(self.main_width / 2.0);
                    self.pending_tray_menu = Some(PendingTrayMenu {
                        service: service.clone(),
                        menu_path: menu_path.clone(),
                    });
                    let sender = self.sender.clone();
                    let thread_service = service.clone();
                    let thread_menu = menu_path.clone();
                    std::thread::spawn(move || {
                        let items = tray::fetch_menu(&thread_service, &thread_menu);
                        let _ = sender.unbounded_send(Message::TrayMenuLoaded(
                            thread_service,
                            thread_menu,
                            anchor_x,
                            items,
                        ));
                    });
                    if let Some(close) = close {
                        return close;
                    }
                } else {
                    tray::activate(service, path, tray::TrayClick::ContextMenu);
                    if let Some(close) = close {
                        return close;
                    }
                }
            }
            Message::CursorMoved(window, x, y) => {
                if self.main_window.is_none_or(|main| main == window) {
                    self.cursor = Some((x, y));
                }
            }
            Message::WindowOpened(id, width) => {
                if !self.is_auxiliary_window(id) {
                    if self.main_window.is_none() {
                        self.main_window = Some(id);
                        if width > 0.0 {
                            self.main_width = width;
                        }
                    } else if self.main_window == Some(id) && width > 0.0 {
                        self.main_width = width;
                    }
                }
            }
            Message::WindowResized(id, width) => {
                if self.main_window == Some(id) && width > 0.0 {
                    self.main_width = width;
                } else if self.main_window.is_none()
                    && !self.is_auxiliary_window(id)
                    && width > 0.0
                {
                    self.main_window = Some(id);
                    self.main_width = width;
                }
            }
            Message::WindowClosed(id) => {
                if self.tooltip.map(|tooltip| tooltip.id) == Some(id) {
                    self.tooltip = None;
                }
                if self.mpris_popup == Some(id) {
                    self.mpris_popup = None;
                }
                if self.tray_menu.as_ref().map(|menu| menu.id) == Some(id) {
                    self.tray_menu = None;
                }
                if self.main_window == Some(id) {
                    self.main_window = None;
                }
            }
            Message::WindowUnfocused(id) => {
                if self.tray_menu.as_ref().map(|menu| menu.id) == Some(id) {
                    if let Some(task) = self.close_tray_menu() {
                        return task;
                    }
                }
                if self.config.mpris.close_on_unfocused && self.mpris_popup == Some(id) {
                    if let Some(task) = self.close_mpris_popup() {
                        return task;
                    }
                }
            }
            Message::TooltipEnter(kind) => {
                if self.mpris_popup.is_some()
                    || self.tray_menu.is_some()
                    || self.pending_tray_menu.is_some()
                {
                    return Task::none();
                }
                self.hovered_tooltip = Some(kind);
                self.hover_generation = self.hover_generation.wrapping_add(1);
                let generation = self.hover_generation;

                if let Some(tooltip) = self.tooltip {
                    if tooltip.kind != kind {
                        self.tooltip = None;
                        let close = Task::done(Message::RemoveWindow(tooltip.id));
                        let show = self.schedule_tooltip(kind, generation);
                        return Task::batch([close, show]);
                    }
                    return Task::none();
                }
                return self.schedule_tooltip(kind, generation);
            }
            Message::TooltipExit(kind) => {
                if self.hovered_tooltip == Some(kind) {
                    self.hovered_tooltip = None;
                    self.hover_generation = self.hover_generation.wrapping_add(1);
                    if let Some(tooltip) = self.tooltip.take() {
                        return Task::done(Message::RemoveWindow(tooltip.id));
                    }
                }
            }
            Message::TooltipReady(kind, generation) => {
                if self.hovered_tooltip == Some(kind)
                    && self.hover_generation == generation
                    && self.mpris_popup.is_none()
                    && self.tray_menu.is_none()
                {
                    return self.show_tooltip(kind);
                }
            }
            Message::MprisToggle => {
                if self.mpris_popup.is_some() {
                    if let Some(task) = self.close_mpris_popup() {
                        return task;
                    }
                }
                return self.show_mpris_popup();
            }
            Message::MprisClose => {
                if let Some(task) = self.close_mpris_popup() {
                    return task;
                }
            }
            Message::MprisControl(bus_name, action) => {
                self.render_toggle = !self.render_toggle;
                if let Some(info) = self.mpris.as_mut() {
                    if info.bus_name == bus_name && action == mpris::MprisAction::PlayPause {
                        info.status = if info.status == "Playing" {
                            "Paused".to_string()
                        } else {
                            "Playing".to_string()
                        };
                    }
                }
                std::thread::spawn(move || mpris::control(bus_name, action));
            }
            Message::EscapePressed(window) => {
                if self.mpris_popup == Some(window) {
                    if let Some(task) = self.close_mpris_popup() {
                        return task;
                    }
                }
                if self.tray_menu.as_ref().map(|menu| menu.id) == Some(window) {
                    if let Some(task) = self.close_tray_menu() {
                        return task;
                    }
                }
            }
            Message::TrayMenuLoaded(service, menu_path, anchor_x, result) => {
                let matches = self.pending_tray_menu.as_ref().is_some_and(|pending| {
                    pending.service == service && pending.menu_path == menu_path
                });
                if !matches {
                    return Task::none();
                }
                self.pending_tray_menu = None;
                match result {
                    Ok(items) if !items.is_empty() => {
                        return self.show_tray_menu(service, menu_path, anchor_x, items);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("retushell: tray menu failed: {error}");
                    }
                }
            }
            Message::TrayMenuActivate(item_id) => {
                let Some(menu) = self.tray_menu.as_ref() else {
                    return Task::none();
                };
                let Some(item) = menu
                    .levels
                    .last()
                    .and_then(|items| items.iter().find(|item| item.id == item_id))
                    .cloned()
                else {
                    return Task::none();
                };
                if !item.enabled {
                    return Task::none();
                }
                if item.has_submenu && !item.children.is_empty() {
                    self.render_toggle = !self.render_toggle;
                    if let Some(menu) = self.tray_menu.as_mut() {
                        menu.levels.push(item.children);
                    }
                    if let Some(menu_id) = self.tray_menu.as_ref().map(|menu| menu.id) {
                        return self.update_tray_menu_geometry(menu_id);
                    }
                } else if let Some(menu) = self.tray_menu.take() {
                    tray::menu_event(menu.service, menu.menu_path, item.id);
                    return Task::done(Message::RemoveWindow(menu.id));
                }
            }
            Message::TrayMenuBack => {
                if let Some(menu) = self.tray_menu.as_mut() {
                    if menu.levels.len() > 1 {
                        self.render_toggle = !self.render_toggle;
                        menu.levels.pop();
                        let menu_id = menu.id;
                        return self.update_tray_menu_geometry(menu_id);
                    }
                }
            }
            Message::TrayMenuClose => {
                if let Some(task) = self.close_tray_menu() {
                    return task;
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn schedule_tooltip(&self, kind: TooltipKind, generation: u64) -> Task<Message> {
        let sender = self.sender.clone();
        let delay = Duration::from_millis(self.config.tooltip_delay_ms);
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = sender.unbounded_send(Message::TooltipReady(kind, generation));
        });
        Task::none()
    }

    fn module<'a>(&self, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let style = self.config.style;
        container_widget(content)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .padding(Padding {
                top: style.module_padding_y as f32,
                right: style.module_padding_x as f32,
                bottom: style.module_padding_y as f32,
                left: style.module_padding_x as f32,
            })
            .into()
    }

    fn label(&self, value: impl Into<String>) -> Text<'static> {
        text_widget(value.into())
            .size(self.config.font.size)
            .color(self.config.colors.foreground)
    }

    fn label_color(&self, value: impl Into<String>, color: Color) -> Text<'static> {
        text_widget(value.into())
            .size(self.config.font.size)
            .color(color)
    }

    fn is_auxiliary_window(&self, id: iced::window::Id) -> bool {
        self.tooltip.map(|tooltip| tooltip.id) == Some(id)
            || self.mpris_popup == Some(id)
            || self.tray_menu.as_ref().map(|menu| menu.id) == Some(id)
    }

    fn cancel_tooltip(&mut self) -> Option<Task<Message>> {
        self.hovered_tooltip = None;
        self.hover_generation = self.hover_generation.wrapping_add(1);
        self.tooltip
            .take()
            .map(|tooltip| Task::done(Message::RemoveWindow(tooltip.id)))
    }

    fn close_mpris_popup(&mut self) -> Option<Task<Message>> {
        let mut tasks = Vec::new();
        if let Some(task) = self.cancel_tooltip() {
            tasks.push(task);
        }
        if let Some(id) = self.mpris_popup.take() {
            tasks.push(Task::done(Message::RemoveWindow(id)));
        }
        if tasks.is_empty() {
            None
        } else {
            Some(Task::batch(tasks))
        }
    }

    fn close_tray_menu(&mut self) -> Option<Task<Message>> {
        self.pending_tray_menu = None;
        self.tray_menu
            .take()
            .map(|menu| Task::done(Message::RemoveWindow(menu.id)))
    }

    fn text_width(&self, value: &str) -> f32 {
        let char_width = (self.config.font.size * 0.615).max(6.0);
        value.chars().count() as f32 * char_width
    }

    fn module_width(&self, module: ModuleId) -> f32 {
        let char_width = (self.config.font.size * 0.615).max(6.0);
        match module {
            ModuleId::Workspaces => {
                let active_output = self.bar_output.clone().or_else(|| {
                    self.workspaces
                        .iter()
                        .find(|workspace| workspace.focused)
                        .map(|workspace| workspace.output.clone())
                });
                self.workspaces
                    .iter()
                    .filter(|workspace| {
                        active_output.as_ref().is_none_or(|output| {
                            workspace.output.is_empty() || &workspace.output == output
                        })
                    })
                    .map(|workspace| {
                        let chars = workspace.name.chars().count().max(1) as f32;
                        let style = self.config.style;
                        (chars * char_width + 2.0 * style.workspace_padding_x as f32)
                            .max(style.workspace_min_width as f32)
                    })
                    .sum()
            }
            ModuleId::Mpris => self
                .mpris
                .as_ref()
                .and_then(|mpris| mpris.label())
                .map(|label| self.text_width(&label) + 20.0)
                .unwrap_or(0.0),
            ModuleId::Window => self
                .window_title
                .as_ref()
                .filter(|title| !title.is_empty())
                .map(|title| self.text_width(title).min(1200.0))
                .unwrap_or(0.0),
            ModuleId::Mode => {
                if self.mode.is_empty() {
                    0.0
                } else {
                    self.text_width(&self.mode)
                }
            }
            ModuleId::Clock => {
                let text = if self.clock_alt_mode {
                    &self.clock_alt
                } else {
                    &self.clock_main
                };
                self.text_width(text) + 20.0
            }
            ModuleId::Pulseaudio => self.text_width(&self.audio.label()) + 20.0,
            ModuleId::Cpu => self.text_width(&format!("{}% ", self.cpu)) + 20.0,
            ModuleId::Memory => self.text_width(&format!("{}% ", self.memory)) + 20.0,
            ModuleId::Tray => {
                let count = self.tray.iter().filter(|item| item.icon.is_some()).count();
                if count == 0 {
                    0.0
                } else {
                    let icon_size = self.config.tray.icon_size as f32;
                    let spacing = self.config.tray.spacing as f32;
                    count as f32 * icon_size
                        + (count.saturating_sub(1)) as f32 * spacing
                        + 20.0
                }
            }
            ModuleId::Network => self.text_width(self.network.kind.icon()) + 20.0,
            ModuleId::Language => self.text_width(&self.language) + 20.0,
        }
    }

    fn module_rect(&self, target: ModuleId) -> Option<(f32, f32)> {
        if self.main_width <= 0.0 {
            return None;
        }
        let regions = [
            (&self.config.modules.left[..], 0u8),
            (&self.config.modules.center[..], 1u8),
            (&self.config.modules.right[..], 2u8),
        ];
        for (region, kind) in regions {
            let Some(index) = region.iter().position(|module| *module == target) else {
                continue;
            };
            let widths: Vec<f32> = region.iter().map(|module| self.module_width(*module)).collect();
            let total: f32 = widths.iter().sum();
            let start = match kind {
                0 => 0.0,
                1 => (self.main_width - total) / 2.0,
                _ => self.main_width - total,
            };
            let x = start + widths.iter().take(index).sum::<f32>();
            return Some((x, widths[index]));
        }
        None
    }

    fn tray_anchor_x(&self, service: &str, path: &str) -> Option<f32> {
        let (module_x, _) = self.module_rect(ModuleId::Tray)?;
        let index = self
            .tray
            .iter()
            .filter(|item| item.icon.is_some())
            .position(|item| item.service == service && item.path == path)?;
        let icon_size = self.config.tray.icon_size as f32;
        let spacing = self.config.tray.spacing as f32;
        Some(
            module_x
                + self.config.style.module_padding_x as f32
                + index as f32 * (icon_size + spacing)
                + icon_size / 2.0,
        )
    }

    fn tray_item_height(&self) -> f32 {
        (self.config.font.size * 1.46).ceil() + 10.0
    }

    fn tray_menu_size(&self, menu: &TrayMenuPopup) -> (u32, u32) {
        let items: Vec<&tray::MenuItem> = menu
            .levels
            .last()
            .map(|items| items.iter().filter(|item| item.visible).collect())
            .unwrap_or_default();
        let has_back = menu.levels.len() > 1;
        let char_width = (self.config.font.size * 0.615).max(6.0);
        let style = self.config.style;
        let item_height = self.tray_item_height();
        let separator_height = style.tray_menu_padding as f32 * 1.5;
        let mut max_chars = if has_back { 4usize } else { 1usize };
        let mut height = 2.0 * style.tray_menu_padding as f32;
        if has_back {
            height += item_height;
        }
        for item in items {
            if item.separator {
                height += separator_height;
            } else {
                height += item_height;
            }
            let mut chars = item.label.chars().count();
            if item.toggle_state.is_some() {
                chars += 2;
            }
            if item.has_submenu {
                chars += 2;
            }
            max_chars = max_chars.max(chars);
        }
        let extra = 2.0 * (style.tray_menu_padding + style.tray_menu_item_padding) as f32
            + 2.0 * style.border_width as f32
            + 14.0;
        let width = ((max_chars as f32 * char_width + extra) as u32).clamp(160, 420);
        (width, height.ceil() as u32)
    }

    fn tray_menu_left(&self, anchor_x: f32, width: u32) -> i32 {
        let screen_width = self.main_width.max(width as f32 + 8.0);
        (anchor_x - 10.0)
            .round()
            .clamp(4.0, (screen_width - width as f32 - 4.0).max(4.0)) as i32
    }

    fn update_tray_menu_geometry(&mut self, menu_id: iced::window::Id) -> Task<Message> {
        let Some(menu) = self.tray_menu.as_ref() else {
            return Task::none();
        };
        let (width, height) = self.tray_menu_size(menu);
        let left = self.tray_menu_left(menu.anchor_x, width);
        Task::batch([
            Task::done(Message::SizeChange {
                id: menu_id,
                size: (width, height),
            }),
            Task::done(Message::MarginChange {
                id: menu_id,
                margin: (4, 0, 0, left),
            }),
        ])
    }

    fn mpris_popup_size(&self) -> (u32, u32) {
        let font_size = self.config.font.size;
        let mpris = self.config.mpris;
        let width = mpris
            .width
            .unwrap_or_else(|| ((font_size * 29.0).round() as u32).max(340));
        let height = mpris.height.unwrap_or_else(|| {
            let line_height = (font_size * 1.46).ceil() as u32;
            let icon_size = (font_size + 2.0).max(14.0).ceil() as u32;
            let control_height = icon_size + 10;
            // Original layout height without padding (padding was 12px * 2).
            let mut height = ((font_size * 12.5).round() as u32) + 4;
            if !mpris.show_album {
                height = height.saturating_sub(line_height);
            }
            if !mpris.show_progress {
                height = height.saturating_sub(line_height + 10);
            }
            if !mpris.show_controls {
                height = height.saturating_sub(control_height + 10);
            }
            height + mpris.padding * 2
        });
        (width, height)
    }

    fn tooltip_lines(&self, kind: TooltipKind) -> Vec<String> {
        match kind {
            TooltipKind::Clock => Vec::new(),
            TooltipKind::Network => self.network.tooltip_lines(),
            TooltipKind::Language => {
                if self.language.is_empty() {
                    vec!["default".to_string()]
                } else {
                    vec![self.language.clone()]
                }
            }
            TooltipKind::Pulse => vec![self.audio.tooltip()],
            TooltipKind::Cpu => vec![format!("CPU usage: {}%", self.cpu)],
            TooltipKind::Memory => vec![format!("Memory usage: {}%", self.memory)],
        }
    }

    fn tooltip_size(&self, kind: TooltipKind) -> (u32, u32) {
        let style = self.config.style;
        match kind {
            TooltipKind::Clock => {
                let cell_width = (self.config.font.size * 2.0).max(26.0);
                let width = (cell_width * 7.0).ceil() as u32
                    + 2 * style.tooltip_padding_x
                    + 2 * style.border_width;
                let height = (self.config.font.size * 12.0).ceil() as u32
                    + 2 * style.tooltip_padding_y
                    + 2 * style.border_width
                    + 16;
                (width, height)
            }
            _ => {
                let lines = self.tooltip_lines(kind);
                let max_chars = lines
                    .iter()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or(1);
                let char_width = (self.config.font.size * 0.6).max(6.0);
                // inner padding + border + a small 4px safety margin; keeping
                // this tight avoids trailing empty space after short tooltip
                // lines (cpu/memory/volume).
                let width = ((max_chars as f32 * char_width).ceil() as u32
                    + 2 * style.tooltip_padding_x
                    + 2 * style.border_width
                    + 4)
                    .max(44);
                let line_height = (self.config.font.size * 1.46).ceil() as u32;
                let height =
                    lines.len() as u32 * line_height + 2 * style.tooltip_padding_y + 2 * style.border_width;
                (width, height)
            }
        }
    }

    fn show_tooltip(&mut self, kind: TooltipKind) -> Task<Message> {
        if let Some(tooltip) = self.tooltip {
            if tooltip.kind == kind {
                return Task::none();
            }
        }

        let mut tasks = Vec::new();
        if let Some(tooltip) = self.tooltip.take() {
            tasks.push(Task::done(Message::RemoveWindow(tooltip.id)));
        }

        let (width, height) = self.tooltip_size(kind);
        let screen_width = self.main_width.max(width as f32 + 8.0);
        let cursor_x = self
            .cursor
            .map(|(x, _)| x)
            .unwrap_or(screen_width / 2.0);
        let max_left = (screen_width - width as f32 - 4.0).max(4.0);
        let left = (cursor_x - width as f32 / 2.0)
            .round()
            .clamp(4.0, max_left) as i32;
        // Sway places overlay layer surfaces below the top layer's exclusive
        // zone (the configured bar height), so a 4px margin lands 4px below it.
        let top = 4i32;

        let settings = NewLayerShellSettings {
            size: Some((width, height)),
            layer: Layer::Overlay,
            anchor: Anchor::Top | Anchor::Left,
            exclusive_zone: Some(0),
            margin: Some((top, 0, 0, left)),
            keyboard_interactivity: KeyboardInteractivity::None,
            output_option: match &self.bar_output {
                Some(name) => OutputOption::OutputName(name.clone()),
                None => OutputOption::Active,
            },
            events_transparent: true,
            namespace: Some("retushell-tooltip".to_string()),
        };

        let id = iced::window::Id::unique();
        self.tooltip = Some(TooltipWindow { id, kind });
        tasks.push(Task::done(Message::NewLayerShell { settings, id }));
        Task::batch(tasks)
    }

    fn show_mpris_popup(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        if let Some(task) = self.cancel_tooltip() {
            tasks.push(task);
        }
        self.pending_tray_menu = None;
        if let Some(menu) = self.tray_menu.take() {
            tasks.push(Task::done(Message::RemoveWindow(menu.id)));
        }

        let (width, height) = self.mpris_popup_size();
        let screen_width = self.main_width.max(width as f32 + 8.0);
        let anchor_x = self
            .module_rect(ModuleId::Mpris)
            .map(|(module_x, module_width)| module_x + module_width / 2.0)
            .or_else(|| self.cursor.map(|(x, _)| x))
            .unwrap_or(screen_width / 2.0);
        let max_left = (screen_width - width as f32 - 4.0).max(4.0);
        let left = (anchor_x - width as f32 / 2.0)
            .round()
            .clamp(4.0, max_left) as i32;
        // Sway places overlay layer surfaces below the top layer's exclusive
        // zone (the configured bar height), so a 4px margin lands 4px below it.
        let top = 4i32;

        let settings = NewLayerShellSettings {
            size: Some((width, height)),
            layer: Layer::Overlay,
            anchor: Anchor::Top | Anchor::Left,
            exclusive_zone: Some(0),
            margin: Some((top, 0, 0, left)),
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            output_option: match &self.bar_output {
                Some(name) => OutputOption::OutputName(name.clone()),
                None => OutputOption::Active,
            },
            events_transparent: false,
            namespace: Some("retushell-mpris".to_string()),
        };

        let id = iced::window::Id::unique();
        self.mpris_popup = Some(id);
        tasks.push(Task::done(Message::NewLayerShell { settings, id }));
        Task::batch(tasks)
    }

    fn show_tray_menu(
        &mut self,
        service: String,
        menu_path: String,
        anchor_x: f32,
        items: Vec<tray::MenuItem>,
    ) -> Task<Message> {
        let mut tasks = Vec::new();
        if let Some(task) = self.cancel_tooltip() {
            tasks.push(task);
        }
        self.pending_tray_menu = None;
        if let Some(id) = self.mpris_popup.take() {
            tasks.push(Task::done(Message::RemoveWindow(id)));
        }
        if let Some(menu) = self.tray_menu.take() {
            tasks.push(Task::done(Message::RemoveWindow(menu.id)));
        }

        let menu = TrayMenuPopup {
            id: iced::window::Id::unique(),
            service,
            menu_path,
            levels: vec![items],
            anchor_x,
        };
        let (width, height) = self.tray_menu_size(&menu);
        let left = self.tray_menu_left(anchor_x, width);
        let settings = NewLayerShellSettings {
            size: Some((width, height)),
            layer: Layer::Overlay,
            anchor: Anchor::Top | Anchor::Left,
            exclusive_zone: Some(0),
            margin: Some((4, 0, 0, left)),
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            output_option: match &self.bar_output {
                Some(name) => OutputOption::OutputName(name.clone()),
                None => OutputOption::Active,
            },
            events_transparent: false,
            namespace: Some("retushell-tray-menu".to_string()),
        };
        let id = menu.id;
        self.tray_menu = Some(menu);
        tasks.push(Task::done(Message::NewLayerShell { settings, id }));
        Task::batch(tasks)
    }

    fn subscription(&self) -> Subscription<Message> {
        let input = SubInput {
            id: "retushell-events",
            receiver: self.events.clone(),
        };
        Subscription::batch([
            Subscription::run_with(input, subscription_stream),
            iced::event::listen_with(app_event),
            iced::window::close_events().map(Message::WindowClosed),
        ])
    }

    fn view(&self, id: iced::window::Id) -> Element<'_, Message> {
        if let Some(menu) = &self.tray_menu {
            if menu.id == id {
                return self.view_tray_menu();
            }
        }
        if self.mpris_popup == Some(id) {
            return self.view_mpris_popup();
        }
        if let Some(tooltip) = self.tooltip {
            if tooltip.id == id {
                return self.view_tooltip(tooltip.kind);
            }
        }
        // Never render the bar UI inside an auxiliary window that is closing;
        // its leftover layout could otherwise expose bar MouseAreas/tooltips.
        if self.main_window.is_none() || self.main_window == Some(id) {
            self.view_bar()
        } else {
            Space::new().into()
        }
    }

    fn view_bar(&self) -> Element<'_, Message> {
        let left = self.view_region(&self.config.modules.left);
        let center = self.view_region(&self.config.modules.center);
        let right = self.view_region(&self.config.modules.right);

        let content = stack![
            container_widget(
                row![left, Space::new().width(Length::Fill), right]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Alignment::Center)
            )
            .width(Length::Fill)
            .height(Length::Fill),
            container_widget(center)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let border_color = self.config.colors.border;
        let border_width = self.config.style.border_width;
        // The actual `border-bottom: 1px solid @overlay` line.
        let overlay_line = container_widget(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(border_width as f32))
            .style(move |_theme| container::Style {
                background: Some(border_color.into()),
                ..container::Style::default()
            });

        let layout = column![
            container_widget(content)
                .width(Length::Fill)
                .height(Length::Fill),
            overlay_line,
        ];

        let background = self.config.colors.background;
        let foreground = self.config.colors.foreground;
        container_widget(layout)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_theme| container::Style {
                background: Some(background.into()),
                text_color: Some(foreground),
                ..container::Style::default()
            })
            .into()
    }

    fn view_region(&self, modules: &[ModuleId]) -> Element<'_, Message> {
        let items: Vec<Element<'_, Message>> =
            modules.iter().filter_map(|module| self.view_module(*module)).collect();
        row(items)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    }

    fn view_module(&self, module_id: ModuleId) -> Option<Element<'_, Message>> {
        match module_id {
            ModuleId::Workspaces => self.view_workspaces(),
            ModuleId::Mpris => self
                .mpris
                .as_ref()
                .and_then(|mpris| mpris.label())
                .map(|text| {
                    mouse_area(self.module(self.label(text)))
                        .on_press(Message::MprisToggle)
                        .into()
                }),
            ModuleId::Window => self
                .window_title
                .as_ref()
                .filter(|title| !title.is_empty())
                .map(|title| {
                    container_widget(self.label(title.clone()))
                        .max_width(1200)
                        .into()
                }),
            ModuleId::Mode => (!self.mode.is_empty()).then(|| {
                container_widget(self.label(self.mode.clone()))
                    .height(Length::Fill)
                    .align_y(Alignment::Center)
                    .into()
            }),
            ModuleId::Clock => {
                let clock_text = if self.clock_alt_mode {
                    self.clock_alt.clone()
                } else {
                    self.clock_main.clone()
                };
                Some(
                    mouse_area(self.module(self.label(clock_text)))
                        .on_press(Message::ClockToggle)
                        .on_enter(Message::TooltipEnter(TooltipKind::Clock))
                        .on_exit(Message::TooltipExit(TooltipKind::Clock))
                        .into(),
                )
            }
            ModuleId::Pulseaudio => Some(
                mouse_area(self.module(self.label(self.audio.label())))
                    .on_press(Message::PulseClick)
                    .on_scroll(|delta| {
                        let up = match delta {
                            ScrollDelta::Lines { y, .. } => y > 0.0,
                            ScrollDelta::Pixels { y, .. } => y > 0.0,
                        };
                        Message::PulseScroll(up)
                    })
                    .on_enter(Message::TooltipEnter(TooltipKind::Pulse))
                    .on_exit(Message::TooltipExit(TooltipKind::Pulse))
                    .into(),
            ),
            ModuleId::Cpu => Some(
                mouse_area(self.module(self.label(format!("{}% ", self.cpu))))
                    .on_enter(Message::TooltipEnter(TooltipKind::Cpu))
                    .on_exit(Message::TooltipExit(TooltipKind::Cpu))
                    .into(),
            ),
            ModuleId::Memory => Some(
                mouse_area(self.module(self.label(format!("{}% ", self.memory))))
                    .on_enter(Message::TooltipEnter(TooltipKind::Memory))
                    .on_exit(Message::TooltipExit(TooltipKind::Memory))
                    .into(),
            ),
            ModuleId::Tray => self.view_tray(),
            ModuleId::Network => Some(
                mouse_area(self.module(self.label(self.network.kind.icon().to_string())))
                    .on_press(Message::NetworkClick)
                    .on_enter(Message::TooltipEnter(TooltipKind::Network))
                    .on_exit(Message::TooltipExit(TooltipKind::Network))
                    .into(),
            ),
            ModuleId::Language => Some(
                mouse_area(self.module(self.label(self.language.clone())))
                    .on_enter(Message::TooltipEnter(TooltipKind::Language))
                    .on_exit(Message::TooltipExit(TooltipKind::Language))
                    .into(),
            ),
        }
    }

    fn view_workspaces(&self) -> Option<Element<'_, Message>> {
        let active_output = self.bar_output.clone().or_else(|| {
            self.workspaces
                .iter()
                .find(|workspace| workspace.focused)
                .map(|workspace| workspace.output.clone())
        });

        let foreground = self.config.colors.foreground;
        let background = self.config.colors.background;
        let style = self.config.style;
        let hover_background = style.hover_background;
        let pressed_background = style.pressed_background;
        let char_width = (self.config.font.size * 0.615).max(6.0);

        let workspace_buttons: Vec<Element<'_, Message>> = self
            .workspaces
            .iter()
            .filter(|workspace| {
                active_output
                    .as_ref()
                    .is_none_or(|output| workspace.output.is_empty() || &workspace.output == output)
            })
            .map(|workspace| {
                let focused = workspace.focused;
                // Iced has no intrinsic shrink-wrap for a fill-width underline;
                // size workspace buttons explicitly like waybar's padded labels.
                let chars = workspace.name.chars().count().max(1) as f32;
                let width = (chars * char_width + 2.0 * style.workspace_padding_x as f32)
                    .max(style.workspace_min_width as f32);
                let underline = container_widget(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fixed(style.underline_height as f32))
                    .style(move |_theme| container::Style {
                        background: Some(if focused {
                            foreground.into()
                        } else {
                            Color::TRANSPARENT.into()
                        }),
                        ..container::Style::default()
                    });
                let label = container_widget(self.label(workspace.name.clone()))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill);
                let button = button_widget(
                    container_widget(column![label, underline])
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .width(Length::Fixed(width))
                .padding(0)
                .height(Length::Fill)
                .on_press(Message::WorkspaceClicked(workspace.name.clone()))
                .style(move |_theme, status| button::Style {
                    background: Some(
                        match status {
                            button::Status::Hovered => hover_background,
                            button::Status::Pressed => pressed_background,
                            _ => background,
                        }
                        .into(),
                    ),
                    text_color: foreground,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                });
                button.into()
            })
            .collect();

        if workspace_buttons.is_empty() {
            return None;
        }

        Some(
            row(workspace_buttons)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .into(),
        )
    }

    fn view_tray(&self) -> Option<Element<'_, Message>> {
        if self.tray.is_empty() {
            return None;
        }
        let icon_size = Length::Fixed(self.config.tray.icon_size as f32);
        let tray_items: Vec<Element<'_, Message>> = self
            .tray
            .iter()
            .filter_map(|item| {
                let icon = item.icon.as_ref()?;
                let widget: Element<'_, Message> = match icon {
                    tray::TrayIcon::Image(handle) => image(handle.clone())
                        .width(icon_size)
                        .height(icon_size)
                        .content_fit(ContentFit::Contain)
                        .into(),
                    tray::TrayIcon::Svg(handle) => svg(handle.clone())
                        .width(icon_size)
                        .height(icon_size)
                        .content_fit(ContentFit::Contain)
                        .into(),
                };
                Some(
                    mouse_area(widget)
                        .on_press(Message::TrayPrimary(
                            item.service.clone(),
                            item.path.clone(),
                        ))
                        .on_middle_press(Message::TraySecondary(
                            item.service.clone(),
                            item.path.clone(),
                        ))
                        .on_right_press(Message::TrayContext(
                            item.service.clone(),
                            item.path.clone(),
                        ))
                        .into(),
                )
            })
            .collect();
        if tray_items.is_empty() {
            return None;
        }
        Some(self.module(
            row(tray_items)
                .spacing(self.config.tray.spacing)
                .align_y(Alignment::Center),
        ))
    }

    fn control_button(
        &self,
        icon: &'static str,
        enabled: bool,
        message: Option<Message>,
    ) -> Element<'static, Message> {
        let foreground = self.config.colors.foreground;
        let border = self.config.colors.border;
        let style = self.config.style;
        let dim = style.disabled_foreground;
        let hover_background = style.hover_background;
        let pressed_background = style.pressed_background;
        let text_color = if enabled { foreground } else { dim };
        let icon_size = (self.config.font.size + 2.0).max(14.0);

        button_widget(text_widget(icon).size(icon_size).color(text_color))
            .padding(Padding {
                top: 5.0,
                right: 14.0,
                bottom: 5.0,
                left: 14.0,
            })
            .on_press_maybe(if enabled { message } else { None })
            .style(move |_theme, status| button::Style {
                background: Some(
                    match status {
                        button::Status::Hovered if enabled => hover_background,
                        button::Status::Pressed if enabled => pressed_background,
                        _ => Color::TRANSPARENT,
                    }
                    .into(),
                ),
                text_color,
                border: Border {
                    color: if enabled { border } else { dim },
                    width: style.border_width as f32,
                    radius: Radius::new(style.corner_radius as f32),
                    ..Border::default()
                },
                shadow: Shadow::default(),
                snap: true,
            })
            .into()
    }

    fn view_mpris_popup(&self) -> Element<'_, Message> {
        let background = self.config.colors.background;
        let foreground = self.config.colors.foreground;
        let light = self.config.colors.light;
        let border = self.config.colors.border;
        let font_size = self.config.font.size;
        let mpris_config = self.config.mpris;
        let style = self.config.style;
        let (popup_width, _) = self.mpris_popup_size();
        let inner_width = (popup_width as f32 - 2.0 * mpris_config.padding as f32).max(40.0);
        let max_chars = |size: f32| -> usize {
            ((inner_width / (size * 0.615).max(6.0)).floor() as usize).max(6)
        };

        let close = mouse_area(self.label_color("󰅖".to_string(), border))
            .on_press(Message::MprisClose);

        let content: Element<'_, Message> = match &self.mpris {
            None => column![
                row![
                    self.label_color("".to_string(), border),
                    Space::new().width(Length::Fixed(6.0)),
                    self.label_color("No media player".to_string(), foreground),
                    Space::new().width(Length::Fill),
                    close,
                ]
                .align_y(Alignment::Center),
                Space::new().height(Length::Fixed(10.0)),
                text_widget("Nothing playing")
                    .size(font_size + 2.0)
                    .color(light),
                self.label_color(
                    "Start a media player to track playback.".to_string(),
                    border
                ),
            ]
            .into(),
            Some(info) => {
                let status_color = match info.status.as_str() {
                    "Playing" => light,
                    "Paused" => foreground,
                    _ => border,
                };
                let title_text = if !info.title.is_empty() {
                    truncate_chars(&info.title, max_chars(font_size + 2.0))
                } else if info.status == "Stopped" {
                    "Playback stopped".to_string()
                } else {
                    "Unknown track".to_string()
                };
                let title_color = if info.title.is_empty() && info.status == "Stopped" {
                    border
                } else {
                    light
                };
                let artist_text = if info.artist.is_empty() {
                    "Unknown artist".to_string()
                } else {
                    truncate_chars(&info.artist, max_chars(font_size))
                };
                let album_text = truncate_chars(&info.album, max_chars(font_size));

                let length_us = info.length_us.filter(|length| *length > 0);
                let raw_position = if info.status == "Stopped" {
                    0
                } else {
                    info.position_us.max(0)
                };
                let position_us = match length_us {
                    Some(length) => raw_position.min(length),
                    None => raw_position,
                };
                let progress = match length_us {
                    Some(length) => (position_us as f32 / length as f32).clamp(0.0, 1.0),
                    None => 0.0,
                };
                let filled_width = inner_width * progress;
                let remaining_width = (inner_width - filled_width).max(0.0);
                let progress_color = if info.status == "Playing" {
                    light
                } else if info.status == "Paused" {
                    foreground
                } else {
                    border
                };
                let progress_bar = row![
                    container_widget(Space::new())
                        .width(Length::Fixed(filled_width))
                        .height(6)
                        .style(move |_theme| container::Style {
                            background: Some(progress_color.into()),
                            ..container::Style::default()
                        }),
                    container_widget(Space::new())
                        .width(Length::Fixed(remaining_width))
                        .height(6)
                        .style(move |_theme| container::Style {
                            background: Some(border.into()),
                            ..container::Style::default()
                        }),
                ]
                .height(6)
                .width(Length::Fill);

                let time_text = match length_us {
                    Some(length) => format!("{} / {}", format_time(position_us), format_time(length)),
                    None => format_time(position_us),
                };
                let state_text = if info.status == "Stopped" {
                    "Playback stopped"
                } else {
                    ""
                };
                let time_row = row![
                    self.label_color(time_text, border),
                    Space::new().width(Length::Fill),
                    self.label_color(state_text.to_string(), border),
                ];

                let can_play_pause = info.can_control;
                let can_next = info.can_control && info.can_go_next;
                let can_previous = info.can_control && info.can_go_previous;
                let play_icon = if info.status == "Playing" {
                    ""
                } else {
                    "󰐊"
                };
                let controls = row![
                    self.control_button(
                        "󰒮",
                        can_previous,
                        Some(Message::MprisControl(
                            info.bus_name.clone(),
                            mpris::MprisAction::Previous
                        ))
                    ),
                    self.control_button(
                        play_icon,
                        can_play_pause,
                        Some(Message::MprisControl(
                            info.bus_name.clone(),
                            mpris::MprisAction::PlayPause
                        ))
                    ),
                    self.control_button(
                        "󰒭",
                        can_next,
                        Some(Message::MprisControl(
                            info.bus_name.clone(),
                            mpris::MprisAction::Next
                        ))
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center);

                let status_text = if mpris_config.show_player && !info.player.is_empty() {
                    let player = truncate_chars(
                        &info.player,
                        max_chars(font_size).saturating_sub(12).max(6),
                    );
                    format!(
                        "{} {} · {player}",
                        info.status_icon(),
                        info.status_label()
                    )
                } else {
                    format!("{} {}", info.status_icon(), info.status_label())
                };
                let mut content = column![
                    row![
                        self.label_color(status_text, status_color),
                        Space::new().width(Length::Fill),
                        close,
                    ]
                    .align_y(Alignment::Center),
                    Space::new().height(Length::Fixed(8.0)),
                    text_widget(title_text).size(font_size + 2.0).color(title_color),
                    self.label_color(artist_text, foreground),
                ];
                if mpris_config.show_album {
                    content = content.push(self.label_color(album_text, border));
                }
                if mpris_config.show_progress {
                    content = content
                        .push(Space::new().height(Length::Fixed(8.0)))
                        .push(progress_bar)
                        .push(Space::new().height(Length::Fixed(4.0)))
                        .push(time_row);
                }
                if mpris_config.show_controls {
                    content = content
                        .push(Space::new().height(Length::Fixed(10.0)))
                        .push(
                            container_widget(controls)
                                .width(Length::Fill)
                                .center_x(Length::Fill),
                        );
                }
                content.into()
            }
        };

        container_widget(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: mpris_config.padding as f32,
                right: mpris_config.padding as f32,
                bottom: mpris_config.padding as f32,
                left: mpris_config.padding as f32,
            })
            .style(move |_theme| container::Style {
                background: Some(background.into()),
                text_color: Some(foreground),
                border: Border {
                    color: border,
                    width: style.border_width as f32,
                    radius: Radius::new(style.corner_radius as f32),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }

    fn view_tray_menu(&self) -> Element<'_, Message> {
        let Some(menu) = &self.tray_menu else {
            return Space::new().into();
        };
        let (popup_width, _) = self.tray_menu_size(menu);
        let items = menu.levels.last().cloned().unwrap_or_default();
        let has_back = menu.levels.len() > 1;

        let background = self.config.colors.background;
        let foreground = self.config.colors.foreground;
        let border = self.config.colors.border;
        let style = self.config.style;
        let hover_background = style.hover_background;
        let pressed_background = style.pressed_background;
        let disabled_foreground = style.disabled_foreground;
        let menu_padding = style.tray_menu_padding as f32;
        let item_padding = style.tray_menu_item_padding as f32;
        let separator_height = menu_padding * 1.5;
        let font_size = self.config.font.size;
        let char_width = (font_size * 0.615).max(6.0);
        let max_chars = (((popup_width as f32
            - 2.0 * menu_padding
            - 2.0 * item_padding
            - 2.0 * style.border_width as f32
            - 4.0)
            / char_width)
            .floor() as usize)
            .max(4);
        let item_height = self.tray_item_height();

        let mut content = column![];
        if has_back {
            let label = "Back".to_string();
            let button_content = container_widget(
                row![
                    text_widget(label).size(font_size).color(foreground),
                    Space::new().width(Length::Fill),
                ]
                .width(Length::Fill)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center);
            let button = button_widget(button_content)
                .width(Length::Fill)
                .height(Length::Fixed(item_height))
                .padding(Padding {
                    top: 0.0,
                    right: item_padding,
                    bottom: 0.0,
                    left: item_padding,
                })
                .on_press(Message::TrayMenuBack)
                .style(move |_theme, status| button::Style {
                    background: Some(
                        match status {
                            button::Status::Hovered => hover_background,
                            button::Status::Pressed => pressed_background,
                            _ => Color::TRANSPARENT,
                        }
                        .into(),
                    ),
                    text_color: foreground,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                });
            content = content.push(button);
        }

        for item in items.into_iter().filter(|item| item.visible) {
            if item.separator {
                let separator = container_widget(Space::new())
                    .height(Length::Fixed(style.border_width as f32))
                    .width(Length::Fill)
                    .style(move |_theme| container::Style {
                        background: Some(border.into()),
                        ..container::Style::default()
                    });
                content = content.push(
                    container_widget(separator)
                        .height(Length::Fixed(separator_height))
                        .width(Length::Fill)
                        .align_y(Alignment::Center),
                );
                continue;
            }

            let mut text = String::new();
            if let Some(state) = item.toggle_state {
                text.push_str(match state {
                    1 => "",
                    2 => "–",
                    _ => " ",
                });
                text.push(' ');
            }
            text.push_str(&truncate_chars(&item.label, max_chars));
            let color = if item.enabled {
                foreground
            } else {
                disabled_foreground
            };
            let enabled = item.enabled;
            let mut row_content = row![
                text_widget(text).size(font_size).color(color),
                Space::new().width(Length::Fill),
            ]
            .width(Length::Fill)
            .align_y(Alignment::Center);
            if item.has_submenu {
                row_content = row_content.push(text_widget("›").size(font_size).color(border));
            }
            let message = if enabled {
                Some(Message::TrayMenuActivate(item.id))
            } else {
                None
            };
            let button_content = container_widget(row_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center);
            let button = button_widget(button_content)
                .width(Length::Fill)
                .height(Length::Fixed(item_height))
                .padding(Padding {
                    top: 0.0,
                    right: item_padding,
                    bottom: 0.0,
                    left: item_padding,
                })
                .on_press_maybe(message)
                .style(move |_theme, status| button::Style {
                    background: Some(
                        match status {
                            button::Status::Hovered if enabled => hover_background,
                            button::Status::Pressed if enabled => pressed_background,
                            _ => Color::TRANSPARENT,
                        }
                        .into(),
                    ),
                    text_color: color,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                });
            content = content.push(button);
        }

        container_widget(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: menu_padding,
                right: menu_padding,
                bottom: menu_padding,
                left: menu_padding,
            })
            .style(move |_theme| container::Style {
                background: Some(background.into()),
                text_color: Some(foreground),
                border: Border {
                    color: border,
                    width: style.border_width as f32,
                    radius: Radius::new(style.corner_radius as f32),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }

    fn view_tooltip(&self, kind: TooltipKind) -> Element<'_, Message> {
        let content: Element<'_, Message> = match kind {
            TooltipKind::Clock => self.view_calendar_tooltip(),
            _ => {
                let mut lines = column![];
                for line in self.tooltip_lines(kind) {
                    lines = lines.push(self.label(line));
                }
                lines.spacing(2).align_x(Alignment::Center).into()
            }
        };

        let background = self.config.colors.background;
        let foreground = self.config.colors.foreground;
        let border = self.config.colors.border;
        let style = self.config.style;
        container_widget(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(Padding {
                top: style.tooltip_padding_y as f32,
                right: style.tooltip_padding_x as f32,
                bottom: style.tooltip_padding_y as f32,
                left: style.tooltip_padding_x as f32,
            })
            .style(move |_theme| container::Style {
                background: Some(background.into()),
                text_color: Some(foreground),
                border: Border {
                    color: border,
                    width: style.border_width as f32,
                    radius: Radius::new(style.corner_radius as f32),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }

    fn view_calendar_tooltip(&self) -> Element<'_, Message> {
        let today = Local::now().date_naive();
        let year = today.year();
        let month = today.month();
        let first = NaiveDate::from_ymd_opt(year, month, 1).expect("valid month start");
        let next_first = if month == 12 {
            NaiveDate::from_ymd_opt(year + 1, 1, 1)
        } else {
            NaiveDate::from_ymd_opt(year, month + 1, 1)
        }
        .expect("valid next month");
        let days_in_month = (next_first - first).num_days() as u32;
        let offset = first.weekday().num_days_from_monday() as usize;

        let font_size = self.config.font.size;
        let cell_width = (font_size * 2.0).max(26.0);
        let light = self.config.colors.light;
        let foreground = self.config.colors.foreground;
        let dim = self.config.colors.border;

        let header = text_widget(format!("{} {}", year, month_name(month)))
            .size((font_size + 3.0).max(14.0))
            .color(light);
        let header = container_widget(header).width(Length::Fill).center_x(Length::Fill);

        let weekday_names = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
        let mut weekdays = row![];
        for name in weekday_names {
            weekdays = weekdays.push(
                container_widget(text_widget(name).size(font_size).color(dim))
                    .width(Length::Fixed(cell_width))
                    .center_x(Length::Fixed(cell_width)),
            );
        }

        let mut cells: Vec<Option<u32>> = vec![None; offset];
        for day in 1..=days_in_month {
            cells.push(Some(day));
        }
        while cells.len() % 7 != 0 {
            cells.push(None);
        }

        let mut weeks = column![].spacing(2);
        for chunk in cells.chunks(7) {
            let mut week = row![];
            for cell in chunk {
                let element: Element<'_, Message> = match cell {
                    Some(day) => {
                        let color = if *day == today.day() { light } else { foreground };
                        container_widget(
                            text_widget(format!("{day:>2}")).size(font_size).color(color),
                        )
                        .width(Length::Fixed(cell_width))
                        .center_x(Length::Fixed(cell_width))
                        .into()
                    }
                    None => Space::new().width(Length::Fixed(cell_width)).into(),
                };
                week = week.push(element);
            }
            weeks = weeks.push(week);
        }

        column![
            header,
            Space::new().height(Length::Fixed(6.0)),
            weekdays,
            Space::new().height(Length::Fixed(4.0)),
            weeks,
        ]
        .into()
    }
}

fn app_event(
    event: iced::Event,
    _status: iced::event::Status,
    window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::CursorMoved(window, position.x, position.y))
        }
        iced::Event::Window(iced::window::Event::Opened { size, .. }) => {
            Some(Message::WindowOpened(window, size.width))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(window, size.width))
        }
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(Message::WindowUnfocused(window))
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            ..
        }) => Some(Message::EscapePressed(window)),
        _ => None,
    }
}

fn format_time(microseconds: i64) -> String {
    let total_seconds = (microseconds.max(0) / 1_000_000) as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = value.chars().count();
    if count <= max_chars {
        return value.to_string();
    }
    let mut result: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    result.push('…');
    result
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

struct SubInput {
    id: &'static str,
    receiver: Arc<Mutex<Option<UnboundedReceiver<Message>>>>,
}

impl Hash for SubInput {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

fn subscription_stream(input: &SubInput) -> futures::stream::BoxStream<'static, Message> {
    type State = (Option<UnboundedReceiver<Message>>, bool);
    let initial = input
        .receiver
        .lock()
        .ok()
        .and_then(|mut receiver| receiver.take());
    futures::stream::unfold(
        (initial, false) as State,
        |(mut maybe_receiver, waiting): State| async move {
            if waiting {
                return futures::future::pending::<Option<(Message, State)>>().await;
            }
            let Some(mut receiver) = maybe_receiver.take() else {
                return futures::future::pending::<Option<(Message, State)>>().await;
            };
            match receiver.next().await {
                Some(message) => Some((message, (Some(receiver), false))),
                None => futures::future::pending::<Option<(Message, State)>>().await,
            }
        },
    )
    .boxed()
}
