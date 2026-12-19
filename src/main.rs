mod audio;
mod compositor_integration;
mod config;
mod mpris;
mod system;
mod tray;

use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::Command;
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
    Subscription, Task, Theme,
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
    .style(move |_state: &App, _theme: &Theme| iced::theme::Style {
        background_color: colors.background,
        text_color: colors.foreground,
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

    let output = Command::new("fc-match")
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

struct App {
    config: Config,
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
    CursorMoved(f32, f32),
    WindowOpened(iced::window::Id, f32),
    WindowResized(iced::window::Id, f32),
    WindowClosed(iced::window::Id),
    TooltipEnter(TooltipKind),
    TooltipExit(TooltipKind),
    TooltipReady(TooltipKind, u64),
}

impl App {
    fn new(bar_output: Option<String>, config: Config) -> Self {
        let (tx, rx) = unbounded();
        compositor_integration::spawn_worker(tx.clone());
        system::spawn_workers(tx.clone());
        audio::spawn_worker(tx.clone());
        mpris::spawn_worker(tx.clone());
        tray::spawn_worker(tx.clone());
        let sender = tx.clone();
        drop(tx);

        Self {
            config,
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
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Workspaces(workspaces) => self.workspaces = workspaces,
            Message::WindowTitle(title) => self.window_title = title,
            Message::Mode(mode) => self.mode = mode,
            Message::Language(language) => self.language = language,
            Message::Clock { main, alt } => {
                self.clock_main = main;
                self.clock_alt = alt;
            }
            Message::Cpu(cpu) => self.cpu = cpu,
            Message::Memory(memory) => self.memory = memory,
            Message::Network(network) => self.network = network,
            Message::Audio(audio) => self.audio = audio,
            Message::Mpris(mpris) => self.mpris = mpris,
            Message::Tray(tray) => self.tray = tray,
            Message::WorkspaceClicked(name) => {
                std::thread::spawn(move || {
                    compositor_integration::run_command(&format!("workspace {name}"));
                });
            }
            Message::ClockToggle => self.clock_alt_mode = !self.clock_alt_mode,
            Message::PulseClick => {
                std::thread::spawn(audio::open_mixer);
            }
            Message::PulseScroll(up) => {
                std::thread::spawn(move || audio::step_volume(up));
            }
            Message::NetworkClick => {
                std::thread::spawn(|| {
                    if let Err(error) = Command::new("foot").args(["-e", "iwctl"]).spawn() {
                        eprintln!("retushell: failed to launch foot -e iwctl: {error}");
                    }
                });
            }
            Message::TrayPrimary(service, path) => {
                tray::activate(service, path, tray::TrayClick::Primary);
            }
            Message::TraySecondary(service, path) => {
                tray::activate(service, path, tray::TrayClick::Secondary);
            }
            Message::TrayContext(service, path) => {
                tray::activate(service, path, tray::TrayClick::ContextMenu);
            }
            Message::CursorMoved(x, y) => {
                self.cursor = Some((x, y));
            }
            Message::WindowOpened(id, width) => {
                if self.tooltip.map(|tooltip| tooltip.id) != Some(id) {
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
                    && self.tooltip.map(|tooltip| tooltip.id) != Some(id)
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
                if self.main_window == Some(id) {
                    self.main_window = None;
                }
            }
            Message::TooltipEnter(kind) => {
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
                if self.hovered_tooltip == Some(kind) && self.hover_generation == generation {
                    return self.show_tooltip(kind);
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

    fn label(&self, value: impl Into<String>) -> Text<'static> {
        text_widget(value.into())
            .size(self.config.font.size)
            .color(self.config.colors.foreground)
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
        match kind {
            TooltipKind::Clock => {
                let cell_width = (self.config.font.size * 2.0).max(26.0);
                let width = (cell_width * 7.0).ceil() as u32 + 22;
                let height = (self.config.font.size * 12.0 + 34.0).ceil() as u32;
                (width, height)
            }
            _ => {
                let lines = self.tooltip_lines(kind);
                let max_chars = lines
                    .iter()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or(1);
                let char_width = (self.config.font.size * 0.615).max(6.0);
                let width = ((max_chars as f32 * char_width).ceil() as u32 + 44).max(48);
                let line_height = (self.config.font.size * 1.46).ceil() as u32;
                let height = lines.len() as u32 * line_height + 18;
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
        if let Some(tooltip) = self.tooltip {
            if tooltip.id == id {
                return self.view_tooltip(tooltip.kind);
            }
        }
        self.view_bar()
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
        // The actual 1px `border-bottom: 1px solid @overlay` line.
        let overlay_line = container_widget(Space::new())
            .width(Length::Fill)
            .height(1)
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
                .map(|text| module(self.label(text))),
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
                    mouse_area(module(self.label(clock_text)))
                        .on_press(Message::ClockToggle)
                        .on_enter(Message::TooltipEnter(TooltipKind::Clock))
                        .on_exit(Message::TooltipExit(TooltipKind::Clock))
                        .into(),
                )
            }
            ModuleId::Pulseaudio => Some(
                mouse_area(module(self.label(self.audio.label())))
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
                mouse_area(module(self.label(format!("{}% ", self.cpu))))
                    .on_enter(Message::TooltipEnter(TooltipKind::Cpu))
                    .on_exit(Message::TooltipExit(TooltipKind::Cpu))
                    .into(),
            ),
            ModuleId::Memory => Some(
                mouse_area(module(self.label(format!("{}% ", self.memory))))
                    .on_enter(Message::TooltipEnter(TooltipKind::Memory))
                    .on_exit(Message::TooltipExit(TooltipKind::Memory))
                    .into(),
            ),
            ModuleId::Tray => self.view_tray(),
            ModuleId::Network => Some(
                mouse_area(module(self.label(self.network.kind.icon().to_string())))
                    .on_press(Message::NetworkClick)
                    .on_enter(Message::TooltipEnter(TooltipKind::Network))
                    .on_exit(Message::TooltipExit(TooltipKind::Network))
                    .into(),
            ),
            ModuleId::Language => Some(
                mouse_area(module(self.label(self.language.clone())))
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
                let width = (chars * char_width + 16.0).max(24.0);
                let underline = container_widget(Space::new())
                    .width(Length::Fill)
                    .height(2)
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
                .style(move |_theme, _status| button::Style {
                    background: Some(background.into()),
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
        let tray_items: Vec<Element<'_, Message>> = self
            .tray
            .iter()
            .filter_map(|item| {
                let icon = item.icon.as_ref()?;
                let widget: Element<'_, Message> = match icon {
                    tray::TrayIcon::Image(handle) => image(handle.clone())
                        .width(13)
                        .height(13)
                        .content_fit(ContentFit::Contain)
                        .into(),
                    tray::TrayIcon::Svg(handle) => svg(handle.clone())
                        .width(13)
                        .height(13)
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
        Some(module(row(tray_items).spacing(10).align_y(Alignment::Center)))
    }

    fn view_tooltip(&self, kind: TooltipKind) -> Element<'_, Message> {
        let content: Element<'_, Message> = match kind {
            TooltipKind::Clock => self.view_calendar_tooltip(),
            _ => {
                let mut lines = column![];
                for line in self.tooltip_lines(kind) {
                    lines = lines.push(self.label(line));
                }
                lines.spacing(2).into()
            }
        };

        let background = self.config.colors.background;
        let foreground = self.config.colors.foreground;
        let border = self.config.colors.border;
        let mut tooltip = container_widget(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_y(Length::Fill)
            .padding(Padding {
                top: 8.0,
                right: 10.0,
                bottom: 8.0,
                left: 10.0,
            })
            .style(move |_theme| container::Style {
                background: Some(background.into()),
                text_color: Some(foreground),
                border: Border {
                    color: border,
                    width: 1.0,
                    ..Border::default()
                },
                ..container::Style::default()
            });

        tooltip = if kind == TooltipKind::Clock {
            tooltip.center_x(Length::Fill)
        } else {
            tooltip.align_x(iced::alignment::Horizontal::Left)
        };

        tooltip.into()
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
            Some(Message::CursorMoved(position.x, position.y))
        }
        iced::Event::Window(iced::window::Event::Opened { size, .. }) => {
            Some(Message::WindowOpened(window, size.width))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(window, size.width))
        }
        _ => None,
    }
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

fn module<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container_widget(content)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 2.0,
            right: 10.0,
            bottom: 2.0,
            left: 10.0,
        })
        .into()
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
