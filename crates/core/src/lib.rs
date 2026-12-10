//! GPUI-free core of zapret-hub.
//!
//! Everything that can be reasoned about without opening a window lives here:
//! parsing `systemctl` / `pgrep` output, assembling [`ZapretStatus`] and
//! formatting the labels shown in the UI. Keeping this crate free of GPUI
//! dependencies makes the logic unit-testable with a plain `cargo test`.
//!
//! Command execution goes through the [`CommandRunner`] trait, so tests can
//! substitute canned output instead of touching the real system.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How often the UI re-probes the system status.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// Path to the `nfqws2` binary used by the fallback engine.
pub const SYSTEM_VERSION_BIN: &str = "/opt/zapret2/nfq2/nfqws2";

/// Fallback path to the system zapret2 config.
pub const SYSTEM_CONFIG_PATH: &str = "/opt/zapret2/config";

/// Shown when the version command produced no usable output.
pub const VERSION_UNKNOWN: &str = "unknown";

/// Descriptive configuration of a DPI bypass engine.
///
/// The built-in [`Engine::system_zapret2`] mirrors a system installation. A
/// bundled engine is discovered from `engines/<id>/engine.conf`, and the same
/// manifest format can describe a different engine later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    /// Stable identifier, also the directory name under `engines/`.
    pub id: String,
    /// Human-readable name shown in the UI.
    pub name: String,
    /// systemd unit that runs the engine.
    pub service: String,
    /// Process name used by `pgrep -x`.
    pub process: String,
    /// Binary invoked for the version probe.
    pub binary: PathBuf,
    /// Arguments passed to the binary for the version probe.
    pub version_args: Vec<String>,
    /// Config file shown in the UI.
    pub config: PathBuf,
}

impl Default for Engine {
    fn default() -> Self {
        Self::system_zapret2()
    }
}

impl Engine {
    /// The system-installed zapret2 layout used when no bundle is found.
    pub fn system_zapret2() -> Self {
        Self {
            id: "zapret2".to_string(),
            name: "zapret2".to_string(),
            service: "zapret2".to_string(),
            process: "nfqws2".to_string(),
            binary: PathBuf::from(SYSTEM_VERSION_BIN),
            version_args: vec!["--version".to_string()],
            config: PathBuf::from(SYSTEM_CONFIG_PATH),
        }
    }

    /// Parses an engine manifest.
    ///
    /// Format: one `key = value` per line, `#` starts a comment line. Required
    /// keys are `id`, `service`, `process` and `binary`; `name` defaults to
    /// `id`, `version_args` to `--version`, and `config` to `<dir>/config`.
    /// Relative `binary` and `config` paths resolve against `dir`.
    pub fn from_manifest(text: &str, dir: &Path) -> Option<Self> {
        let mut id = None;
        let mut name = None;
        let mut service = None;
        let mut process = None;
        let mut binary = None;
        let mut version_args = None;
        let mut config = None;

        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = strip_quotes(value.trim());
            match key.trim() {
                "id" => id = Some(value),
                "name" => name = Some(value),
                "service" => service = Some(value),
                "process" => process = Some(value),
                "binary" => binary = Some(value),
                "version_args" => version_args = Some(value),
                "config" => config = Some(value),
                _ => {}
            }
        }

        let id = id?;
        let service = service?;
        let process = process?;
        let binary = binary?;
        let name = name.unwrap_or(id);

        Some(Self {
            id: id.to_string(),
            name: name.to_string(),
            service: service.to_string(),
            process: process.to_string(),
            binary: resolve_path(binary, dir),
            version_args: version_args
                .map(|args| args.split_whitespace().map(str::to_string).collect())
                .unwrap_or_else(|| vec!["--version".to_string()]),
            config: resolve_path(config.unwrap_or("config"), dir),
        })
    }

    /// Loads `<engine_dir>/engine.conf`.
    pub fn load_from_dir(engine_dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(engine_dir.join("engine.conf")).ok()?;
        Self::from_manifest(&text, engine_dir)
    }

    /// Loads the selected engine from `root/<id>/engine.conf` in the first root
    /// that has it.
    pub fn discover_from(roots: &[PathBuf], id: &str) -> Option<Self> {
        roots
            .iter()
            .find_map(|root| Self::load_from_dir(&root.join(id)))
    }

    /// Finds the engine to run.
    ///
    /// Selection order: `ZAPRET_HUB_ENGINE` (default `zapret2`), then the
    /// bundle at `$ZAPRET_HUB_ENGINE_DIR`, next to the executable, and finally
    /// in the source tree. Falls back to [`Self::system_zapret2`].
    pub fn discover() -> Self {
        let selected = std::env::var("ZAPRET_HUB_ENGINE")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "zapret2".to_string());

        Self::discover_from(&Self::bundle_roots(), &selected).unwrap_or_else(Self::system_zapret2)
    }

    fn bundle_roots() -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Ok(dir) = std::env::var("ZAPRET_HUB_ENGINE_DIR")
            && !dir.trim().is_empty()
        {
            roots.push(PathBuf::from(dir));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(parent) = exe.parent()
        {
            roots.push(parent.join("engines"));
        }
        roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("engines"));
        roots
    }
}

fn strip_quotes(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn resolve_path(value: &str, dir: &Path) -> PathBuf {
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    }
}

/// Number of throughput samples kept for the traffic chart.
///
/// At the 2 s refresh interval this covers the last 3 minutes.
pub const TRAFFIC_HISTORY_LEN: usize = 90;

/// User preference for the color scheme.
///
/// The app starts in [`ThemePreference::System`], so the initial theme follows
/// the desktop appearance. The chosen preference is kept for the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreference {
    /// Follow the system light/dark appearance.
    #[default]
    System,
    /// Always use the light theme.
    Light,
    /// Always use the dark theme.
    Dark,
}

impl ThemePreference {
    /// All preferences, in the order they are offered in the UI.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The preference used when the app starts.
    pub fn initial() -> Self {
        Self::System
    }

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::System => "theme-system",
            Self::Light => "theme-light",
            Self::Dark => "theme-dark",
        }
    }

    /// Short label shown on the theme button.
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// Resolves the preference to whether the dark theme should be used,
    /// given the system's current appearance.
    pub fn resolve(self, system_is_dark: bool) -> bool {
        match self {
            Self::System => system_is_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Top-level sections shown in the sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// Service health and `nfqws2` details.
    #[default]
    Status,
    /// Appearance and other preferences.
    Settings,
}

impl Tab {
    /// All tabs, in the order they appear in the sidebar.
    pub const ALL: [Self; 2] = [Self::Status, Self::Settings];

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::Status => "tab-status",
            Self::Settings => "tab-settings",
        }
    }

    /// Label shown in the sidebar and as the page heading.
    pub fn label(self) -> &'static str {
        match self {
            Self::Status => "Status",
            Self::Settings => "Settings",
        }
    }

    /// Short description shown under the page heading.
    pub fn description(self) -> &'static str {
        match self {
            Self::Status => "Service health and nfqws2 details",
            Self::Settings => "Appearance and application preferences",
        }
    }
}

/// Abstraction over running external commands.
///
/// Implemented by [`SystemCommands`] in production and by closures in tests,
/// which keeps status probing deterministic and side-effect free.
pub trait CommandRunner {
    /// Returns the command's stdout, or `None` if it could not be run.
    fn stdout(&self, program: &str, args: &[&str]) -> Option<String>;
}

impl<F> CommandRunner for F
where
    F: Fn(&str, &[&str]) -> Option<String>,
{
    fn stdout(&self, program: &str, args: &[&str]) -> Option<String> {
        self(program, args)
    }
}

/// Real command runner backed by [`std::process::Command`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemCommands;

impl CommandRunner for SystemCommands {
    fn stdout(&self, program: &str, args: &[&str]) -> Option<String> {
        Command::new(program)
            .args(args)
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

/// Snapshot of the zapret2 state shown in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZapretStatus {
    pub active: bool,
    pub pid: Option<u32>,
    pub version: String,
    pub config: String,
    pub checked_at: String,
}

impl ZapretStatus {
    /// Probes the live system using `engine`.
    pub fn read(engine: &Engine) -> Self {
        Self::probe(&SystemCommands, engine)
    }

    /// Probes through an arbitrary [`CommandRunner`].
    pub fn probe<R: CommandRunner>(runner: &R, engine: &Engine) -> Self {
        let active_args = ["is-active", engine.service.as_str()];
        let active = runner
            .stdout("systemctl", &active_args)
            .is_some_and(|out| parse_active(&out));

        let pid_args = ["-x", engine.process.as_str()];
        let pid = runner
            .stdout("pgrep", &pid_args)
            .as_deref()
            .and_then(parse_pid);

        let binary = engine.binary.to_string_lossy();
        let version_args: Vec<&str> = engine.version_args.iter().map(String::as_str).collect();
        let version = runner
            .stdout(&binary, &version_args)
            .map(|out| parse_version(&out))
            .unwrap_or_else(|| format!("{} not found", engine.process));

        let checked_at = runner
            .stdout("date", &["+%H:%M:%S"])
            .map(|out| parse_checked_at(&out))
            .unwrap_or_default();

        Self {
            active,
            pid,
            version,
            config: engine.config.display().to_string(),
            checked_at,
        }
    }

    /// `active` / `inactive` label for the service.
    pub fn state_label(&self) -> &'static str {
        if self.active { "active" } else { "inactive" }
    }

    /// Human-readable description of the engine process.
    pub fn pid_label(&self, process: &str) -> String {
        match self.pid {
            Some(pid) => format!("{process} · pid {pid}"),
            None => format!("{process} process not running"),
        }
    }

    /// Last check time, or an em dash when the clock probe failed.
    pub fn checked_at_label(&self) -> String {
        if self.checked_at.is_empty() {
            "—".to_string()
        } else {
            self.checked_at.clone()
        }
    }
}

/// Parses `systemctl is-active` output. Only an exact `active` counts.
pub fn parse_active(stdout: &str) -> bool {
    stdout.trim() == "active"
}

/// Parses `/proc/net/dev`, summing every interface except loopback.
pub fn parse_net_dev(text: &str) -> TrafficCounters {
    let mut totals = TrafficCounters::default();

    for line in text.lines() {
        let Some((name, fields)) = line.split_once(':') else {
            continue;
        };
        if name.trim() == "lo" {
            continue;
        }

        let mut fields = fields.split_whitespace();
        let Some(rx_bytes) = fields.next().and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };
        // Receive columns 1-7 are packets, errors, drops, fifo, frame,
        // compressed and multicast; transmit bytes is the ninth column.
        let Some(tx_bytes) = fields.nth(7).and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };

        totals.rx_bytes = totals.rx_bytes.saturating_add(rx_bytes);
        totals.tx_bytes = totals.tx_bytes.saturating_add(tx_bytes);
    }

    totals
}

/// Reads the current kernel interface counters.
pub fn read_traffic_counters() -> Option<TrafficCounters> {
    std::fs::read_to_string("/proc/net/dev")
        .ok()
        .map(|text| parse_net_dev(&text))
}

/// Formats a byte-per-second rate in decimal units.
pub fn format_rate(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    if bytes_per_sec < 1_000.0 {
        format!("{bytes_per_sec:.0} B/s")
    } else if bytes_per_sec < 1_000_000.0 {
        format!("{:.1} KB/s", bytes_per_sec / 1_000.0)
    } else if bytes_per_sec < 1_000_000_000.0 {
        format!("{:.1} MB/s", bytes_per_sec / 1_000_000.0)
    } else {
        format!("{:.1} GB/s", bytes_per_sec / 1_000_000_000.0)
    }
}

/// Shortens a verbose `nfqws2 --version` line to its version token.
///
/// `github version v1.0.8 (93fbe9af…) lua_compat_ver 6` becomes `v1.0.8`.
/// Lines without a `version` word are returned unchanged.
pub fn short_version(version: &str) -> String {
    let mut words = version.split_whitespace();
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("version") {
            if let Some(value) = words.next() {
                return value.to_string();
            }
            break;
        }
    }
    version.to_string()
}

/// Parses the first PID from `pgrep` output.
/// Network byte counters read from the kernel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrafficCounters {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Throughput for one sample, in bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrafficPoint {
    pub rx_per_sec: f64,
    pub tx_per_sec: f64,
}

impl TrafficPoint {
    /// Converts two counter snapshots into a throughput sample.
    ///
    /// A counter that went backwards (an interface reset) yields zero for that
    /// direction, and a zero or negative interval yields a zero sample.
    pub fn between(previous: TrafficCounters, current: TrafficCounters, elapsed: Duration) -> Self {
        let seconds = elapsed.as_secs_f64();
        if seconds <= 0.0 {
            return Self::default();
        }

        Self {
            rx_per_sec: current.rx_bytes.saturating_sub(previous.rx_bytes) as f64 / seconds,
            tx_per_sec: current.tx_bytes.saturating_sub(previous.tx_bytes) as f64 / seconds,
        }
    }

    /// Combined receive and transmit rate.
    pub fn total_per_sec(&self) -> f64 {
        self.rx_per_sec + self.tx_per_sec
    }
}

/// Fixed-size rolling history of throughput samples.
#[derive(Debug)]
pub struct TrafficTelemetry {
    history: VecDeque<TrafficPoint>,
    capacity: usize,
}

impl TrafficTelemetry {
    /// Creates an empty history holding at most `capacity` samples.
    pub fn new(capacity: usize) -> Self {
        Self {
            history: VecDeque::with_capacity(capacity),
            capacity: capacity.max(1),
        }
    }

    /// Appends a sample, dropping the oldest one when the history is full.
    pub fn push(&mut self, point: TrafficPoint) {
        if self.history.len() == self.capacity {
            self.history.pop_front();
        }
        self.history.push_back(point);
    }

    /// Samples from oldest to newest.
    pub fn points(&self) -> impl Iterator<Item = &TrafficPoint> + '_ {
        self.history.iter()
    }

    /// Most recent sample.
    pub fn latest(&self) -> Option<&TrafficPoint> {
        self.history.back()
    }

    /// Number of stored samples.
    pub fn len(&self) -> usize {
        self.history.len()
    }

    /// Whether no samples have been recorded.
    pub fn is_empty(&self) -> bool {
        self.history.is_empty()
    }

    /// Maximum number of samples kept.
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// Parses the first PID from `pgrep` output.
pub fn parse_pid(stdout: &str) -> Option<u32> {
    stdout.split_whitespace().next()?.parse().ok()
}

/// Parses `nfqws2 --version`, keeping only the first line.
pub fn parse_version(stdout: &str) -> String {
    stdout
        .lines()
        .next()
        .unwrap_or(VERSION_UNKNOWN)
        .trim()
        .to_string()
}

/// Trims the timestamp printed by `date`.
pub fn parse_checked_at(stdout: &str) -> String {
    stdout.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test double that returns canned stdout per command.
    #[derive(Default)]
    struct Stub {
        systemctl: Option<&'static str>,
        pgrep: Option<&'static str>,
        version: Option<&'static str>,
        date: Option<&'static str>,
    }

    impl CommandRunner for Stub {
        fn stdout(&self, program: &str, args: &[&str]) -> Option<String> {
            let value = match (program, args) {
                ("systemctl", ["is-active", "zapret2"]) => self.systemctl,
                ("pgrep", ["-x", "nfqws2"]) => self.pgrep,
                ("/opt/zapret2/nfq2/nfqws2", ["--version"]) => self.version,
                ("date", ["+%H:%M:%S"]) => self.date,
                _ => None,
            };
            value.map(str::to_string)
        }
    }

    #[test]
    fn parse_active_accepts_exact_active_output() {
        assert!(parse_active("active\n"));
        assert!(parse_active("  active  "));
    }

    #[test]
    fn parse_active_rejects_other_states() {
        for out in [
            "inactive\n",
            "failed\n",
            "active (running)\n",
            "activating\n",
            "",
        ] {
            assert!(!parse_active(out), "expected inactive for {out:?}");
        }
    }

    #[test]
    fn parse_pid_reads_first_token() {
        assert_eq!(parse_pid("1234\n"), Some(1234));
        assert_eq!(parse_pid("  42 99\n"), Some(42));
        assert_eq!(parse_pid("0"), Some(0));
    }

    #[test]
    fn parse_pid_handles_empty_and_garbage() {
        assert_eq!(parse_pid(""), None);
        assert_eq!(parse_pid("   \n"), None);
        assert_eq!(parse_pid("nfqws2\n"), None);
        assert_eq!(parse_pid("-1\n"), None);
    }

    #[test]
    fn parse_version_keeps_first_line() {
        assert_eq!(parse_version("nfqws2 v1.2.3\nbuild xyz\n"), "nfqws2 v1.2.3");
        assert_eq!(parse_version("  v0.9  \n"), "v0.9");
    }

    #[test]
    fn parse_version_falls_back_to_unknown() {
        assert_eq!(parse_version(""), VERSION_UNKNOWN);
    }

    #[test]
    fn parse_checked_at_trims_output() {
        assert_eq!(parse_checked_at("12:34:56\n"), "12:34:56");
        assert_eq!(parse_checked_at(""), "");
    }

    #[test]
    fn probe_builds_status_from_commands() {
        let stub = Stub {
            systemctl: Some("active\n"),
            pgrep: Some("4242\n"),
            version: Some("nfqws2 v1.2.3\nextra\n"),
            date: Some("09:41:00\n"),
        };

        assert_eq!(
            ZapretStatus::probe(&stub, &Engine::default()),
            ZapretStatus {
                active: true,
                pid: Some(4242),
                version: "nfqws2 v1.2.3".into(),
                config: SYSTEM_CONFIG_PATH.into(),
                checked_at: "09:41:00".into(),
            }
        );
    }

    #[test]
    fn probe_degrades_gracefully_when_commands_fail() {
        let status = ZapretStatus::probe(&Stub::default(), &Engine::default());

        assert!(!status.active);
        assert_eq!(status.pid, None);
        assert_eq!(status.version, "nfqws2 not found");
        assert_eq!(status.config, SYSTEM_CONFIG_PATH);
        assert_eq!(status.checked_at, "");
    }

    #[test]
    fn probe_treats_inactive_service_and_empty_version_as_unknown() {
        let stub = Stub {
            systemctl: Some("inactive\n"),
            version: Some(""),
            ..Default::default()
        };
        let status = ZapretStatus::probe(&stub, &Engine::default());

        assert!(!status.active);
        assert_eq!(status.version, VERSION_UNKNOWN);
    }

    #[test]
    fn state_label_reflects_activity() {
        let active = ZapretStatus {
            active: true,
            ..ZapretStatus::probe(&Stub::default(), &Engine::default())
        };
        let inactive = ZapretStatus {
            active: false,
            ..ZapretStatus::probe(&Stub::default(), &Engine::default())
        };

        assert_eq!(active.state_label(), "active");
        assert_eq!(inactive.state_label(), "inactive");
    }

    #[test]
    fn pid_label_reports_pid_or_missing_process() {
        let mut status = ZapretStatus::probe(&Stub::default(), &Engine::default());
        assert_eq!(status.pid_label("nfqws2"), "nfqws2 process not running");

        status.pid = Some(777);
        assert_eq!(status.pid_label("nfqws2"), "nfqws2 · pid 777");
    }

    #[test]
    fn checked_at_label_falls_back_to_em_dash() {
        let mut status = ZapretStatus::probe(&Stub::default(), &Engine::default());
        assert_eq!(status.checked_at_label(), "—");

        status.checked_at = "09:41:00".into();
        assert_eq!(status.checked_at_label(), "09:41:00");
    }

    #[test]
    fn refresh_interval_is_two_seconds() {
        assert_eq!(REFRESH_INTERVAL, Duration::from_secs(2));
    }

    #[test]
    fn parse_net_dev_sums_non_loopback_interfaces() {
        let text = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 0 0 0 0 0 0 0 2000 0 0 0 0 0 0 0
  eth0: 5000 0 0 0 0 0 0 0 3000 0 0 0 0 0 0 0
 wlan0: 7000 0 0 0 0 0 0 0 9000 0 0 0 0 0 0 0
";

        assert_eq!(
            parse_net_dev(text),
            TrafficCounters {
                rx_bytes: 12_000,
                tx_bytes: 12_000,
            }
        );
    }

    #[test]
    fn parse_net_dev_skips_malformed_lines() {
        let text = "no colon here\neth0: notanumber 0 0 0 0 0 0 0 0 0 0 0 0 0 0\nlo: 1 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(text), TrafficCounters::default());
    }

    #[test]
    fn parse_net_dev_of_empty_output_is_zero() {
        assert_eq!(parse_net_dev(""), TrafficCounters::default());
    }

    #[test]
    fn traffic_point_between_computes_rates() {
        let point = TrafficPoint::between(
            TrafficCounters {
                rx_bytes: 1_000,
                tx_bytes: 500,
            },
            TrafficCounters {
                rx_bytes: 3_000,
                tx_bytes: 1_500,
            },
            Duration::from_secs(2),
        );

        assert_eq!(
            point,
            TrafficPoint {
                rx_per_sec: 1_000.0,
                tx_per_sec: 500.0,
            }
        );
        assert_eq!(point.total_per_sec(), 1_500.0);
    }

    #[test]
    fn traffic_point_handles_counter_reset_and_zero_interval() {
        let reset = TrafficPoint::between(
            TrafficCounters {
                rx_bytes: 10_000,
                tx_bytes: 10_000,
            },
            TrafficCounters {
                rx_bytes: 1_000,
                tx_bytes: 500,
            },
            Duration::from_secs(1),
        );
        assert_eq!(reset, TrafficPoint::default());

        let instant = TrafficPoint::between(
            TrafficCounters::default(),
            TrafficCounters {
                rx_bytes: 1_000,
                tx_bytes: 1_000,
            },
            Duration::ZERO,
        );
        assert_eq!(instant, TrafficPoint::default());
    }

    #[test]
    fn traffic_telemetry_keeps_only_latest_samples() {
        let mut telemetry = TrafficTelemetry::new(2);
        telemetry.push(TrafficPoint {
            rx_per_sec: 1.0,
            tx_per_sec: 0.0,
        });
        telemetry.push(TrafficPoint {
            rx_per_sec: 2.0,
            tx_per_sec: 0.0,
        });
        telemetry.push(TrafficPoint {
            rx_per_sec: 3.0,
            tx_per_sec: 0.0,
        });

        assert_eq!(telemetry.len(), 2);
        assert_eq!(telemetry.capacity(), 2);
        assert_eq!(telemetry.latest().unwrap().rx_per_sec, 3.0);
        let rx: Vec<f64> = telemetry.points().map(|point| point.rx_per_sec).collect();
        assert_eq!(rx, vec![2.0, 3.0]);
    }

    #[test]
    fn traffic_telemetry_starts_empty_and_capacity_is_at_least_one() {
        let telemetry = TrafficTelemetry::new(0);
        assert!(telemetry.is_empty());
        assert_eq!(telemetry.latest(), None);
        assert_eq!(telemetry.capacity(), 1);
    }

    #[test]
    fn format_rate_uses_decimal_units() {
        assert_eq!(format_rate(0.0), "0 B/s");
        assert_eq!(format_rate(-1.0), "0 B/s");
        assert_eq!(format_rate(f64::NAN), "0 B/s");
        assert_eq!(format_rate(512.0), "512 B/s");
        assert_eq!(format_rate(1_500.0), "1.5 KB/s");
        assert_eq!(format_rate(2_500_000.0), "2.5 MB/s");
        assert_eq!(format_rate(1_500_000_000.0), "1.5 GB/s");
    }

    #[test]
    fn short_version_extracts_the_version_token() {
        assert_eq!(
            short_version("github version v1.0.8 (93fbe9af) lua_compat_ver 6"),
            "v1.0.8"
        );
        assert_eq!(short_version("version v2.0"), "v2.0");
        assert_eq!(short_version("nfqws2 v1.2.3"), "nfqws2 v1.2.3");
        assert_eq!(short_version("nfqws2 not found"), "nfqws2 not found");
        assert_eq!(short_version(""), "");
    }

    #[test]
    fn theme_preference_starts_on_system() {
        assert_eq!(ThemePreference::default(), ThemePreference::System);
        assert_eq!(ThemePreference::initial(), ThemePreference::System);
    }

    #[test]
    fn theme_preference_lists_all_modes_in_order() {
        assert_eq!(
            ThemePreference::ALL,
            [
                ThemePreference::System,
                ThemePreference::Light,
                ThemePreference::Dark,
            ]
        );
    }

    #[test]
    fn theme_preference_resolves_against_system_appearance() {
        assert!(!ThemePreference::System.resolve(false));
        assert!(ThemePreference::System.resolve(true));
        assert!(!ThemePreference::Light.resolve(true));
        assert!(ThemePreference::Dark.resolve(false));
    }

    #[test]
    fn theme_preference_labels_and_ids_are_stable() {
        assert_eq!(ThemePreference::System.label(), "System");
        assert_eq!(ThemePreference::Light.label(), "Light");
        assert_eq!(ThemePreference::Dark.label(), "Dark");
        assert_eq!(ThemePreference::System.id(), "theme-system");
        assert_eq!(ThemePreference::Light.id(), "theme-light");
        assert_eq!(ThemePreference::Dark.id(), "theme-dark");
    }

    #[test]
    fn tab_starts_on_status() {
        assert_eq!(Tab::default(), Tab::Status);
    }

    #[test]
    fn tab_lists_all_sections_in_order() {
        assert_eq!(Tab::ALL, [Tab::Status, Tab::Settings]);
    }

    #[test]
    fn tab_labels_ids_and_descriptions_are_stable() {
        assert_eq!(Tab::Status.label(), "Status");
        assert_eq!(Tab::Settings.label(), "Settings");
        assert_eq!(Tab::Status.id(), "tab-status");
        assert_eq!(Tab::Settings.id(), "tab-settings");
        assert_eq!(
            Tab::Status.description(),
            "Service health and nfqws2 details"
        );
        assert_eq!(
            Tab::Settings.description(),
            "Appearance and application preferences"
        );
    }

    #[test]
    fn engine_manifest_resolves_relative_paths() {
        let dir = Path::new("/bundle/engines/myengine");
        let engine = Engine::from_manifest(
            "# a comment\nid = myengine\nname = \"My Engine\"\nservice = my-service\nprocess = myd\nbinary = bin/myd\nversion_args = --version -v\nconfig = conf/myd.conf\n",
            dir,
        )
        .unwrap();

        assert_eq!(engine.id, "myengine");
        assert_eq!(engine.name, "My Engine");
        assert_eq!(engine.service, "my-service");
        assert_eq!(engine.process, "myd");
        assert_eq!(engine.binary, dir.join("bin/myd"));
        assert_eq!(engine.config, dir.join("conf/myd.conf"));
        assert_eq!(engine.version_args, vec!["--version", "-v"]);
    }

    #[test]
    fn engine_manifest_keeps_absolute_paths_and_defaults() {
        let dir = Path::new("/bundle/engines/other");
        let engine = Engine::from_manifest(
            "id = other\nservice = other\nprocess = otherd\nbinary = /usr/bin/otherd\nconfig = /etc/other.conf\n",
            dir,
        )
        .unwrap();

        assert_eq!(engine.name, "other");
        assert_eq!(engine.binary, PathBuf::from("/usr/bin/otherd"));
        assert_eq!(engine.config, PathBuf::from("/etc/other.conf"));
        assert_eq!(engine.version_args, vec!["--version"]);
    }

    #[test]
    fn engine_manifest_requires_core_fields() {
        let dir = Path::new("/bundle/engines/broken");
        assert!(Engine::from_manifest("id = broken\nservice = s\nbinary = b\n", dir).is_none());
        assert!(Engine::from_manifest("", dir).is_none());
    }

    #[test]
    fn engine_load_from_dir_reads_manifest() {
        let dir =
            std::env::temp_dir().join(format!("zapret-hub-engine-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("engine.conf"),
            "id = custom\nservice = custom-service\nprocess = customd\nbinary = bin/customd\n",
        )
        .unwrap();

        let engine = Engine::load_from_dir(&dir).unwrap();
        assert_eq!(engine.id, "custom");
        assert_eq!(engine.binary, dir.join("bin/customd"));
        assert_eq!(engine.config, dir.join("config"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_discover_from_finds_selected_engine() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-engines-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let engine_dir = root.join("custom");
        std::fs::create_dir_all(&engine_dir).unwrap();
        std::fs::write(
            engine_dir.join("engine.conf"),
            "id = custom\nservice = custom-service\nprocess = customd\nbinary = bin/customd\n",
        )
        .unwrap();

        let engine = Engine::discover_from(std::slice::from_ref(&root), "custom").unwrap();
        assert_eq!(engine.id, "custom");
        assert_eq!(engine.service, "custom-service");
        assert!(Engine::discover_from(std::slice::from_ref(&root), "missing").is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn probe_uses_engine_fields() {
        let engine = Engine {
            id: "custom".into(),
            name: "Custom DPI".into(),
            service: "custom-service".into(),
            process: "customd".into(),
            binary: PathBuf::from("/opt/custom/dpi"),
            version_args: vec!["--version".into()],
            config: PathBuf::from("/opt/custom/config"),
        };
        let runner = |program: &str, _args: &[&str]| -> Option<String> {
            match program {
                "systemctl" => Some("active\n".to_string()),
                "pgrep" => Some("77\n".to_string()),
                "/opt/custom/dpi" => Some("custom v9\n".to_string()),
                "date" => Some("12:00:00\n".to_string()),
                _ => None,
            }
        };

        let status = ZapretStatus::probe(&runner, &engine);
        assert!(status.active);
        assert_eq!(status.pid, Some(77));
        assert_eq!(status.version, "custom v9");
        assert_eq!(status.config, "/opt/custom/config");
        assert_eq!(status.pid_label("customd"), "customd · pid 77");
    }
}
