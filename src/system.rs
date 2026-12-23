use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Local;
use futures::channel::mpsc::UnboundedSender;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::Message;
use crate::config::{ClockConfig, Intervals};
use crate::worker::Cancel;

#[derive(Debug, Clone, PartialEq)]
pub struct BatteryInfo {
    pub name: String,
    pub capacity: u8,
    pub status: String,
    pub power_w: Option<f32>,
}

impl BatteryInfo {
    pub fn icon(&self) -> &'static str {
        if self.status == "Charging" {
            return "󰂄";
        }
        match self.capacity {
            90..=100 => "󰁹",
            70..=89 => "󰂂",
            50..=69 => "󰂀",
            30..=49 => "󰁾",
            15..=29 => "󰁻",
            _ => "󰁺",
        }
    }

    pub fn label(&self) -> String {
        format!("{} {}%", self.icon(), self.capacity)
    }

    pub fn tooltip_lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!("{} {}%", self.name, self.capacity),
            format!("Status: {}", self.status),
        ];
        if let Some(power) = self.power_w {
            lines.push(format!("Power: {power:.1} W"));
        }
        lines
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Network {
    Wifi { signal: u8 },
    Ethernet,
    Disconnected,
}

impl Network {
    pub fn icon(&self) -> &'static str {
        const WIFI_ICONS: [&str; 5] = ["󰤯", "󰤟", "󰤢", "󰤥", "󰤨"];
        match self {
            Network::Wifi { signal } => {
                // Same bucketing as waybar's getIcon(): 100 / icons.len() per step.
                let index = ((*signal as usize) / 20).min(WIFI_ICONS.len() - 1);
                WIFI_ICONS[index]
            }
            Network::Ethernet => "󰀂",
            Network::Disconnected => "󰤮",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkInfo {
    pub kind: Network,
    pub interface: Option<String>,
    pub ssid: Option<String>,
    pub frequency_mhz: Option<u32>,
    pub down_bps: u64,
    pub up_bps: u64,
}

impl Default for NetworkInfo {
    fn default() -> Self {
        Self {
            kind: Network::Disconnected,
            interface: None,
            ssid: None,
            frequency_mhz: None,
            down_bps: 0,
            up_bps: 0,
        }
    }
}

impl NetworkInfo {
    pub fn tooltip_lines(&self) -> Vec<String> {
        match &self.kind {
            Network::Wifi { .. } => {
                let name = self
                    .ssid
                    .clone()
                    .or_else(|| self.interface.clone())
                    .unwrap_or_else(|| "Wi-Fi".to_string());
                let frequency = self
                    .frequency_mhz
                    .map(|mhz| format!("{:.1}", mhz as f64 / 1000.0))
                    .unwrap_or_else(|| "?".to_string());
                vec![
                    format!("{name} ({frequency} GHz)"),
                    format!(
                        "⇣{}  ⇡{}",
                        format_rate(self.down_bps),
                        format_rate(self.up_bps)
                    ),
                ]
            }
            Network::Ethernet => vec![format!(
                "⇣{}  ⇡{}",
                format_rate(self.down_bps),
                format_rate(self.up_bps)
            )],
            Network::Disconnected => vec!["Disconnected".to_string()],
        }
    }
}

fn format_rate(bytes_per_sec: u64) -> String {
    const UNITS: [&str; 4] = ["B/s", "KiB/s", "MiB/s", "GiB/s"];
    let mut value = bytes_per_sec as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn spawn_clock_worker(
    tx: UnboundedSender<Message>,
    clock: ClockConfig,
    interval_ms: u64,
    cancel: Cancel,
) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name("clock".into())
        .spawn(move || clock_worker(tx, clock, interval_ms, cancel))
        .ok()
}

pub fn spawn_system_worker(
    tx: UnboundedSender<Message>,
    intervals: Intervals,
    cancel: Cancel,
) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name("system-stats".into())
        .spawn(move || system_worker(tx, intervals, cancel))
        .ok()
}

fn clock_worker(
    tx: UnboundedSender<Message>,
    clock: ClockConfig,
    interval_ms: u64,
    cancel: Cancel,
) {
    let mut last: Option<(String, String)> = None;
    loop {
        if cancel.is_cancelled() || tx.is_closed() {
            break;
        }
        let now = Local::now();
        let main = now.format(&clock.format).to_string();
        let alt = now.format(&clock.alt_format).to_string();
        let current = (main, alt);
        if last.as_ref() != Some(&current) {
            let _ = tx.unbounded_send(Message::Clock {
                main: current.0.clone(),
                alt: current.1.clone(),
            });
            last = Some(current);
        }
        // Wake often enough to hit the next minute without visible lag.
        if cancel.wait(Duration::from_millis(interval_ms)) {
            break;
        }
    }
}

fn system_worker(tx: UnboundedSender<Message>, intervals: Intervals, cancel: Cancel) {
    let mut prev_cpu = read_cpu();
    let mut last_cpu: Option<u8> = None;
    let mut last_memory: Option<u8> = None;
    let mut last_network: Option<NetworkInfo> = None;
    let mut last_battery: Option<Option<BatteryInfo>> = None;
    let mut iwd = IwdClient::new();
    let mut last_net_stats: Option<(String, u64, u64, Instant)> = None;
    let mut next_network = Instant::now();

    loop {
        if cancel.is_cancelled() || tx.is_closed() {
            break;
        }
        let now = Instant::now();
        let cpu = if let Some((total, idle)) = read_cpu() {
            let usage = prev_cpu.and_then(|(prev_total, prev_idle)| {
                let total_delta = total.saturating_sub(prev_total);
                let idle_delta = idle.saturating_sub(prev_idle);
                (total_delta > 0).then(|| {
                    let busy = total_delta.saturating_sub(idle_delta);
                    ((busy as f64 / total_delta as f64) * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u8
                })
            });
            prev_cpu = Some((total, idle));
            usage
        } else {
            None
        };

        if let Some(cpu) = cpu
            && last_cpu != Some(cpu)
        {
            let _ = tx.unbounded_send(Message::Cpu(cpu));
            last_cpu = Some(cpu);
        }

        if let Some(memory) = read_memory_percent() {
            if last_memory != Some(memory) {
                let _ = tx.unbounded_send(Message::Memory(memory));
                last_memory = Some(memory);
            }
        } else if last_memory.is_none() {
            let _ = tx.unbounded_send(Message::Memory(0));
            last_memory = Some(0);
        }

        let battery = read_battery();
        if last_battery.as_ref() != Some(&battery) {
            let _ = tx.unbounded_send(Message::Battery(battery.clone()));
            last_battery = Some(battery);
        }

        if now >= next_network {
            let network = read_network(&mut iwd, &mut last_net_stats, now);
            if last_network.as_ref() != Some(&network) {
                let _ = tx.unbounded_send(Message::Network(network.clone()));
                last_network = Some(network);
            }
            next_network = now + Duration::from_millis(intervals.network_ms);
        }

        if cancel.wait(Duration::from_millis(intervals.system_ms)) {
            break;
        }
    }
}

struct IwdClient {
    connection: Option<Connection>,
}

impl IwdClient {
    fn new() -> Self {
        Self { connection: None }
    }

    fn query(&mut self, interface: &str) -> Option<(String, Option<u32>)> {
        if self.connection.is_none() {
            self.connection = Connection::system().ok();
        }
        let connection = self.connection.as_ref()?.clone();
        let result = query_iwd(&connection, interface);
        if result.is_none() {
            // The bus might have gone away; reconnect on the next poll. If iwd is
            // simply not running the reconnect attempt is cheap and harmless.
            self.connection = None;
        }
        result
    }
}

fn query_iwd(connection: &Connection, interface: &str) -> Option<(String, Option<u32>)> {
    let reply = connection
        .call_method(
            Some("net.connman.iwd"),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .ok()?;
    let objects: HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>> =
        reply.body().deserialize().ok()?;

    let station_path = objects.iter().find_map(|(path, interfaces)| {
        let device = interfaces.get("net.connman.iwd.Device")?;
        let name = device.get("Name").and_then(zv_string)?;
        (name == interface && interfaces.contains_key("net.connman.iwd.Station"))
            .then(|| path.clone())
    })?;

    let station = objects.get(&station_path)?.get("net.connman.iwd.Station")?;
    let connected_path = station.get("ConnectedNetwork").and_then(zv_object_path)?;
    if connected_path.to_string().is_empty() || connected_path.to_string() == "/" {
        return None;
    }

    let ssid = objects
        .get(&connected_path)
        .and_then(|interfaces| interfaces.get("net.connman.iwd.Network"))
        .and_then(|network| network.get("Name"))
        .and_then(zv_string)
        .or_else(|| decode_ssid_from_path(&connected_path))?;

    let path_string = station_path.to_string();
    let frequency = connection
        .call_method(
            Some("net.connman.iwd"),
            path_string.as_str(),
            Some("net.connman.iwd.StationDiagnostic"),
            "GetDiagnostics",
            &(),
        )
        .ok()
        .and_then(|reply| {
            let diagnostics: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
            let value = diagnostics.get("Frequency")?.try_clone().ok()?;
            u32::try_from(value).ok()
        });

    Some((ssid, frequency))
}

fn zv_string(value: &OwnedValue) -> Option<String> {
    String::try_from(value.try_clone().ok()?).ok()
}

fn zv_object_path(value: &OwnedValue) -> Option<OwnedObjectPath> {
    OwnedObjectPath::try_from(value.try_clone().ok()?).ok()
}

fn decode_ssid_from_path(path: &OwnedObjectPath) -> Option<String> {
    let path = path.to_string();
    let last = path.rsplit('/').next()?;
    let hex = last.split('_').next()?;
    if hex.is_empty() || hex.len() % 2 != 0 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for index in (0..hex.len()).step_by(2) {
        bytes.push(u8::from_str_radix(&hex[index..index + 2], 16).ok()?);
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|value| !value.is_empty())
}

pub fn parse_cpu_stat(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().next()?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|field| field.parse().ok())
        .collect();
    if fields.len() < 4 {
        return None;
    }
    let count = fields.len().min(8);
    let total: u64 = fields[..count].iter().sum();
    let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
    Some((total, idle))
}

fn read_cpu() -> Option<(u64, u64)> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    parse_cpu_stat(&stat)
}

fn read_battery() -> Option<BatteryInfo> {
    read_battery_from(Path::new("/sys/class/power_supply"))
}

pub fn read_battery_from(root: &Path) -> Option<BatteryInfo> {
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = fs::read_to_string(path.join("type")).unwrap_or_default();
        let name = entry.file_name().to_string_lossy().to_string();
        if kind.trim() != "Battery" && !name.starts_with("BAT") {
            continue;
        }
        let Some(capacity) = fs::read_to_string(path.join("capacity"))
            .ok()
            .and_then(|value| value.trim().parse::<u8>().ok())
        else {
            continue;
        };
        let status = fs::read_to_string(path.join("status"))
            .map(|value| value.trim().to_string())
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "Unknown".to_string());
        let power_w = fs::read_to_string(path.join("power_now"))
            .ok()
            .and_then(|value| value.trim().parse::<i64>().ok())
            .filter(|value| *value > 0)
            .map(|microwatts| microwatts as f32 / 1_000_000.0);
        return Some(BatteryInfo {
            name,
            capacity: capacity.min(100),
            status,
            power_w,
        });
    }
    None
}

pub fn parse_memory_percent(content: &str) -> Option<u8> {
    let mut values: HashMap<&str, u64> = HashMap::new();
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(value) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        values.insert(key.trim_end_matches(':'), value);
    }

    let total = *values.get("MemTotal")?;
    if total == 0 {
        return Some(0);
    }
    let available = values
        .get("MemAvailable")
        .copied()
        .or_else(|| {
            let free = *values.get("MemFree")?;
            let buffers = values.get("Buffers").copied().unwrap_or(0);
            let cached = values.get("Cached").copied().unwrap_or(0);
            Some(free + buffers + cached)
        })
        .unwrap_or(0);
    let used = total.saturating_sub(available);
    Some(
        ((used as f64 / total as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8,
    )
}

fn read_memory_percent() -> Option<u8> {
    let content = fs::read_to_string("/proc/meminfo").ok()?;
    parse_memory_percent(&content)
}

fn read_network(
    iwd: &mut IwdClient,
    last_stats: &mut Option<(String, u64, u64, Instant)>,
    now: Instant,
) -> NetworkInfo {
    let Some(interface) = default_interface() else {
        return NetworkInfo::default();
    };

    let wireless = Path::new(&format!("/sys/class/net/{interface}/wireless")).exists();
    let kind = if wireless {
        let signal = read_wifi_signal(&interface).unwrap_or(0);
        Network::Wifi { signal }
    } else {
        let carrier = fs::read_to_string(format!("/sys/class/net/{interface}/carrier"))
            .map(|value| value.trim() == "1")
            .unwrap_or(false);
        let state = fs::read_to_string(format!("/sys/class/net/{interface}/operstate"))
            .map(|value| value.trim() == "up")
            .unwrap_or(false);
        if carrier || state {
            Network::Ethernet
        } else {
            Network::Disconnected
        }
    };

    let rx = fs::read_to_string(format!("/sys/class/net/{interface}/statistics/rx_bytes"))
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok());
    let tx = fs::read_to_string(format!("/sys/class/net/{interface}/statistics/tx_bytes"))
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok());

    let (down_bps, up_bps) = match (rx, tx) {
        (Some(rx), Some(tx)) => {
            let rates = if let Some((last_interface, last_rx, last_tx, last_time)) = last_stats {
                if last_interface == &interface {
                    let elapsed = now.duration_since(*last_time).as_secs_f64().max(0.001);
                    (
                        (rx.saturating_sub(*last_rx) as f64 / elapsed) as u64,
                        (tx.saturating_sub(*last_tx) as f64 / elapsed) as u64,
                    )
                } else {
                    (0, 0)
                }
            } else {
                (0, 0)
            };
            *last_stats = Some((interface.clone(), rx, tx, now));
            rates
        }
        _ => {
            *last_stats = None;
            (0, 0)
        }
    };

    let (ssid, frequency_mhz) = if wireless {
        match iwd.query(&interface) {
            Some((ssid, frequency)) => (Some(ssid), frequency),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    NetworkInfo {
        kind,
        interface: Some(interface),
        ssid,
        frequency_mhz,
        down_bps,
        up_bps,
    }
}

pub fn parse_default_interface(routes: &str) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    for line in routes.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 8 {
            continue;
        }
        let destination = fields[1];
        let flags = u32::from_str_radix(fields[3], 16).unwrap_or(0);
        if destination != "00000000" || flags & 0x1 == 0 {
            continue;
        }
        let metric = fields[6].parse::<u32>().unwrap_or(u32::MAX);
        if best
            .as_ref()
            .is_none_or(|(best_metric, _)| metric < *best_metric)
        {
            best = Some((metric, fields[0].to_string()));
        }
    }
    best.map(|(_, interface)| interface)
}

fn default_interface() -> Option<String> {
    let routes = fs::read_to_string("/proc/net/route").ok()?;
    parse_default_interface(&routes)
}

pub fn parse_wifi_signal(content: &str, interface: &str) -> Option<u8> {
    for line in content.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        if name.trim() != interface {
            continue;
        }
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() < 3 {
            return None;
        }
        // status link level noise ...
        let quality = fields[1].trim_end_matches('.').parse::<f32>().ok();
        if let Some(quality) = quality {
            // The wireless extensions quality scale tops out at 70.
            let percent = (quality / 70.0 * 100.0).round().clamp(0.0, 100.0);
            return Some(percent as u8);
        }
        let level = fields[2].trim_end_matches('.').parse::<f32>().ok()?;
        let percent = ((level + 100.0) / 70.0 * 100.0).round().clamp(0.0, 100.0);
        return Some(percent as u8);
    }
    None
}

fn read_wifi_signal(interface: &str) -> Option<u8> {
    let content = fs::read_to_string("/proc/net/wireless").ok()?;
    parse_wifi_signal(&content, interface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(path)
    }

    #[test]
    fn parses_proc_stat_fixture() {
        let stat = include_str!("../tests/fixtures/proc-stat.txt");
        assert_eq!(parse_cpu_stat(stat), Some((1010, 860)));
        assert_eq!(parse_cpu_stat("cpu  1 2 3"), None);
    }

    #[test]
    fn parses_meminfo_fixture() {
        let meminfo = include_str!("../tests/fixtures/meminfo.txt");
        assert_eq!(parse_memory_percent(meminfo), Some(38));
        assert_eq!(
            parse_memory_percent("MemTotal: 10 kB\nMemFree: 4 kB\nBuffers: 2 kB\nCached: 1 kB"),
            Some(30)
        );
        assert_eq!(parse_memory_percent("MemTotal: 0 kB"), Some(0));
    }

    #[test]
    fn parses_battery_sysfs_fixture() {
        let battery = read_battery_from(&fixture("")).expect("fixture battery");
        assert_eq!(battery.capacity, 73);
        assert_eq!(battery.status, "Discharging");
        assert_eq!(battery.power_w, Some(8.5));
        assert_eq!(battery.label(), "󰂂 73%");
        assert!(
            battery
                .tooltip_lines()
                .iter()
                .any(|line| line.contains("8.5 W"))
        );
    }

    #[test]
    fn parses_route_and_wireless_fixtures() {
        let routes = include_str!("../tests/fixtures/route.txt");
        assert_eq!(parse_default_interface(routes).as_deref(), Some("wlan0"));
        let wireless = include_str!("../tests/fixtures/wireless.txt");
        assert_eq!(parse_wifi_signal(wireless, "wlan0"), Some(74));
        assert_eq!(parse_wifi_signal(wireless, "eth0"), None);
    }

    #[test]
    fn network_tooltip_and_icons() {
        let wifi = Network::Wifi { signal: 52 };
        assert_eq!(wifi.icon(), "󰤢");
        assert_eq!(Network::Ethernet.icon(), "󰀂");
        let info = NetworkInfo {
            kind: wifi,
            interface: Some("wlan0".into()),
            ssid: Some("home".into()),
            frequency_mhz: Some(5180),
            down_bps: 2048,
            up_bps: 1024,
        };
        assert_eq!(
            info.tooltip_lines(),
            vec![
                "home (5.2 GHz)".to_string(),
                "⇣2.0 KiB/s  ⇡1.0 KiB/s".to_string()
            ]
        );
    }
}
