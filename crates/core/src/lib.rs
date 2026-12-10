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
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How often the UI re-probes the system status.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// Timeout for one strategy-check request, in seconds.
pub const CHECK_TIMEOUT_SECS: u64 = 5;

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
    /// Directory that contains `engine.conf` and the bundled strategies.
    pub root: PathBuf,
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
            root: PathBuf::from("/opt/zapret2"),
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

        let lines = logical_lines(text);
        for line in &lines {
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
            root: dir.to_path_buf(),
        })
    }

    /// Directory holding this engine's bundled and downloaded strategies.
    pub fn strategy_dir(&self) -> PathBuf {
        self.root.join("strategies")
    }

    /// Directory holding the default strategy-check target list.
    pub fn check_dir(&self) -> PathBuf {
        self.root.join("check")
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
        // The bundle lives at the workspace root during `cargo run`, while
        // this crate's manifest directory is `crates/core`.
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        roots.push(manifest.join("engines"));
        if let Some(workspace) = manifest.parent().and_then(Path::parent) {
            roots.push(workspace.join("engines"));
        }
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

/// Joins lines that end with `\` so long values can span several lines.
///
/// The continuation marker and the surrounding whitespace are removed, and the
/// pieces are joined with a single space.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();

    for raw in text.lines() {
        let line = raw.trim();
        let continues = line.ends_with('\\');
        let part = line.trim_end_matches('\\').trim();

        if pending.is_empty() {
            if continues {
                pending.push_str(part);
            } else {
                lines.push(part.to_string());
            }
        } else {
            pending.push(' ');
            pending.push_str(part);
            if !continues {
                lines.push(std::mem::take(&mut pending));
            }
        }
    }

    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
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
    /// Traffic, service control and the loaded engine.
    #[default]
    Engine,
    /// Strategy presets and active-engine target checks.
    Strategies,
    /// Host and IP lists used by the engine.
    Hosts,
    /// Telegram MTProto WebSocket proxy.
    Telegram,
    /// Appearance and other preferences.
    Settings,
}

impl Tab {
    /// All tabs, in the order they appear in the sidebar.
    pub const ALL: [Self; 5] = [
        Self::Engine,
        Self::Strategies,
        Self::Hosts,
        Self::Telegram,
        Self::Settings,
    ];

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::Engine => "tab-engine",
            Self::Strategies => "tab-strategies",
            Self::Hosts => "tab-hosts",
            Self::Telegram => "tab-telegram",
            Self::Settings => "tab-settings",
        }
    }

    /// Label shown in the sidebar and as the page heading.
    pub fn label(self) -> &'static str {
        match self {
            Self::Engine => "Engine settings",
            Self::Strategies => "Strategies",
            Self::Hosts => "Hosts",
            Self::Telegram => "Telegram",
            Self::Settings => "Settings",
        }
    }

    /// Short description shown under the page heading.
    pub fn description(self) -> &'static str {
        match self {
            Self::Engine => "Traffic, service control and the loaded engine",
            Self::Strategies => "Presets, target checks and remote strategy sources",
            Self::Hosts => "Host and IP lists used by the strategy presets",
            Self::Telegram => "MTProto WebSocket proxy for Telegram Desktop",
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

    /// Runs a command and reports its exit status together with its output.
    ///
    /// The default implementation treats a present stdout as success, which
    /// keeps simple test doubles working without extra code.
    fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
        match self.stdout(program, args) {
            Some(stdout) => CommandOutcome {
                success: true,
                code: Some(0),
                stdout,
                stderr: String::new(),
            },
            None => CommandOutcome::default(),
        }
    }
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

    fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
        match Command::new(program).args(args).output() {
            Ok(output) => CommandOutcome {
                success: output.status.success(),
                code: output.status.code(),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Err(err) => CommandOutcome {
                success: false,
                code: None,
                stdout: String::new(),
                stderr: err.to_string(),
            },
        }
    }
}

/// Result of running a command that reports success separately from output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutcome {
    /// Whether the command exited successfully.
    pub success: bool,
    /// Process exit code when the command actually ran.
    pub code: Option<i32>,
    /// Captured standard output.
    pub stdout: String,
    /// Captured standard error, used to explain failures.
    pub stderr: String,
}

/// Action performed on the engine's systemd unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    /// Start the engine service.
    Start,
    /// Stop the engine service.
    Stop,
    /// Restart the engine service.
    Restart,
}

impl ServiceAction {
    /// All actions, in the order the UI offers them.
    pub const ALL: [Self; 3] = [Self::Start, Self::Stop, Self::Restart];

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::Start => "service-start",
            Self::Stop => "service-stop",
            Self::Restart => "service-restart",
        }
    }

    /// Button label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
        }
    }

    /// The `systemctl` verb that performs the action.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }

    /// Past tense used in success messages.
    pub fn past_tense(self) -> &'static str {
        match self {
            Self::Start => "Started",
            Self::Stop => "Stopped",
            Self::Restart => "Restarted",
        }
    }
}

/// Result of a [`control_service`] call, ready for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceOutcome {
    /// The action that was attempted.
    pub action: ServiceAction,
    /// The systemd unit the action targeted.
    pub service: String,
    /// Whether `systemctl` reported success.
    pub success: bool,
    /// Failure reason; empty on success.
    pub message: String,
}

impl ServiceOutcome {
    /// One-line summary shown under the service controls.
    pub fn summary(&self) -> String {
        if self.success {
            format!("{} {}", self.action.past_tense(), self.service)
        } else {
            format!(
                "Cannot {} {}: {}",
                self.action.verb(),
                self.service,
                self.message
            )
        }
    }
}

/// Runs `systemctl <action> <engine.service>` through `runner`.
///
/// The outcome is returned instead of panicking so the UI can report failures,
/// including the polkit authentication errors that `systemctl` produces when
/// the user is not allowed to control the unit.
pub fn control_service<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    action: ServiceAction,
) -> ServiceOutcome {
    let result = runner.run("systemctl", &[action.verb(), engine.service.as_str()]);
    ServiceOutcome {
        action,
        service: engine.service.clone(),
        success: result.success,
        message: if result.success {
            String::new()
        } else {
            explain_failure(&result.stderr)
        },
    }
}

/// Runs a service action with root privileges.
///
/// Tries passwordless `sudo -n` first and falls back to `pkexec`, so the tray
/// and the UI do not leave a blocking polkit prompt in the background.
pub fn control_service_privileged<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    action: ServiceAction,
) -> ServiceOutcome {
    let verb = action.verb();
    let service = engine.service.as_str();
    let sudo = runner.run("sudo", &["-n", "systemctl", verb, service]);
    let result = if sudo.success {
        sudo
    } else {
        runner.run("pkexec", &["systemctl", verb, service])
    };
    ServiceOutcome {
        action,
        service: engine.service.clone(),
        success: result.success,
        message: if result.success {
            String::new()
        } else {
            explain_failure(&result.stderr)
        },
    }
}

/// Turns the stderr of a failed command into a sentence the UI can show.
///
/// Permission problems are the common case for `systemctl`, so they get a
/// dedicated hint about polkit instead of the raw `systemctl` wording.
pub fn explain_failure(stderr: &str) -> String {
    let trimmed = stderr.trim();
    let lower = trimmed.to_lowercase();
    let permission = lower.contains("access denied")
        || lower.contains("interactive authentication")
        || lower.contains("permission denied")
        || lower.contains("not permitted");
    if permission {
        "permission denied — authenticate with polkit".to_string()
    } else if trimmed.is_empty() {
        "the command failed without an error message".to_string()
    } else {
        trimmed.to_string()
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

/// A named set of `nfqws2` arguments — a DPI bypass strategy preset.
///
/// Strategies are shipped under `engines/<id>/strategies/*.strategy` and can
/// also be downloaded from a git repository, so the same format describes a
/// bundled preset and a remotely maintained one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strategy {
    /// Stable identifier, unique within a strategy list.
    pub id: String,
    /// Human-readable name shown in the UI.
    pub name: String,
    /// One-line explanation of what the strategy does.
    pub description: String,
    /// Raw `nfqws2` option string, including `--new` profile separators.
    pub args: String,
}

impl Strategy {
    /// Parses a strategy manifest.
    ///
    /// Format: one `key = value` per line, `#` starts a comment line. A line
    /// ending with `\` continues the value on the next line, which keeps long
    /// `nfqws2` option strings readable. `args` is required and may contain
    /// `=`. Missing `id` falls back to `fallback_id` (normally the file stem),
    /// and `name` falls back to the id.
    pub fn from_manifest(text: &str, fallback_id: &str) -> Option<Self> {
        let mut id = None;
        let mut name = None;
        let mut description = None;
        let mut args = None;

        let lines = logical_lines(text);
        for line in &lines {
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
                "description" => description = Some(value),
                "args" => args = Some(value),
                _ => {}
            }
        }

        let id = id.filter(|value| !value.is_empty()).unwrap_or(fallback_id);
        let args = args.filter(|value| !value.trim().is_empty())?;
        if id.trim().is_empty() {
            return None;
        }

        Some(Self {
            name: name
                .filter(|value| !value.is_empty())
                .unwrap_or(id)
                .to_string(),
            id: id.to_string(),
            description: description.unwrap_or_default().to_string(),
            args: args.to_string(),
        })
    }

    /// Argument preview shortened to at most `max_chars` characters.
    pub fn args_preview(&self, max_chars: usize) -> String {
        if self.args.chars().count() <= max_chars {
            return self.args.clone();
        }
        let mut preview: String = self.args.chars().take(max_chars).collect();
        preview.push('…');
        preview
    }

    /// Expands engine-relative placeholders in [`Self::args`].
    ///
    /// Bundled strategies use `<ENGINE>`, `<LISTS>`, `<LUA>` and `<BIN>` so the
    /// same manifest works from the source tree and from an installed bundle.
    pub fn expand_args(&self, engine: &Engine) -> String {
        expand_strategy_args(&self.args, engine)
    }
}

/// Replaces `<ENGINE>`, `<LISTS>`, `<LUA>` and `<BIN>` with paths inside
/// `engine`.
pub fn expand_strategy_args(args: &str, engine: &Engine) -> String {
    let root = engine.root.to_string_lossy();
    let hostlist = format!("--hostlist={root}/lists/list-general.txt");
    args.replace("<ENGINE>", &root)
        .replace("<LISTS>", &format!("{root}/lists"))
        .replace("<LUA>", &format!("{root}/lua"))
        .replace("<BIN>", &format!("{root}/bin"))
        .replace("<HOSTLIST_NOAUTO>", &hostlist)
        .replace("<HOSTLIST>", &hostlist)
}

/// Splits a shell-like option string into arguments.
///
/// Whitespace separates arguments; double and single quotes group text and are
/// removed, and a backslash escapes the next character outside single quotes.
pub fn split_args(args: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut has_current = false;
    let mut quote: Option<char> = None;
    let mut chars = args.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some(active) => {
                if ch == active {
                    quote = None;
                } else if ch == '\\' && active == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                ' ' | '\t' | '\n' => {
                    if has_current {
                        result.push(std::mem::take(&mut current));
                        has_current = false;
                    }
                }
                '"' | '\'' => {
                    quote = Some(ch);
                    has_current = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                    has_current = true;
                }
                _ => {
                    current.push(ch);
                    has_current = true;
                }
            },
        }
    }

    if has_current {
        result.push(current);
    }
    result
}

/// NFQUEUE number used by validation. No firewall rule is installed, so the
/// queue is never fed any packet.
pub const VALIDATION_QUEUE: u16 = 20_000;

/// Result of validating one strategy with `nfqws2 --dry-run`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrategyValidation {
    /// Id of the validated strategy.
    pub id: String,
    /// Whether `nfqws2` accepted the parameters.
    pub ok: bool,
    /// Success note or the last error line.
    pub message: String,
}

/// Validates a strategy without touching the running service.
///
/// Runs the engine with `--dry-run --qnum=<VALIDATION_QUEUE>` and the strategy's
/// expanded arguments. `nfqws2` parses the options, loads the Lua helpers and
/// checks that every host list/ipset exists, then exits. It needs no root, no
/// firewall rule and no queue, so the current strategy keeps running untouched.
pub fn validate_strategy<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    strategy: &Strategy,
) -> StrategyValidation {
    let expanded = strategy.expand_args(engine);
    let mut argv = vec![
        "--dry-run".to_string(),
        format!("--qnum={VALIDATION_QUEUE}"),
    ];
    argv.extend(split_args(&expanded));
    let args: Vec<&str> = argv.iter().map(String::as_str).collect();

    let binary = engine.binary.to_string_lossy();
    let outcome = runner.run(&binary, &args);
    let message = if outcome.success {
        "parameters verified".to_string()
    } else {
        last_line(&outcome.stderr)
            .or_else(|| last_line(&outcome.stdout))
            .unwrap_or_else(|| "validation failed".to_string())
    };

    StrategyValidation {
        id: strategy.id.clone(),
        ok: outcome.success,
        message,
    }
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Strategy currently configured in the engine's config file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveStrategy {
    /// Preset name, or `Custom configuration` when nothing matched.
    pub name: String,
    /// Matched preset id, when the config equals a known preset.
    pub matched: Option<String>,
    /// Number of profiles in the configured strategy.
    pub profiles: usize,
}

impl ActiveStrategy {
    /// Short label for the UI.
    pub fn label(&self) -> String {
        match &self.matched {
            Some(_) => self.name.clone(),
            None => format!("custom · {} profiles", self.profiles),
        }
    }
}

/// Extracts the `NFQWS2_OPT` value from a zapret2 config file.
///
/// Handles quoted values that span several lines, single-quoted values and a
/// bare value terminated by the end of the line.
pub fn parse_nfqws2_opt(text: &str) -> Option<String> {
    const KEY: &str = "NFQWS2_OPT=";
    let start = text.find(KEY)? + KEY.len();
    let rest = text[start..].trim_start_matches([' ', '\t']);
    let quote = rest.chars().next()?;

    if quote == '"' || quote == '\'' {
        let mut value = String::new();
        let mut chars = rest[quote.len_utf8()..].chars();
        while let Some(ch) = chars.next() {
            if ch == quote {
                return Some(value);
            }
            if ch == '\\' && quote == '"' {
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            } else {
                value.push(ch);
            }
        }
        Some(value)
    } else {
        rest.lines().next().map(|line| line.trim().to_string())
    }
}

/// Reads the configured strategy and matches it against the known presets.
///
/// Both the raw preset arguments (with `<HOSTLIST>` placeholders) and the
/// expanded arguments are compared, so a config written by either path is
/// recognised. A config that matches nothing is reported as a custom strategy.
pub fn read_active_strategy(engine: &Engine, strategies: &[Strategy]) -> Option<ActiveStrategy> {
    let text = std::fs::read_to_string(&engine.config).ok()?;
    let args = parse_nfqws2_opt(&text)?;
    let normalized = normalize_args(&args);
    if normalized.is_empty() {
        return None;
    }

    let profiles = normalized.matches("--new").count() + 1;
    let installed = engine_at_root(engine, &strategy_install_root(engine));
    for strategy in strategies {
        if normalized == normalize_args(&strategy.args)
            || normalized == normalize_args(&strategy.expand_args(engine))
            || normalized == normalize_args(&strategy.expand_args(&installed))
        {
            return Some(ActiveStrategy {
                name: strategy.name.clone(),
                matched: Some(strategy.id.clone()),
                profiles,
            });
        }
    }

    Some(ActiveStrategy {
        name: "Custom configuration".to_string(),
        matched: None,
        profiles,
    })
}

fn normalize_args(args: &str) -> String {
    args.replace(['"', '\''], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One target/protocol result from an isolated strategy run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxProbe {
    /// Strategy that was running during the probe.
    pub strategy_id: String,
    /// Display name of the target.
    pub target: String,
    /// Protocol that was probed.
    pub protocol: CheckProtocol,
    /// Probe classification.
    pub status: CheckStatus,
}

/// A line of output produced by `check/run-strategy.sh`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SandboxLine {
    /// One target/protocol result.
    Probe(SandboxProbe),
    /// The strategy could not be started inside the sandbox.
    StrategyFailed {
        /// Strategy id.
        strategy_id: String,
        /// Last line of the engine log.
        message: String,
    },
}

/// Parses the tab-separated output of `check/run-strategy.sh`.
pub fn parse_sandbox_output(text: &str) -> Vec<SandboxLine> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("probe") => {
                let Some(strategy_id) = fields.next() else {
                    continue;
                };
                let Some(target) = fields.next() else {
                    continue;
                };
                let Some(protocol) = fields.next().and_then(check_protocol_from_label) else {
                    continue;
                };
                let Some(status) = fields.next().and_then(check_status_from_label) else {
                    continue;
                };
                lines.push(SandboxLine::Probe(SandboxProbe {
                    strategy_id: strategy_id.to_string(),
                    target: target.to_string(),
                    protocol,
                    status,
                }));
            }
            Some("failed") => {
                let Some(strategy_id) = fields.next() else {
                    continue;
                };
                let message = fields.collect::<Vec<_>>().join("\t");
                lines.push(SandboxLine::StrategyFailed {
                    strategy_id: strategy_id.to_string(),
                    message,
                });
            }
            _ => {}
        }
    }
    lines
}

/// Successful result of `check/apply-strategy.sh`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyOutcome {
    /// Strategy that was installed.
    pub strategy_id: String,
    /// Backup of the previous config, if the script created one.
    pub backup: PathBuf,
}

/// Parses the tab-separated output of `check/apply-strategy.sh`.
///
/// The script prints `applied<TAB><id><TAB><backup>` on success and
/// `error<TAB><message>` on failure. Lines that are not result lines (for
/// example engine logs) are ignored.
pub fn parse_apply_output(text: &str) -> Result<ApplyOutcome, String> {
    let mut error = None;
    for line in text.lines() {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("applied") => {
                let strategy_id = fields.next().unwrap_or("").to_string();
                if strategy_id.is_empty() {
                    error.get_or_insert_with(|| {
                        "apply output is missing the strategy id".to_string()
                    });
                    continue;
                }
                let backup = fields.next().unwrap_or("").to_string();
                return Ok(ApplyOutcome {
                    strategy_id,
                    backup: PathBuf::from(backup),
                });
            }
            Some("error") => {
                let message = fields.collect::<Vec<_>>().join("\t");
                error.get_or_insert_with(|| {
                    if message.is_empty() {
                        "apply failed".to_string()
                    } else {
                        message
                    }
                });
            }
            _ => {}
        }
    }
    Err(error.unwrap_or_else(|| "apply script produced no result".to_string()))
}

fn check_protocol_from_label(label: &str) -> Option<CheckProtocol> {
    CheckProtocol::ALL
        .into_iter()
        .find(|protocol| protocol.label() == label)
}

fn check_status_from_label(label: &str) -> Option<CheckStatus> {
    match label {
        "OK" => Some(CheckStatus::Ok),
        "SSL" => Some(CheckStatus::Ssl),
        "UNSUP" => Some(CheckStatus::Unsupported),
        "ERROR" => Some(CheckStatus::Error),
        _ => None,
    }
}

/// Prepared inputs for an isolated strategy run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxInputs {
    /// Directory with `order.txt`, `targets.tsv`, `<id>.args` and `engine/`.
    pub dir: PathBuf,
    /// Engine copy whose paths are used by the expanded strategy arguments.
    pub engine: Engine,
    /// Strategies that have an args file, in check order.
    pub strategy_ids: Vec<String>,
}

/// Returns a copy of `engine` whose paths are rooted at `root`.
pub fn engine_at_root(engine: &Engine, root: &Path) -> Engine {
    let mut copy = engine.clone();
    copy.root = root.to_path_buf();
    if let Some(name) = engine.binary.file_name() {
        copy.binary = root.join("bin").join(name);
    }
    copy
}

/// Persistent directory for runtime assets used by an applied strategy.
///
/// It sits next to the zapret2 config, so the service user can read it.
pub fn strategy_install_root(engine: &Engine) -> PathBuf {
    engine
        .config
        .parent()
        .unwrap_or_else(|| Path::new("/opt"))
        .join("zapret-hub")
}

/// Directory of the binary the system service actually starts.
///
/// zapret2 starts `$ZAPRET_BASE/nfq2/nfqws2`. `nfqws2` reports its `EXEDIR`
/// from the path it was launched with, so when that path is a symlink the
/// blobs must live in the symlink's directory (`nfq2`), not next to the
/// canonical target. Falls back to the bundled binary directory when the
/// system layout is absent.
pub fn system_binary_dir(engine: &Engine) -> PathBuf {
    if let Some(base) = engine.config.parent() {
        let dir = base.join("nfq2");
        if dir.join("nfqws2").is_file() {
            return dir;
        }
    }
    engine
        .binary
        .parent()
        .unwrap_or_else(|| Path::new("/opt"))
        .to_path_buf()
}

/// Copies the engine runtime (`bin`, `lua`, `lists`) into `root`.
///
/// The copy is world-readable, so both the privilege-dropping sandbox `nfqws2`
/// and the system service user can load the helpers and lists.
pub fn copy_engine_runtime(engine: &Engine, root: &Path) -> Result<Engine, String> {
    let bin_src = engine.root.join("bin");
    if !bin_src.is_dir() {
        return Err("isolated checks need the bundled engine layout (bin/)".to_string());
    }
    if engine.binary.file_name().is_none() {
        return Err("engine binary path has no file name".to_string());
    }

    std::fs::create_dir_all(root).map_err(|err| err.to_string())?;
    let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755));

    let copy = engine_at_root(engine, root);
    copy_tree(&bin_src, &copy.root.join("bin"))?;
    for part in ["lua", "lists"] {
        let src = engine.root.join(part);
        if src.is_dir() {
            copy_tree(&src, &copy.root.join(part))?;
        }
    }
    Ok(copy)
}

/// Writes one strategy's expanded arguments, one per line.
pub fn write_strategy_args(dir: &Path, strategy: &Strategy, engine: &Engine) -> Result<(), String> {
    if !safe_strategy_id(&strategy.id) {
        return Err("unsafe strategy id".to_string());
    }

    let args = split_args(&strategy.expand_args(engine));
    if args.is_empty() {
        return Err("strategy has no arguments".to_string());
    }
    if args
        .iter()
        .any(|arg| arg.chars().any(|ch| ch == '\n' || ch == '\t'))
    {
        return Err("strategy argument contains a newline or tab".to_string());
    }

    let mut body = String::new();
    for arg in &args {
        body.push_str(arg);
        body.push('\n');
    }
    std::fs::write(dir.join(format!("{}.args", strategy.id)), body).map_err(|err| err.to_string())
}

/// Copies the engine runtime and writes the sandbox input files.
///
/// Strategy arguments are written one per line, which the script reads into its
/// argv without shell evaluation.
pub fn prepare_sandbox(
    engine: &Engine,
    strategies: &[Strategy],
    targets: &[CheckTarget],
    dir: &Path,
) -> Result<SandboxInputs, String> {
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
    let sandbox = copy_engine_runtime(engine, &dir.join("engine"))?;

    let mut targets_text = String::new();
    for target in targets {
        let Some(url) = &target.url else {
            continue;
        };
        if url.chars().any(|ch| ch == '\n' || ch == '\t') {
            continue;
        }
        let name = target.name.replace(['\n', '\t'], " ");
        targets_text.push_str(&name);
        targets_text.push('\t');
        targets_text.push_str(url);
        targets_text.push('\n');
    }
    if targets_text.is_empty() {
        return Err("no URL targets to check".to_string());
    }
    std::fs::write(dir.join("targets.tsv"), targets_text).map_err(|err| err.to_string())?;

    let mut order = String::new();
    let mut ids = Vec::new();
    for strategy in strategies {
        if write_strategy_args(dir, strategy, &sandbox).is_err() {
            continue;
        }
        order.push_str(&strategy.id);
        order.push('\n');
        ids.push(strategy.id.clone());
    }
    if ids.is_empty() {
        return Err("no strategies to check".to_string());
    }
    std::fs::write(dir.join("order.txt"), order).map_err(|err| err.to_string())?;

    Ok(SandboxInputs {
        dir: dir.to_path_buf(),
        engine: sandbox,
        strategy_ids: ids,
    })
}

fn safe_strategy_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

fn copy_tree(src: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    let _ = std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755));

    let entries = std::fs::read_dir(src).map_err(|err| format!("{}: {err}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| err.to_string())?;
        let kind = entry.file_type().map_err(|err| err.to_string())?;
        let target = dest.join(entry.file_name());

        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|err| format!("{}: {err}", target.display()))?;
            let executable = entry
                .metadata()
                .map(|meta| meta.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
            let mode = if executable { 0o755 } else { 0o644 };
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

/// One host or IP list file shown in the Hosts tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostList {
    /// File name shown in the UI.
    pub name: String,
    /// Absolute path of the file.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
    /// Number of non-empty lines.
    pub lines: usize,
}

/// Directory with the host lists used by the engine.
///
/// The bundled engine keeps them in `lists/`; a system zapret2 install keeps
/// them in `ipset/`. The first directory that exists wins.
pub fn host_list_dir(engine: &Engine) -> PathBuf {
    let lists = engine.root.join("lists");
    if lists.is_dir() {
        lists
    } else {
        engine.root.join("ipset")
    }
}

/// Lists every `*.txt` file in [`host_list_dir`], sorted by name.
pub fn discover_host_lists(engine: &Engine) -> Vec<HostList> {
    let dir = host_list_dir(engine);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "txt"))
        .collect();
    paths.sort();

    paths
        .iter()
        .filter_map(|path| host_list_meta(path))
        .collect()
}

/// Reads the metadata of one host list file.
pub fn host_list_meta(path: &Path) -> Option<HostList> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(HostList {
        name: path.file_name()?.to_string_lossy().into_owned(),
        path: path.to_path_buf(),
        bytes: text.len() as u64,
        lines: text.lines().filter(|line| !line.trim().is_empty()).count(),
    })
}

/// Reads a host list file.
pub fn read_host_list(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| err.to_string())
}

/// Writes a host list file through a temporary sibling so a crash cannot leave
/// a half-written list behind.
pub fn write_host_list(path: &Path, content: &str) -> Result<(), String> {
    let temp = path.with_extension("txt.zapret-hub.tmp");
    std::fs::write(&temp, content).map_err(|err| err.to_string())?;
    if let Err(err) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(err.to_string());
    }
    Ok(())
}

/// Copies a bundle host list into the installed strategy runtime.
///
/// Strategies are applied as a snapshot of the bundle, and the running engine
/// reads `<config dir>/zapret-hub/lists`. Mirroring keeps that snapshot in
/// sync when a list is edited; restarting the service is still required for
/// `nfqws2` to reload it. Returns `None` when no installed runtime exists or
/// the file does not belong to [`host_list_dir`].
pub fn mirror_host_list(
    engine: &Engine,
    source: &Path,
    content: &str,
) -> Result<Option<PathBuf>, String> {
    let Some(name) = source.file_name() else {
        return Ok(None);
    };
    let bundle_dir = host_list_dir(engine);
    if source.parent() != Some(bundle_dir.as_path()) {
        return Ok(None);
    }
    let lists = strategy_install_root(engine).join("lists");
    if !lists.is_dir() {
        return Ok(None);
    }
    let target = lists.join(name);
    write_host_list(&target, content)?;
    Ok(Some(target))
}

/// Loads every `*.strategy` file in `dir`, sorted by file name.
///
/// Files that cannot be read or parsed are skipped, and the first strategy wins
/// when two files declare the same id. A missing directory yields an empty
/// list, which keeps the engine usable without bundled strategies.
pub fn load_strategies(dir: &Path) -> Vec<Strategy> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "strategy"))
        .collect();
    files.sort();

    let mut strategies: Vec<Strategy> = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let fallback = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("strategy");
        let Some(strategy) = Strategy::from_manifest(&text, fallback) else {
            continue;
        };
        if strategies.iter().any(|existing| existing.id == strategy.id) {
            continue;
        }
        strategies.push(strategy);
    }
    strategies
}

/// Appends strategies from `fallback` that are not already in `primary`.
///
/// Ids from `primary` win, so a freshly loaded repository can override a
/// bundled preset while keeping the bundled presets that the repository does
/// not provide.
pub fn merge_strategies(primary: Vec<Strategy>, fallback: Vec<Strategy>) -> Vec<Strategy> {
    let mut merged = primary;
    for strategy in fallback {
        if !merged.iter().any(|existing| existing.id == strategy.id) {
            merged.push(strategy);
        }
    }
    merged
}

/// Resolves the directory where strategy repositories are cached.
///
/// Takes the environment values explicitly so the resolution stays testable.
pub fn resolve_strategy_cache_root(xdg_cache_home: Option<&Path>, home: Option<&Path>) -> PathBuf {
    let base = match (xdg_cache_home, home) {
        (Some(dir), _) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        (_, Some(dir)) if !dir.as_os_str().is_empty() => dir.join(".cache"),
        _ => std::env::temp_dir(),
    };
    base.join("zapret-hub").join("strategies")
}

/// Strategy repository cache root for the current user.
pub fn strategy_cache_root() -> PathBuf {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_strategy_cache_root(xdg.as_deref(), home.as_deref())
}

/// Deterministic checkout directory for a strategy repository URL.
///
/// The URL is hashed so different repositories never share a checkout and the
/// same URL always resolves to the same directory.
pub fn strategy_repo_dir(cache_root: &Path, url: &str) -> PathBuf {
    cache_root.join(format!("{:016x}", fnv1a_64(url.trim().as_bytes())))
}

/// Clones a strategy repository on first use and resets it to the remote tip
/// on later calls. Returns the checkout directory.
///
/// Only strategy files are read from the checkout; anything else in the
/// repository is left untouched. Errors are returned as short human-readable
/// sentences, with permission problems mapped by [`explain_failure`].
pub fn fetch_strategy_repo<R: CommandRunner>(
    runner: &R,
    url: &str,
    dest: &Path,
) -> Result<PathBuf, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("enter a git repository URL".to_string());
    }

    let dest_str = dest.to_string_lossy().into_owned();
    if dest.join(".git").is_dir() {
        let fetch = runner.run(
            "git",
            &["-C", dest_str.as_str(), "fetch", "--depth", "1", "origin"],
        );
        if !fetch.success {
            return Err(explain_failure(&fetch.stderr));
        }
        let reset = runner.run(
            "git",
            &["-C", dest_str.as_str(), "reset", "--hard", "FETCH_HEAD"],
        );
        if !reset.success {
            return Err(explain_failure(&reset.stderr));
        }
    } else {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let clone = runner.run("git", &["clone", "--depth", "1", url, dest_str.as_str()]);
        if !clone.success {
            return Err(explain_failure(&clone.stderr));
        }
    }

    Ok(dest.to_path_buf())
}

/// Directory inside a strategy checkout that holds `*.strategy` files.
///
/// A repository may keep the files at the root or in a `strategies/`
/// subdirectory; the subdirectory wins when it exists.
pub fn strategy_repo_search_dir(checkout: &Path) -> PathBuf {
    let nested = checkout.join("strategies");
    if nested.is_dir() {
        nested
    } else {
        checkout.to_path_buf()
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// One endpoint checked by a strategy test.
///
/// Mirrors the `targets.txt` format used by Flowseal's test script: a URL entry
/// is checked over HTTP and TLS and pinged, while a `PING:` entry is pinged
/// only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckTarget {
    /// Display name from the left-hand side of the entry.
    pub name: String,
    /// URL to request, when the entry is an HTTP target.
    pub url: Option<String>,
    /// Host to ping, when one is available.
    pub ping: Option<String>,
}

/// Parses a `targets.txt` list.
///
/// Lines use `Name = "https://host/path"` or `Name = "PING:1.2.3.4"`.
/// Comments and malformed lines are skipped. URL targets also derive a ping
/// host from the URL authority.
pub fn parse_check_targets(text: &str) -> Vec<CheckTarget> {
    let mut targets = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }

        let value = strip_quotes(value.trim());
        if let Some(host) = value.strip_prefix("PING:") {
            let host = host.trim();
            if !host.is_empty() {
                targets.push(CheckTarget {
                    name: name.to_string(),
                    url: None,
                    ping: Some(host.to_string()),
                });
            }
            continue;
        }

        if value.starts_with("http://") || value.starts_with("https://") {
            let host = value
                .split_once("://")
                .and_then(|(_, rest)| rest.split('/').next())
                .filter(|host| !host.is_empty())
                .map(str::to_string);
            targets.push(CheckTarget {
                name: name.to_string(),
                url: Some(value.to_string()),
                ping: host,
            });
        }
    }

    targets
}

/// Protocol used by one target check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckProtocol {
    /// Plain HTTP/1.1.
    Http11,
    /// TLS 1.2.
    Tls12,
    /// TLS 1.3.
    Tls13,
}

impl CheckProtocol {
    /// All protocols, in display order.
    pub const ALL: [Self; 3] = [Self::Http11, Self::Tls12, Self::Tls13];

    /// Short label used in the results table.
    pub fn label(self) -> &'static str {
        match self {
            Self::Http11 => "HTTP",
            Self::Tls12 => "TLS1.2",
            Self::Tls13 => "TLS1.3",
        }
    }

    /// Extra `curl` arguments that pin the protocol.
    pub fn curl_args(self) -> &'static [&'static str] {
        match self {
            Self::Http11 => &["--http1.1"],
            Self::Tls12 => &["--tlsv1.2", "--tls-max", "1.2"],
            Self::Tls13 => &["--tlsv1.3", "--tls-max", "1.3"],
        }
    }
}

/// Outcome of one protocol probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    /// The request completed.
    Ok,
    /// A certificate or DNS-hijack error: the strategy is not working here.
    Ssl,
    /// The local curl does not support the protocol; retry with another one.
    Unsupported,
    /// Any other failure.
    Error,
}

impl CheckStatus {
    /// Short label used in the results table.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Ssl => "SSL",
            Self::Unsupported => "UNSUP",
            Self::Error => "ERROR",
        }
    }

    /// Whether the probe completed successfully.
    pub fn is_ok(self) -> bool {
        self == Self::Ok
    }
}

/// Classifies a `curl` run the same way Flowseal's test script does.
pub fn classify_curl(outcome: &CommandOutcome) -> CheckStatus {
    let stderr = outcome.stderr.to_lowercase();
    let hijack = stderr.contains("could not resolve host")
        || stderr.contains("certificate")
        || stderr.contains("self-signed")
        || stderr.contains("self signed");
    if hijack {
        return CheckStatus::Ssl;
    }

    let unsupported = outcome.code == Some(35)
        || stderr.contains("does not support")
        || stderr.contains("not supported")
        || stderr.contains("unsupported protocol")
        || stderr.contains("unrecognized option")
        || stderr.contains("unknown option")
        || stderr.contains("unsupported option")
        || stderr.contains("unsupported feature")
        || stderr.contains("schannel");
    if unsupported {
        return CheckStatus::Unsupported;
    }

    if outcome.success {
        CheckStatus::Ok
    } else {
        CheckStatus::Error
    }
}

/// Result of one target/protocol check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetProbe {
    /// Classification of the request.
    pub status: CheckStatus,
    /// HTTP status code reported by curl, when there is one.
    pub http_code: Option<u16>,
}

/// Runs one `curl` probe for a URL target and the selected protocol.
///
/// Returns `None` for ping-only targets. The command is built from the same
/// options Flowseal's standard tests use: HEAD request, no proxy, a short
/// connect timeout and the protocol pinned on the command line.
pub fn probe_target<R: CommandRunner>(
    runner: &R,
    target: &CheckTarget,
    protocol: CheckProtocol,
    timeout_secs: u64,
) -> Option<TargetProbe> {
    let url = target.url.as_deref()?;
    let timeout = timeout_secs.max(1);
    let timeout_arg = timeout.to_string();
    let connect_arg = timeout.min(3).to_string();

    let mut args = vec![
        "-q",
        "--noproxy",
        "*",
        "-I",
        "-s",
        "-m",
        timeout_arg.as_str(),
        "--connect-timeout",
        connect_arg.as_str(),
        "-o",
        "/dev/null",
        "-w",
        "%{http_code}",
        "--show-error",
    ];
    args.extend_from_slice(protocol.curl_args());
    args.push(url);

    let outcome = runner.run("curl", &args);
    Some(TargetProbe {
        status: classify_curl(&outcome),
        http_code: parse_http_code(&outcome.stdout),
    })
}

/// Parses the `%{http_code}` value printed by curl. `000` means no response.
pub fn parse_http_code(stdout: &str) -> Option<u16> {
    stdout.trim().parse::<u16>().ok().filter(|code| *code != 0)
}

/// Whether a ping target answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PingStatus {
    /// The host answered; the round-trip time in milliseconds when reported.
    Replied(Option<f64>),
    /// No reply within the timeout.
    Timeout,
}

impl PingStatus {
    /// Short label used in the results table.
    pub fn label(self) -> String {
        match self {
            Self::Replied(Some(ms)) if ms < 10.0 => format!("{ms:.1} ms"),
            Self::Replied(Some(ms)) => format!("{ms:.0} ms"),
            Self::Replied(None) => "reply".to_string(),
            Self::Timeout => "timeout".to_string(),
        }
    }
}

/// Sends one ICMP echo request through `runner`.
pub fn probe_ping<R: CommandRunner>(runner: &R, host: &str) -> PingStatus {
    let outcome = runner.run("ping", &["-c", "1", "-W", "1", host]);
    if outcome.success {
        PingStatus::Replied(parse_ping_time(&outcome.stdout))
    } else {
        PingStatus::Timeout
    }
}

/// Extracts the round-trip time from `ping` output, in milliseconds.
pub fn parse_ping_time(stdout: &str) -> Option<f64> {
    stdout.split_whitespace().find_map(|token| {
        token
            .strip_prefix("time=")
            .map(|value| value.trim_end_matches("ms"))
            .and_then(|value| value.parse::<f64>().ok())
    })
}

/// Parses the first PID from `pgrep` output.
pub fn parse_pid(stdout: &str) -> Option<u32> {
    stdout.split_whitespace().next()?.parse().ok()
}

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

/// Persisted preferences that survive restarts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
    /// Minimize the window to the system tray instead of quitting on close.
    pub close_to_tray: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
        }
    }
}

impl AppSettings {
    /// Parses the `key = value` settings file, falling back to defaults.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() == "close_to_tray" {
                settings.close_to_tray = matches!(value.trim(), "1" | "true" | "yes" | "on");
            }
        }
        settings
    }

    /// Serializes the settings file.
    pub fn render(&self) -> String {
        format!("close_to_tray = {}\n", self.close_to_tray)
    }
}

/// Default settings file path: `$XDG_CONFIG_HOME/zapret-hub/settings`.
pub fn settings_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("settings"))
}

/// Configuration file for the Telegram MTProto proxy.
pub fn tg_proxy_config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("tg-proxy.conf"))
}

fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("zapret-hub"))
}

/// Reads settings, returning defaults when the file is missing or unreadable.
pub fn read_settings(path: &Path) -> AppSettings {
    std::fs::read_to_string(path)
        .map(|text| AppSettings::parse(&text))
        .unwrap_or_default()
}

/// Writes settings atomically.
pub fn write_settings(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, settings.render()).map_err(|err| err.to_string())?;
    std::fs::rename(&tmp, path).map_err(|err| err.to_string())
}

/// Result of trying to become the single running instance.
pub enum InstanceAcquire {
    /// This process owns the socket and may run.
    Primary(InstanceListener),
    /// Another instance is already running and was asked to show its window.
    Secondary,
}

/// A per-user Unix socket that enforces a single running instance.
pub struct InstanceListener {
    path: PathBuf,
    listener: UnixListener,
}

impl InstanceListener {
    /// Binds the default runtime socket, or wakes the running instance.
    pub fn acquire_default() -> Result<InstanceAcquire, String> {
        let path = instance_path().ok_or_else(|| "no runtime directory".to_string())?;
        Self::acquire(&path)
    }

    /// Binds `path`. A live instance is notified and reported as
    /// [`InstanceAcquire::Secondary`]; a stale socket is replaced.
    pub fn acquire(path: &Path) -> Result<InstanceAcquire, String> {
        match UnixListener::bind(path) {
            Ok(listener) => Ok(InstanceAcquire::Primary(Self {
                path: path.to_path_buf(),
                listener,
            })),
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
                if notify_instance(path) {
                    return Ok(InstanceAcquire::Secondary);
                }
                let _ = std::fs::remove_file(path);
                match UnixListener::bind(path) {
                    Ok(listener) => Ok(InstanceAcquire::Primary(Self {
                        path: path.to_path_buf(),
                        listener,
                    })),
                    Err(err) => Err(err.to_string()),
                }
            }
            Err(err) => Err(err.to_string()),
        }
    }

    /// Blocks until another process connects, then returns `true`.
    pub fn wait_for_show(&self) -> bool {
        let Ok((mut stream, _)) = self.listener.accept() else {
            return false;
        };
        let mut byte = [0u8; 1];
        let _ = stream.read(&mut byte);
        true
    }
}

impl Drop for InstanceListener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Sends a wake-up byte to the running instance.
pub fn notify_instance(path: &Path) -> bool {
    UnixStream::connect(path)
        .and_then(|mut stream| stream.write_all(b"show"))
        .is_ok()
}

/// Per-user runtime socket path.
pub fn instance_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "user".to_string());
    Some(dir.join(format!("zapret-hub-{user}.sock")))
}

/// One strategy offered in the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayStrategy {
    /// Stable preset id.
    pub id: String,
    /// Display name.
    pub name: String,
}

/// Snapshot the tray menu is built from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayState {
    /// Whether the systemd unit is active.
    pub service_active: bool,
    /// Matched preset id, or `None` for a custom configuration.
    pub active_strategy: Option<String>,
    /// Presets available for switching.
    pub strategies: Vec<TrayStrategy>,
    /// Bumped whenever a visible field changes.
    pub revision: u32,
}

impl TrayState {
    /// Applies a new snapshot, bumping the revision when it differs.
    pub fn update(
        &mut self,
        service_active: bool,
        active_strategy: Option<String>,
        strategies: Vec<TrayStrategy>,
    ) -> bool {
        let changed = self.service_active != service_active
            || self.active_strategy != active_strategy
            || self.strategies != strategies;
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
        self.service_active = service_active;
        self.active_strategy = active_strategy;
        self.strategies = strategies;
        changed
    }
}

/// Action triggered from the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// Bring the main window back.
    Open,
    /// Start or stop the systemd unit.
    ToggleService,
    /// Restart the systemd unit.
    RestartService,
    /// Install a preset by id.
    ApplyStrategy(String),
    /// Exit the app.
    Quit,
}

/// Visual kind of a tray menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMenuKind {
    /// Plain clickable entry.
    Standard,
    /// Horizontal rule.
    Separator,
    /// Entry with nested children.
    Submenu,
    /// Radio entry with a check state.
    Radio {
        /// Whether the entry is selected.
        checked: bool,
    },
}

/// One entry in the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuItem {
    /// Stable id used by the DBusMenu protocol.
    pub id: i32,
    /// Visible label (empty for separators).
    pub label: String,
    /// Whether the entry can be clicked.
    pub enabled: bool,
    /// Visual kind.
    pub kind: TrayMenuKind,
    /// Action sent to the app when clicked.
    pub action: Option<TrayAction>,
    /// Nested entries.
    pub children: Vec<TrayMenuItem>,
}

fn tray_item(
    id: i32,
    label: &str,
    enabled: bool,
    kind: TrayMenuKind,
    action: Option<TrayAction>,
) -> TrayMenuItem {
    TrayMenuItem {
        id,
        label: label.to_string(),
        enabled,
        kind,
        action,
        children: Vec::new(),
    }
}

fn tray_separator(id: i32) -> TrayMenuItem {
    tray_item(id, "", false, TrayMenuKind::Separator, None)
}

/// Builds the tray menu with stable ids for the current state.
pub fn build_tray_menu(state: &TrayState) -> TrayMenuItem {
    let mut strategies = Vec::with_capacity(state.strategies.len());
    for (index, strategy) in state.strategies.iter().enumerate() {
        let checked = state.active_strategy.as_deref() == Some(strategy.id.as_str());
        strategies.push(tray_item(
            100 + index as i32,
            &strategy.name,
            true,
            TrayMenuKind::Radio { checked },
            Some(TrayAction::ApplyStrategy(strategy.id.clone())),
        ));
    }
    if strategies.is_empty() {
        strategies.push(tray_item(
            99,
            "No presets",
            false,
            TrayMenuKind::Standard,
            None,
        ));
    }

    let mut strategies_menu = tray_item(20, "Strategies", true, TrayMenuKind::Submenu, None);
    strategies_menu.children = strategies;

    TrayMenuItem {
        id: 0,
        label: String::new(),
        enabled: true,
        kind: TrayMenuKind::Submenu,
        action: None,
        children: vec![
            tray_item(
                1,
                "Open zapret-hub",
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::Open),
            ),
            tray_separator(2),
            tray_item(
                10,
                if state.service_active {
                    "zapret2: active"
                } else {
                    "zapret2: inactive"
                },
                false,
                TrayMenuKind::Standard,
                None,
            ),
            tray_item(
                11,
                if state.service_active {
                    "Stop zapret2"
                } else {
                    "Start zapret2"
                },
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::ToggleService),
            ),
            tray_item(
                12,
                "Restart zapret2",
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::RestartService),
            ),
            tray_separator(13),
            strategies_menu,
            tray_separator(900),
            tray_item(
                901,
                "Quit zapret-hub",
                true,
                TrayMenuKind::Standard,
                Some(TrayAction::Quit),
            ),
        ],
    }
}

/// Finds a menu entry by id, including nested children.
pub fn find_tray_item(root: &TrayMenuItem, id: i32) -> Option<&TrayMenuItem> {
    if root.id == id {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| find_tray_item(child, id))
}

/// Returns the action bound to a menu id, if any.
pub fn tray_action_for(root: &TrayMenuItem, id: i32) -> Option<TrayAction> {
    find_tray_item(root, id).and_then(|item| item.action.clone())
}

/// Size of the generated tray icon in pixels.
pub const TRAY_ICON_SIZE: u32 = 24;

/// Generates a 24x24 ARGB32 power-symbol icon.
///
/// The bytes are in network byte order (`A, R, G, B`), which is what the
/// StatusNotifierItem `IconPixmap` property expects.
pub fn tray_icon_argb() -> Vec<u8> {
    let size = TRAY_ICON_SIZE;
    let mut data = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let radius = (dx * dx + dy * dy).sqrt();
            let ring = (8.5..=10.5).contains(&radius) && !(dx.abs() < 2.0 && dy < -2.0);
            let stem = dx.abs() <= 1.3 && (-1.0..=5.5).contains(&dy);
            let (a, r, g, b) = if ring || stem {
                (255u8, 34u8, 197u8, 94u8)
            } else if radius <= 11.0 {
                (255u8, 15u8, 23u8, 42u8)
            } else {
                (0u8, 0u8, 0u8, 0u8)
            };
            let offset = ((y * size + x) * 4) as usize;
            data[offset] = a;
            data[offset + 1] = r;
            data[offset + 2] = g;
            data[offset + 3] = b;
        }
    }
    data
}

/// Extracts the workspace name from `hyprctl -j activeworkspace` output.
pub fn parse_hypr_workspace_name(json: &str) -> Option<String> {
    const KEY: &str = "\"name\"";
    let start = json.find(KEY)? + KEY.len();
    let rest = json[start..].trim_start().strip_prefix(':')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Configuration for the bundled Telegram MTProto WebSocket proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TgProxyConfig {
    /// Listen host.
    pub host: String,
    /// Listen port.
    pub port: u16,
    /// MTProto proxy secret (32 hex characters).
    pub secret: String,
    /// Optional Fake TLS SNI domain (enables the `ee` link).
    pub fake_tls_domain: String,
}

impl Default for TgProxyConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 1443,
            secret: String::new(),
            fake_tls_domain: String::new(),
        }
    }
}

impl TgProxyConfig {
    /// Parses the `key = value` configuration file.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "host" => config.host = value.to_string(),
                "port" => {
                    if let Ok(port) = value.parse() {
                        config.port = port;
                    }
                }
                "secret" => config.secret = value.to_string(),
                "fake_tls_domain" => config.fake_tls_domain = value.to_string(),
                _ => {}
            }
        }
        config
    }

    /// Serializes the configuration file.
    pub fn render(&self) -> String {
        format!(
            "host = {}\nport = {}\nsecret = {}\nfake_tls_domain = {}\n",
            self.host, self.port, self.secret, self.fake_tls_domain
        )
    }

    /// Checks the values that are easy to get wrong in the UI.
    pub fn validate(&self) -> Result<(), String> {
        if self.host.trim().is_empty() {
            return Err("host must not be empty".to_string());
        }
        if self.port == 0 {
            return Err("port must be 1..65535".to_string());
        }
        if self.secret.len() != 32 || !self.secret.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err("secret must be 32 hex characters".to_string());
        }
        Ok(())
    }
}

/// Reads the Telegram proxy configuration, fixing a missing or invalid secret.
pub fn load_tg_proxy_config(path: &Path) -> TgProxyConfig {
    let mut config = std::fs::read_to_string(path)
        .map(|text| TgProxyConfig::parse(&text))
        .unwrap_or_default();
    let mut changed = false;
    if config.validate().is_err() {
        if config.host.trim().is_empty() {
            config.host = "127.0.0.1".to_string();
            changed = true;
        }
        if config.port == 0 {
            config.port = 1443;
            changed = true;
        }
        if config.secret.len() != 32 || !config.secret.chars().all(|ch| ch.is_ascii_hexdigit()) {
            config.secret = random_secret();
            changed = true;
        }
    }
    if changed {
        let _ = write_tg_proxy_config(path, &config);
    }
    config
}

/// Writes the Telegram proxy configuration atomically.
pub fn write_tg_proxy_config(path: &Path, config: &TgProxyConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, config.render()).map_err(|err| err.to_string())?;
    std::fs::rename(&tmp, path).map_err(|err| err.to_string())
}

/// Generates a 32-character hex MTProto secret.
pub fn random_secret() -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0u8; 16];
    let mut filled = false;
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        filled = file.read_exact(&mut bytes).is_ok();
    }
    if !filled {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0)
            ^ u64::from(std::process::id());
        let mut state = seed | 1;
        for byte in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = state as u8;
        }
    }
    let mut secret = String::with_capacity(32);
    for byte in bytes {
        secret.push(HEX[(byte >> 4) as usize] as char);
        secret.push(HEX[(byte & 0x0f) as usize] as char);
    }
    secret
}

/// Command-line arguments for `python -m proxy.tg_ws_proxy`.
pub fn tg_proxy_args(config: &TgProxyConfig) -> Vec<String> {
    let mut args = vec![
        "-m".to_string(),
        "proxy.tg_ws_proxy".to_string(),
        "--host".to_string(),
        config.host.clone(),
        "--port".to_string(),
        config.port.to_string(),
        "--secret".to_string(),
        config.secret.clone(),
    ];
    let domain = config.fake_tls_domain.trim();
    if !domain.is_empty() {
        args.push("--fake-tls-domain".to_string());
        args.push(domain.to_string());
    }
    args
}

/// `tg://proxy` link that Telegram Desktop can import.
pub fn tg_proxy_link(config: &TgProxyConfig) -> String {
    let host = match config.host.trim() {
        "" | "0.0.0.0" => "127.0.0.1",
        host => host,
    };
    let domain = config.fake_tls_domain.trim();
    let secret = if domain.is_empty() {
        format!("dd{}", config.secret)
    } else {
        let domain_hex: String = domain
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("ee{}{}", config.secret, domain_hex)
    };
    format!(
        "tg://proxy?server={host}&port={}&secret={secret}",
        config.port
    )
}

/// Directory of the vendored `tg-ws-proxy` package.
pub fn tg_proxy_bundle(engine: &Engine) -> PathBuf {
    if let Some(dir) = std::env::var_os("ZAPRET_HUB_TG_PROXY_DIR") {
        return PathBuf::from(dir);
    }
    engine
        .root
        .parent()
        .unwrap_or_else(|| Path::new("/opt"))
        .join("tg-ws-proxy")
}

/// Persistent Python environment for the Telegram proxy.
pub fn tg_proxy_venv() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
        })?;
    Some(base.join("zapret-hub").join("tg-ws-proxy").join("venv"))
}

/// Python executable inside the proxy environment.
pub fn tg_proxy_python(venv: &Path) -> PathBuf {
    venv.join("bin").join("python")
}

/// Whether the vendored package and its Python environment are present.
pub fn tg_proxy_ready(bundle: &Path, venv: &Path) -> bool {
    bundle.join("proxy").join("tg_ws_proxy.py").is_file() && tg_proxy_python(venv).is_file()
}

/// Commands that create the environment and install the proxy requirements.
pub fn tg_proxy_setup_commands(venv: &Path, bundle: &Path, use_uv: bool) -> Vec<Vec<String>> {
    let requirements = bundle
        .join("requirements.txt")
        .to_string_lossy()
        .into_owned();
    let venv_path = venv.to_string_lossy().into_owned();
    let python = tg_proxy_python(venv).to_string_lossy().into_owned();
    if use_uv {
        vec![
            vec![
                "uv".to_string(),
                "venv".to_string(),
                "--quiet".to_string(),
                venv_path,
            ],
            vec![
                "uv".to_string(),
                "pip".to_string(),
                "install".to_string(),
                "--quiet".to_string(),
                "--python".to_string(),
                python,
                "-r".to_string(),
                requirements,
            ],
        ]
    } else {
        vec![
            vec![
                "python3".to_string(),
                "-m".to_string(),
                "venv".to_string(),
                venv_path,
            ],
            vec![
                python,
                "-m".to_string(),
                "pip".to_string(),
                "install".to_string(),
                "--quiet".to_string(),
                "-r".to_string(),
                requirements,
            ],
        ]
    }
}

/// Bounded, thread-safe-friendly log buffer for the proxy output.
#[derive(Clone, Debug)]
pub struct LogBuffer {
    lines: VecDeque<String>,
    capacity: usize,
}

impl LogBuffer {
    /// Creates a buffer that keeps at most `capacity` lines.
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// Appends one line, dropping the oldest when full.
    pub fn push(&mut self, line: impl Into<String>) {
        if self.lines.len() == self.capacity {
            self.lines.pop_front();
        }
        self.lines.push_back(line.into());
    }

    /// Removes all lines.
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Number of stored lines.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether no lines are stored.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Stored lines in order.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }

    /// Joined contents for a monospace label.
    pub fn joined(&self) -> String {
        self.lines.iter().cloned().collect::<Vec<_>>().join("\n")
    }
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
    use std::cell::RefCell;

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
    fn tab_starts_on_engine_settings() {
        assert_eq!(Tab::default(), Tab::Engine);
    }

    #[test]
    fn tab_lists_all_sections_in_order() {
        assert_eq!(
            Tab::ALL,
            [
                Tab::Engine,
                Tab::Strategies,
                Tab::Hosts,
                Tab::Telegram,
                Tab::Settings
            ]
        );
    }

    #[test]
    fn tab_labels_ids_and_descriptions_are_stable() {
        assert_eq!(Tab::Engine.label(), "Engine settings");
        assert_eq!(Tab::Strategies.label(), "Strategies");
        assert_eq!(Tab::Hosts.label(), "Hosts");
        assert_eq!(Tab::Telegram.label(), "Telegram");
        assert_eq!(Tab::Settings.label(), "Settings");
        assert_eq!(Tab::Engine.id(), "tab-engine");
        assert_eq!(Tab::Strategies.id(), "tab-strategies");
        assert_eq!(Tab::Hosts.id(), "tab-hosts");
        assert_eq!(Tab::Telegram.id(), "tab-telegram");
        assert_eq!(Tab::Settings.id(), "tab-settings");
        assert_eq!(
            Tab::Engine.description(),
            "Traffic, service control and the loaded engine"
        );
        assert_eq!(
            Tab::Strategies.description(),
            "Presets, target checks and remote strategy sources"
        );
        assert_eq!(
            Tab::Hosts.description(),
            "Host and IP lists used by the strategy presets"
        );
        assert_eq!(
            Tab::Telegram.description(),
            "MTProto WebSocket proxy for Telegram Desktop"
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
    fn bundle_roots_include_the_workspace_engines_directory() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let workspace = manifest.parent().and_then(Path::parent).unwrap();
        let expected = workspace.join("engines");

        assert!(
            Engine::bundle_roots()
                .iter()
                .any(|root| root.as_path() == expected.as_path())
        );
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
            root: PathBuf::from("/opt/custom"),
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

    /// Test double that records commands and returns a fixed outcome.
    #[derive(Default)]
    struct RecordingRunner {
        calls: RefCell<Vec<(String, Vec<String>)>>,
        outcome: CommandOutcome,
    }

    impl CommandRunner for RecordingRunner {
        fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
            Some(String::new())
        }

        fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
            self.calls.borrow_mut().push((
                program.to_string(),
                args.iter().map(|arg| arg.to_string()).collect(),
            ));
            self.outcome.clone()
        }
    }

    fn successful_runner() -> RecordingRunner {
        RecordingRunner {
            outcome: CommandOutcome {
                success: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn failing_runner(stderr: &str) -> RecordingRunner {
        RecordingRunner {
            outcome: CommandOutcome {
                success: false,
                stderr: stderr.to_string(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn custom_engine() -> Engine {
        Engine::from_manifest(
            "id = custom\nservice = custom-service\nprocess = customd\nbinary = bin/customd\n",
            Path::new("/bundle/engines/custom"),
        )
        .unwrap()
    }

    fn strategy(id: &str) -> Strategy {
        Strategy {
            id: id.to_string(),
            name: id.to_string(),
            description: String::new(),
            args: format!("--filter-tcp=443 --lua-desync=fake --new --id={id}"),
        }
    }

    #[test]
    fn service_actions_have_stable_verbs_and_labels() {
        assert_eq!(
            ServiceAction::ALL.map(ServiceAction::verb),
            ["start", "stop", "restart"]
        );
        assert_eq!(
            ServiceAction::ALL.map(ServiceAction::past_tense),
            ["Started", "Stopped", "Restarted"]
        );
        assert_eq!(ServiceAction::Start.label(), "Start");
        assert_eq!(ServiceAction::Stop.id(), "service-stop");
        assert_eq!(ServiceAction::Restart.id(), "service-restart");
    }

    #[test]
    fn control_service_runs_systemctl_on_the_engine_unit() {
        let runner = successful_runner();
        let outcome = control_service(&runner, &Engine::default(), ServiceAction::Restart);

        assert!(outcome.success);
        assert_eq!(outcome.service, "zapret2");
        assert_eq!(outcome.summary(), "Restarted zapret2");
        assert_eq!(
            runner.calls.borrow().as_slice(),
            &[(
                "systemctl".to_string(),
                vec!["restart".to_string(), "zapret2".to_string()],
            )]
        );
    }

    #[test]
    fn control_service_uses_the_selected_engine_unit() {
        let runner = successful_runner();
        let outcome = control_service(&runner, &custom_engine(), ServiceAction::Start);

        assert_eq!(outcome.service, "custom-service");
        assert_eq!(outcome.summary(), "Started custom-service");
        assert_eq!(
            runner.calls.borrow().as_slice(),
            &[(
                "systemctl".to_string(),
                vec!["start".to_string(), "custom-service".to_string()],
            )]
        );
    }

    #[test]
    fn control_service_reports_failures_with_a_hint() {
        let runner = failing_runner("Failed to stop zapret2: Access denied\n");
        let outcome = control_service(&runner, &Engine::default(), ServiceAction::Stop);

        assert!(!outcome.success);
        assert_eq!(
            outcome.summary(),
            "Cannot stop zapret2: permission denied — authenticate with polkit"
        );
    }

    #[test]
    fn privileged_control_uses_sudo_then_pkexec() {
        let runner = successful_runner();
        let outcome = control_service_privileged(&runner, &Engine::default(), ServiceAction::Stop);
        assert!(outcome.success);
        assert_eq!(
            runner.calls.borrow().as_slice(),
            &[(
                "sudo".to_string(),
                vec![
                    "-n".to_string(),
                    "systemctl".to_string(),
                    "stop".to_string(),
                    "zapret2".to_string(),
                ],
            )]
        );

        struct SudoFallbackRunner {
            calls: RefCell<Vec<(String, Vec<String>)>>,
        }
        impl CommandRunner for SudoFallbackRunner {
            fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
                Some(String::new())
            }

            fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
                self.calls.borrow_mut().push((
                    program.to_string(),
                    args.iter().map(|arg| arg.to_string()).collect(),
                ));
                if program == "sudo" {
                    CommandOutcome {
                        success: false,
                        stderr: "a password is required".to_string(),
                        ..Default::default()
                    }
                } else {
                    CommandOutcome {
                        success: true,
                        ..Default::default()
                    }
                }
            }
        }

        let fallback = SudoFallbackRunner {
            calls: RefCell::new(Vec::new()),
        };
        let outcome =
            control_service_privileged(&fallback, &Engine::default(), ServiceAction::Restart);
        assert!(outcome.success);
        let calls = fallback.calls.borrow();
        assert_eq!(calls[0].0, "sudo");
        assert_eq!(
            calls[1],
            (
                "pkexec".to_string(),
                vec![
                    "systemctl".to_string(),
                    "restart".to_string(),
                    "zapret2".to_string(),
                ],
            )
        );
    }

    #[test]
    fn explain_failure_maps_permission_and_empty_errors() {
        assert_eq!(
            explain_failure("Interactive authentication required"),
            "permission denied — authenticate with polkit"
        );
        assert_eq!(
            explain_failure(""),
            "the command failed without an error message"
        );
        assert_eq!(explain_failure("Unit not found"), "Unit not found");
    }

    #[test]
    fn default_run_reports_success_from_stdout() {
        let present = |_: &str, _: &[&str]| Some("ok".to_string());
        let absent = |_: &str, _: &[&str]| None;

        assert!(present.run("tool", &[]).success);
        assert!(!absent.run("tool", &[]).success);
    }

    #[test]
    fn strategy_manifest_parses_fields_with_equals_in_args() {
        let parsed = Strategy::from_manifest(
            "# bundled\nid = tls\nname = TLS only\ndescription = Handles TLS\nargs = --filter-tcp=443 --filter-l7=tls --new\n",
            "fallback",
        )
        .unwrap();

        assert_eq!(parsed.id, "tls");
        assert_eq!(parsed.name, "TLS only");
        assert_eq!(parsed.description, "Handles TLS");
        assert_eq!(parsed.args, "--filter-tcp=443 --filter-l7=tls --new");
    }

    #[test]
    fn strategy_manifest_defaults_and_requires_args() {
        let parsed = Strategy::from_manifest("args = --new\n", "bundled").unwrap();
        assert_eq!(parsed.id, "bundled");
        assert_eq!(parsed.name, "bundled");
        assert_eq!(parsed.description, "");

        assert!(Strategy::from_manifest("id = noargs\n", "x").is_none());
        assert!(Strategy::from_manifest("args = \n", "x").is_none());
        assert!(Strategy::from_manifest("", "").is_none());
    }

    #[test]
    fn strategy_args_preview_truncates() {
        let preset = Strategy {
            id: "x".into(),
            name: "X".into(),
            description: String::new(),
            args: "abcdef".into(),
        };

        assert_eq!(preset.args_preview(6), "abcdef");
        assert_eq!(preset.args_preview(20), "abcdef");
        assert_eq!(preset.args_preview(3), "abc…");
    }

    #[test]
    fn load_strategies_reads_sorted_files_and_skips_invalid_ones() {
        let dir =
            std::env::temp_dir().join(format!("zapret-hub-strategies-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b.strategy"), "args = --new\n").unwrap();
        std::fs::write(
            dir.join("a.strategy"),
            "id = alpha\nname = Alpha\nargs = --filter-tcp=80 --new\n",
        )
        .unwrap();
        std::fs::write(dir.join("broken.strategy"), "id = broken\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored\n").unwrap();

        let strategies = load_strategies(&dir);
        let ids: Vec<&str> = strategies.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["alpha", "b"]);
        assert_eq!(strategies[0].name, "Alpha");

        assert!(load_strategies(&dir.join("missing")).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_strategies_prefers_primary_and_keeps_unique_fallbacks() {
        let merged = merge_strategies(
            vec![strategy("tls"), strategy("remote")],
            vec![strategy("tls"), strategy("bundled")],
        );
        let ids: Vec<&str> = merged.iter().map(|item| item.id.as_str()).collect();

        assert_eq!(ids, vec!["tls", "remote", "bundled"]);
    }

    #[test]
    fn strategy_cache_root_prefers_xdg_then_home() {
        assert_eq!(
            resolve_strategy_cache_root(Some(Path::new("/xdg")), Some(Path::new("/home/u"))),
            Path::new("/xdg/zapret-hub/strategies")
        );
        assert_eq!(
            resolve_strategy_cache_root(None, Some(Path::new("/home/u"))),
            Path::new("/home/u/.cache/zapret-hub/strategies")
        );

        let fallback = resolve_strategy_cache_root(Some(Path::new("")), None);
        assert!(fallback.ends_with("zapret-hub/strategies"));
    }

    #[test]
    fn strategy_repo_dir_is_deterministic_and_url_specific() {
        let root = Path::new("/cache");
        let first = strategy_repo_dir(root, "https://example.com/a.git");

        assert_eq!(
            first,
            strategy_repo_dir(root, " https://example.com/a.git ")
        );
        assert_ne!(first, strategy_repo_dir(root, "https://example.com/b.git"));
        assert_eq!(first.parent(), Some(root));
    }

    #[test]
    fn fetch_strategy_repo_clones_into_a_new_checkout() {
        let runner = successful_runner();
        let dest =
            std::env::temp_dir().join(format!("zapret-hub-clone-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);

        let checkout = fetch_strategy_repo(&runner, "https://example.com/s.git", &dest).unwrap();
        assert_eq!(checkout, dest);
        assert_eq!(
            runner.calls.borrow().as_slice(),
            &[(
                "git".to_string(),
                vec![
                    "clone".to_string(),
                    "--depth".to_string(),
                    "1".to_string(),
                    "https://example.com/s.git".to_string(),
                    dest.to_string_lossy().into_owned(),
                ],
            )]
        );

        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn fetch_strategy_repo_updates_an_existing_checkout() {
        let dest =
            std::env::temp_dir().join(format!("zapret-hub-fetch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(dest.join(".git")).unwrap();

        let runner = successful_runner();
        fetch_strategy_repo(&runner, "https://example.com/s.git", &dest).unwrap();

        let calls = runner.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1[0], "-C");
        assert_eq!(calls[0].1[2], "fetch");
        assert_eq!(calls[1].1[2], "reset");
        drop(calls);

        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn fetch_strategy_repo_rejects_empty_url_and_reports_git_errors() {
        let runner = successful_runner();
        assert_eq!(
            fetch_strategy_repo(&runner, "  ", Path::new("/tmp/checkout")).unwrap_err(),
            "enter a git repository URL"
        );
        assert!(runner.calls.borrow().is_empty());

        let failing = failing_runner("fatal: repository not found");
        let dest =
            std::env::temp_dir().join(format!("zapret-hub-fail-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        assert_eq!(
            fetch_strategy_repo(&failing, "https://example.com/missing.git", &dest).unwrap_err(),
            "fatal: repository not found"
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn strategy_repo_search_dir_prefers_nested_strategies_directory() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        assert_eq!(strategy_repo_search_dir(&root), root);

        std::fs::create_dir_all(root.join("strategies")).unwrap();
        assert_eq!(strategy_repo_search_dir(&root), root.join("strategies"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn strategy_manifest_joins_backslash_continuations() {
        let parsed = Strategy::from_manifest(
            "id = wrapped\nargs = --filter-tcp=80 \\\n    --lua-desync=fake --new\n",
            "x",
        )
        .unwrap();

        assert_eq!(parsed.args, "--filter-tcp=80 --lua-desync=fake --new");
    }

    #[test]
    fn strategy_expand_args_replaces_engine_placeholders() {
        let engine = custom_engine();
        let args = "--lua-init=@<LUA>/blobs.lua --hostlist=<LISTS>/g.txt --blob=<BIN>/x.bin --x=<ENGINE> <HOSTLIST> <HOSTLIST_NOAUTO>";
        let expanded = "--lua-init=@/bundle/engines/custom/lua/blobs.lua --hostlist=/bundle/engines/custom/lists/g.txt --blob=/bundle/engines/custom/bin/x.bin --x=/bundle/engines/custom --hostlist=/bundle/engines/custom/lists/list-general.txt --hostlist=/bundle/engines/custom/lists/list-general.txt";

        assert_eq!(expand_strategy_args(args, &engine), expanded);

        let strategy = Strategy {
            id: "x".into(),
            name: "X".into(),
            description: String::new(),
            args: args.into(),
        };
        assert_eq!(strategy.expand_args(&engine), expanded);
    }

    #[test]
    fn engine_exposes_strategy_and_check_dirs() {
        let engine = Engine::default();
        assert_eq!(engine.strategy_dir(), Path::new("/opt/zapret2/strategies"));
        assert_eq!(engine.check_dir(), Path::new("/opt/zapret2/check"));
    }

    #[test]
    fn parse_check_targets_reads_urls_pings_and_comments() {
        let text = "# targets\n\
            Discord = \"https://discord.com/app\"\n\
            DNS = \"PING:1.1.1.1\"\n\
            Bad =\n\
            NotUrl = \"ftp://example.com\"\n";
        let targets = parse_check_targets(text);

        assert_eq!(
            targets,
            vec![
                CheckTarget {
                    name: "Discord".into(),
                    url: Some("https://discord.com/app".into()),
                    ping: Some("discord.com".into()),
                },
                CheckTarget {
                    name: "DNS".into(),
                    url: None,
                    ping: Some("1.1.1.1".into()),
                },
            ]
        );
        assert!(parse_check_targets("").is_empty());
    }

    #[test]
    fn check_protocols_have_stable_labels_and_curl_args() {
        assert_eq!(
            CheckProtocol::ALL.map(CheckProtocol::label),
            ["HTTP", "TLS1.2", "TLS1.3"]
        );
        assert_eq!(
            CheckProtocol::Http11.curl_args().to_vec(),
            vec!["--http1.1"]
        );
        assert_eq!(
            CheckProtocol::Tls12.curl_args().to_vec(),
            vec!["--tlsv1.2", "--tls-max", "1.2"]
        );
    }

    #[test]
    fn classify_curl_matches_flowseal_states() {
        let outcome = |success: bool, code: Option<i32>, stderr: &str| CommandOutcome {
            success,
            code,
            stderr: stderr.to_string(),
            ..Default::default()
        };

        assert_eq!(classify_curl(&outcome(true, Some(0), "")), CheckStatus::Ok);
        assert_eq!(
            classify_curl(&outcome(
                false,
                Some(60),
                "SSL certificate problem: self-signed certificate"
            )),
            CheckStatus::Ssl
        );
        assert_eq!(
            classify_curl(&outcome(false, Some(6), "Could not resolve host: x")),
            CheckStatus::Ssl
        );
        assert_eq!(
            classify_curl(&outcome(false, Some(35), "SSL_connect failed")),
            CheckStatus::Unsupported
        );
        assert_eq!(
            classify_curl(&outcome(false, Some(1), "Unsupported protocol")),
            CheckStatus::Unsupported
        );
        assert_eq!(
            classify_curl(&outcome(false, Some(28), "Operation timed out")),
            CheckStatus::Error
        );
    }

    #[test]
    fn probe_target_builds_the_curl_command() {
        let runner = successful_runner();
        let target = CheckTarget {
            name: "X".into(),
            url: Some("https://example.com/".into()),
            ping: Some("example.com".into()),
        };

        let probe = probe_target(&runner, &target, CheckProtocol::Tls13, 5).unwrap();
        assert_eq!(probe.status, CheckStatus::Ok);
        assert_eq!(probe.http_code, None);

        let calls = runner.calls.borrow();
        let (program, args) = &calls[0];
        assert_eq!(program, "curl");
        for expected in ["-q", "--noproxy", "-I", "-m", "5", "--tlsv1.3", "1.3"] {
            assert!(args.iter().any(|arg| arg == expected), "missing {expected}");
        }
        assert_eq!(args.last().unwrap(), "https://example.com/");
    }

    #[test]
    fn probe_target_ignores_ping_only_targets() {
        let runner = successful_runner();
        let target = CheckTarget {
            name: "DNS".into(),
            url: None,
            ping: Some("1.1.1.1".into()),
        };

        assert!(probe_target(&runner, &target, CheckProtocol::Http11, 3).is_none());
        assert!(runner.calls.borrow().is_empty());
    }

    #[test]
    fn parse_http_code_ignores_zero_and_garbage() {
        assert_eq!(parse_http_code("200\n"), Some(200));
        assert_eq!(parse_http_code(" 404 "), Some(404));
        assert_eq!(parse_http_code("000"), None);
        assert_eq!(parse_http_code(""), None);
        assert_eq!(parse_http_code("oops"), None);
    }

    #[test]
    fn parse_ping_time_extracts_milliseconds() {
        assert_eq!(
            parse_ping_time("64 bytes from 1.1.1.1: time=12.3 ms"),
            Some(12.3)
        );
        assert_eq!(parse_ping_time("time=0.123ms"), Some(0.123));
        assert_eq!(parse_ping_time("no timing here"), None);
    }

    #[test]
    fn probe_ping_reports_reply_or_timeout() {
        let replied = |_: &str, _: &[&str]| Some("time=9.5 ms\n".to_string());
        assert_eq!(
            probe_ping(&replied, "1.1.1.1"),
            PingStatus::Replied(Some(9.5))
        );

        let timeout = |_: &str, _: &[&str]| None;
        assert_eq!(probe_ping(&timeout, "1.1.1.1"), PingStatus::Timeout);
    }

    #[test]
    fn ping_status_labels_round_to_milliseconds() {
        assert_eq!(PingStatus::Replied(Some(12.3)).label(), "12 ms");
        assert_eq!(PingStatus::Replied(Some(0.4)).label(), "0.4 ms");
        assert_eq!(PingStatus::Replied(None).label(), "reply");
        assert_eq!(PingStatus::Timeout.label(), "timeout");
    }

    #[test]
    fn check_timeout_is_five_seconds() {
        assert_eq!(CHECK_TIMEOUT_SECS, 5);
    }

    #[test]
    fn parse_nfqws2_opt_reads_quoted_multiline_values() {
        let text = "X=1\nNFQWS2_OPT=\"\n--filter-tcp=80 --new\n--filter-tcp=443\n\"\nMODE=1\n";
        assert_eq!(
            parse_nfqws2_opt(text).unwrap(),
            "\n--filter-tcp=80 --new\n--filter-tcp=443\n"
        );
        assert_eq!(parse_nfqws2_opt("NFQWS2_OPT='a b'").unwrap(), "a b");
        assert_eq!(
            parse_nfqws2_opt("NFQWS2_OPT=plain text\n").unwrap(),
            "plain text"
        );
        assert!(parse_nfqws2_opt("nothing here").is_none());
    }

    #[test]
    fn active_strategy_matches_preset_or_reports_custom() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-active-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let config = root.join("config");
        let engine =
            Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root)
                .unwrap();
        let strategies = vec![Strategy {
            id: "default".into(),
            name: "Default".into(),
            description: String::new(),
            args: "--filter-tcp=80 --new --filter-tcp=443".into(),
        }];

        std::fs::write(
            &config,
            "NFQWS2_OPT=\"\n--filter-tcp=80 --new --filter-tcp=443\n\"\n",
        )
        .unwrap();
        let active = read_active_strategy(&engine, &strategies).unwrap();
        assert_eq!(active.matched.as_deref(), Some("default"));
        assert_eq!(active.name, "Default");
        assert_eq!(active.profiles, 2);
        assert_eq!(active.label(), "Default");

        std::fs::write(&config, "NFQWS2_OPT=\"\n--filter-tcp=8080\n\"\n").unwrap();
        let custom = read_active_strategy(&engine, &strategies).unwrap();
        assert_eq!(custom.matched, None);
        assert_eq!(custom.label(), "custom · 1 profiles");

        std::fs::remove_file(&config).unwrap();
        assert!(read_active_strategy(&engine, &strategies).is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_sandbox_output_reads_probes_and_failures() {
        let text = "probe\tid\tDiscordMain\tHTTP\tOK\n\
            probe\tid\tDiscordMain\tTLS1.2\tSSL\n\
            probe\tid\tDiscordMain\tTLS1.3\tUNSUP\n\
            failed\tbad\tunrecognized option\n\
            garbage\n";
        let lines = parse_sandbox_output(text);

        assert_eq!(lines.len(), 4);
        assert_eq!(
            lines[0],
            SandboxLine::Probe(SandboxProbe {
                strategy_id: "id".into(),
                target: "DiscordMain".into(),
                protocol: CheckProtocol::Http11,
                status: CheckStatus::Ok,
            })
        );
        assert_eq!(
            lines[1],
            SandboxLine::Probe(SandboxProbe {
                strategy_id: "id".into(),
                target: "DiscordMain".into(),
                protocol: CheckProtocol::Tls12,
                status: CheckStatus::Ssl,
            })
        );
        assert_eq!(
            lines[3],
            SandboxLine::StrategyFailed {
                strategy_id: "bad".into(),
                message: "unrecognized option".into(),
            }
        );
    }

    #[test]
    fn prepare_sandbox_copies_engine_and_writes_inputs() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-sandbox-test-{}", std::process::id()));
        let work = root.join("work");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("lua")).unwrap();
        std::fs::create_dir_all(root.join("lists")).unwrap();
        std::fs::write(root.join("bin/tool"), "#!/bin/sh\n").unwrap();
        std::fs::write(root.join("lua/x.lua"), "-- lua\n").unwrap();
        std::fs::write(root.join("lists/a.txt"), "example.com\n").unwrap();
        std::fs::set_permissions(
            root.join("bin/tool"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();

        let engine = Engine::from_manifest(
            "id = t\nservice = t\nprocess = t\nbinary = bin/tool\n",
            &root,
        )
        .unwrap();
        let targets = vec![
            CheckTarget {
                name: "Site".into(),
                url: Some("https://example.com".into()),
                ping: Some("example.com".into()),
            },
            CheckTarget {
                name: "Ping only".into(),
                url: None,
                ping: Some("1.1.1.1".into()),
            },
        ];
        let strategies = vec![
            Strategy {
                id: "ok".into(),
                name: "OK".into(),
                description: String::new(),
                args: "--lua-init=@<LUA>/x.lua --hostlist=<LISTS>/a.txt --name=\"Domain Quic\""
                    .into(),
            },
            Strategy {
                id: "../evil".into(),
                name: "Evil".into(),
                description: String::new(),
                args: "--new".into(),
            },
        ];

        std::fs::create_dir_all(&work).unwrap();
        let inputs = prepare_sandbox(&engine, &strategies, &targets, &work).unwrap();

        assert_eq!(inputs.strategy_ids, vec!["ok"]);
        assert!(inputs.engine.binary.ends_with("engine/bin/tool"));
        assert!(inputs.engine.binary.exists());
        let mode = std::fs::metadata(&inputs.engine.binary)
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0);

        let targets_text = std::fs::read_to_string(work.join("targets.tsv")).unwrap();
        assert_eq!(targets_text, "Site\thttps://example.com\n");
        assert_eq!(
            std::fs::read_to_string(work.join("order.txt")).unwrap(),
            "ok\n"
        );
        let args = std::fs::read_to_string(work.join("ok.args")).unwrap();
        assert!(args.contains("engine/lua/x.lua"));
        assert!(args.contains("engine/lists/a.txt"));
        assert!(args.lines().any(|line| line == "--name=Domain Quic"));
        assert!(!work.join("../evil.args").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prepare_sandbox_rejects_missing_pieces() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-sandbox-err-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let engine =
            Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root)
                .unwrap();
        let target = CheckTarget {
            name: "Site".into(),
            url: Some("https://example.com".into()),
            ping: None,
        };
        let strategy = strategy("ok");

        assert_eq!(
            prepare_sandbox(
                &engine,
                std::slice::from_ref(&strategy),
                &[target],
                &root.join("w")
            )
            .unwrap_err(),
            "isolated checks need the bundled engine layout (bin/)"
        );

        std::fs::create_dir_all(root.join("bin")).unwrap();
        let ping_only = CheckTarget {
            name: "Ping".into(),
            url: None,
            ping: Some("1.1.1.1".into()),
        };
        assert_eq!(
            prepare_sandbox(&engine, &[strategy], &[ping_only], &root.join("w2")).unwrap_err(),
            "no URL targets to check"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn split_args_honours_quotes() {
        assert_eq!(split_args("a b"), vec!["a", "b"]);
        assert_eq!(split_args("   "), Vec::<String>::new());
        assert_eq!(
            split_args(r#"--name="Domain Quic" --hostlist="/a b/l.txt" ""#),
            vec!["--name=Domain Quic", "--hostlist=/a b/l.txt", ""]
        );
        assert_eq!(split_args("'one two'"), vec!["one two"]);
        assert_eq!(split_args("a\\ b"), vec!["a b"]);
    }

    #[test]
    fn validate_strategy_runs_the_engine_in_dry_run() {
        let runner = successful_runner();
        let engine = custom_engine();
        let strategy = Strategy {
            id: "x".into(),
            name: "X".into(),
            description: String::new(),
            args: "--name=\"Domain Quic\" --filter-tcp=443".into(),
        };

        let result = validate_strategy(&runner, &engine, &strategy);
        assert!(result.ok);
        assert_eq!(result.id, "x");
        assert_eq!(result.message, "parameters verified");

        let calls = runner.calls.borrow();
        let (program, args) = &calls[0];
        assert_eq!(program, "/bundle/engines/custom/bin/customd");
        assert_eq!(args[0], "--dry-run");
        assert_eq!(args[1], format!("--qnum={VALIDATION_QUEUE}"));
        assert!(args.contains(&"--name=Domain Quic".to_string()));
        assert!(args.contains(&"--filter-tcp=443".to_string()));
    }

    #[test]
    fn validate_strategy_reports_the_last_error_line() {
        let runner = failing_runner("loading\ncannot access hostlist file\n\n");
        let result = validate_strategy(&runner, &custom_engine(), &strategy("broken"));

        assert!(!result.ok);
        assert_eq!(result.message, "cannot access hostlist file");
    }

    #[test]
    fn host_lists_are_discovered_and_edited() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-hosts-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("lists");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b.txt"), "1.1.1.1\n").unwrap();
        std::fs::write(dir.join("a.txt"), "# comment\none\ntwo\n\n").unwrap();
        std::fs::write(dir.join("notes.md"), "ignored\n").unwrap();

        let engine =
            Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root)
                .unwrap();

        assert_eq!(host_list_dir(&engine), dir);
        let lists = discover_host_lists(&engine);
        let names: Vec<&str> = lists.iter().map(|list| list.name.as_str()).collect();
        assert_eq!(names, vec!["a.txt", "b.txt"]);
        assert_eq!(lists[0].lines, 3);

        write_host_list(&lists[0].path, "z\n").unwrap();
        assert_eq!(read_host_list(&lists[0].path).unwrap(), "z\n");
        assert!(!dir.join("a.txt.zapret-hub.tmp").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn mirror_host_list_updates_installed_runtime() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-mirror-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("lists")).unwrap();
        std::fs::create_dir_all(root.join("zapret-hub/lists")).unwrap();
        std::fs::write(root.join("lists/list-general.txt"), "old\n").unwrap();
        std::fs::write(root.join("zapret-hub/lists/list-general.txt"), "old\n").unwrap();
        let engine = Engine::from_manifest(
            &format!(
                "id = t\nservice = t\nprocess = t\nbinary = bin/t\nconfig = {}\n",
                root.join("config").display()
            ),
            &root,
        )
        .unwrap();

        let mirrored =
            mirror_host_list(&engine, &root.join("lists/list-general.txt"), "new\n").unwrap();
        assert_eq!(
            mirrored.as_deref(),
            Some(root.join("zapret-hub/lists/list-general.txt").as_path())
        );
        assert_eq!(
            std::fs::read_to_string(root.join("zapret-hub/lists/list-general.txt")).unwrap(),
            "new\n"
        );

        let outside = root.join("outside.txt");
        std::fs::write(&outside, "x\n").unwrap();
        assert_eq!(mirror_host_list(&engine, &outside, "x\n").unwrap(), None);

        std::fs::remove_dir_all(root.join("zapret-hub/lists")).unwrap();
        assert_eq!(
            mirror_host_list(&engine, &root.join("lists/list-general.txt"), "x\n").unwrap(),
            None
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn host_list_dir_falls_back_to_ipset() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-ipset-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ipset")).unwrap();

        let engine =
            Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root)
                .unwrap();

        assert_eq!(host_list_dir(&engine), root.join("ipset"));
        assert!(discover_host_lists(&engine).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_root_and_engine_at_root() {
        let engine = custom_engine();
        assert_eq!(
            strategy_install_root(&engine),
            Path::new("/bundle/engines/custom/zapret-hub")
        );

        let installed = engine_at_root(&engine, Path::new("/opt/zapret2/zapret-hub"));
        assert_eq!(installed.root, Path::new("/opt/zapret2/zapret-hub"));
        assert_eq!(
            installed.binary,
            Path::new("/opt/zapret2/zapret-hub/bin/customd")
        );
    }

    #[test]
    fn system_binary_dir_resolves_service_launch_directory() {
        // Without the system layout the bundled binary directory is used.
        assert_eq!(
            system_binary_dir(&custom_engine()),
            Path::new("/bundle/engines/custom/bin")
        );

        let root =
            std::env::temp_dir().join(format!("zapret-hub-system-bin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("nfq2")).unwrap();
        std::fs::write(root.join("nfq2/nfqws2"), b"").unwrap();
        std::fs::write(root.join("config"), b"").unwrap();
        let engine = Engine::from_manifest(
            &format!(
                "id = t\nservice = t\nprocess = t\nbinary = bin/t\nconfig = {}\n",
                root.join("config").display()
            ),
            &root,
        )
        .unwrap();

        // The launch directory is returned even when `nfqws2` is a symlink.
        let other = root.join("binaries");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("nfqws2"), b"").unwrap();
        let _ = std::fs::remove_file(root.join("nfq2/nfqws2"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(other.join("nfqws2"), root.join("nfq2/nfqws2")).unwrap();
        assert_eq!(system_binary_dir(&engine), root.join("nfq2"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn write_strategy_args_writes_one_argument_per_line() {
        let dir = std::env::temp_dir().join(format!("zapret-hub-args-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let engine = custom_engine();
        let strategy = Strategy {
            id: "ok".into(),
            name: "OK".into(),
            description: String::new(),
            args: "--name=\"Domain Quic\" --filter-tcp=443".into(),
        };
        write_strategy_args(&dir, &strategy, &engine).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("ok.args")).unwrap(),
            "--name=Domain Quic\n--filter-tcp=443\n"
        );

        let unsafe_strategy = Strategy {
            id: "../escape".into(),
            ..strategy
        };
        assert!(write_strategy_args(&dir, &unsafe_strategy, &engine).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_engine_runtime_copies_bin_lua_lists() {
        let root =
            std::env::temp_dir().join(format!("zapret-hub-runtime-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("lua")).unwrap();
        std::fs::create_dir_all(root.join("lists")).unwrap();
        std::fs::create_dir_all(root.join("strategies")).unwrap();
        std::fs::write(root.join("bin/customd"), b"bin").unwrap();
        std::fs::write(root.join("lua/helper.lua"), b"lua").unwrap();
        std::fs::write(root.join("lists/list.txt"), b"list").unwrap();

        let engine = Engine::from_manifest(
            "id = t\nservice = t\nprocess = t\nbinary = bin/customd\n",
            &root,
        )
        .unwrap();
        let dest = root.join("installed");
        let copied = copy_engine_runtime(&engine, &dest).unwrap();

        assert_eq!(copied.root, dest);
        assert_eq!(copied.binary, dest.join("bin/customd"));
        assert!(dest.join("bin/customd").is_file());
        assert!(dest.join("lua/helper.lua").is_file());
        assert!(dest.join("lists/list.txt").is_file());
        assert!(!dest.join("strategies").exists());

        let missing = Engine::from_manifest(
            "id = t\nservice = t\nprocess = t\nbinary = bin/customd\n",
            &root.join("missing"),
        )
        .unwrap();
        assert!(copy_engine_runtime(&missing, &root.join("other")).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_apply_output_reads_success_and_error() {
        let outcome =
            parse_apply_output("noise line\napplied\tflowseal-general\t/opt/zapret2/config.bak\n")
                .unwrap();
        assert_eq!(outcome.strategy_id, "flowseal-general");
        assert_eq!(outcome.backup, Path::new("/opt/zapret2/config.bak"));

        assert_eq!(
            parse_apply_output("error\tstrategy validation failed\n").unwrap_err(),
            "strategy validation failed"
        );
        assert_eq!(parse_apply_output("error\n").unwrap_err(), "apply failed");
        assert_eq!(
            parse_apply_output("applied\t\t\n").unwrap_err(),
            "apply output is missing the strategy id"
        );
        assert_eq!(
            parse_apply_output("nothing useful").unwrap_err(),
            "apply script produced no result"
        );
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        assert!(AppSettings::default().close_to_tray);
        assert!(!AppSettings::parse("close_to_tray = false\n").close_to_tray);
        assert!(AppSettings::parse("# comment\nclose_to_tray = true\n").close_to_tray);
        assert!(AppSettings::parse("garbage").close_to_tray);

        let path =
            std::env::temp_dir().join(format!("zapret-hub-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let settings = AppSettings {
            close_to_tray: false,
        };
        write_settings(&path, &settings).unwrap();
        assert_eq!(read_settings(&path), settings);
        assert_eq!(
            read_settings(&path.with_extension("missing")),
            AppSettings::default()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn instance_listener_allows_only_one_primary() {
        let path = std::env::temp_dir().join(format!(
            "zapret-hub-instance-test-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        let primary = match InstanceListener::acquire(&path).unwrap() {
            InstanceAcquire::Primary(listener) => listener,
            InstanceAcquire::Secondary => panic!("first acquire must be primary"),
        };
        assert!(matches!(
            InstanceListener::acquire(&path).unwrap(),
            InstanceAcquire::Secondary
        ));
        assert!(primary.wait_for_show());

        drop(primary);
        assert!(!path.exists());
    }

    #[test]
    fn instance_listener_replaces_a_stale_socket() {
        let path =
            std::env::temp_dir().join(format!("zapret-hub-stale-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists());

        let primary = match InstanceListener::acquire(&path).unwrap() {
            InstanceAcquire::Primary(listener) => listener,
            InstanceAcquire::Secondary => panic!("stale socket must be replaced"),
        };
        drop(primary);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tray_menu_reflects_state_and_actions() {
        let mut state = TrayState::default();
        state.update(
            false,
            None,
            vec![
                TrayStrategy {
                    id: "a".into(),
                    name: "A".into(),
                },
                TrayStrategy {
                    id: "b".into(),
                    name: "B".into(),
                },
            ],
        );
        let menu = build_tray_menu(&state);
        assert!(
            menu.children
                .iter()
                .any(|item| item.label == "Start zapret2")
        );
        assert_eq!(tray_action_for(&menu, 1), Some(TrayAction::Open));
        assert_eq!(tray_action_for(&menu, 11), Some(TrayAction::ToggleService));
        assert_eq!(
            tray_action_for(&menu, 100),
            Some(TrayAction::ApplyStrategy("a".into()))
        );
        let strategies = find_tray_item(&menu, 20).unwrap();
        assert_eq!(strategies.children.len(), 2);
        assert_eq!(
            strategies.children[0].kind,
            TrayMenuKind::Radio { checked: false }
        );

        let revision = state.revision;
        let strategies = state.strategies.clone();
        assert!(state.update(true, Some("b".into()), strategies));
        assert!(state.revision > revision);
        let strategies = state.strategies.clone();
        assert!(!state.update(true, Some("b".into()), strategies));
        let menu = build_tray_menu(&state);
        assert!(
            menu.children
                .iter()
                .any(|item| item.label == "Stop zapret2")
        );
        let strategies = find_tray_item(&menu, 20).unwrap();
        assert!(
            strategies.children.iter().any(|item| {
                item.id == 101 && item.kind == TrayMenuKind::Radio { checked: true }
            })
        );
    }

    #[test]
    fn parse_hypr_workspace_name_reads_json() {
        assert_eq!(
            parse_hypr_workspace_name(
                "{\n    \"address\": \"1\",\n    \"id\": 1,\n    \"name\": \"1\",\n    \"monitor\": \"DP-1\"\n}"
            )
            .as_deref(),
            Some("1")
        );
        assert_eq!(
            parse_hypr_workspace_name(r#"{"name":"special:magic"}"#).as_deref(),
            Some("special:magic")
        );
        assert_eq!(parse_hypr_workspace_name("garbage"), None);
    }

    #[test]
    fn tg_proxy_config_roundtrip_and_validation() {
        let config = TgProxyConfig {
            host: "127.0.0.1".into(),
            port: 1443,
            secret: "0123456789abcdef0123456789abcdef".into(),
            fake_tls_domain: "example.com".into(),
        };
        assert_eq!(TgProxyConfig::parse(&config.render()), config);
        assert!(config.validate().is_ok());
        assert!(
            TgProxyConfig {
                port: 0,
                ..config.clone()
            }
            .validate()
            .is_err()
        );
        assert!(
            TgProxyConfig {
                secret: "xyz".into(),
                ..config.clone()
            }
            .validate()
            .is_err()
        );
        assert!(
            TgProxyConfig {
                host: String::new(),
                ..config
            }
            .validate()
            .is_err()
        );

        let parsed = TgProxyConfig::parse(
            "host = 0.0.0.0\nport = 2050\nsecret = \"0123456789abcdef0123456789abcdef\"\n",
        );
        assert_eq!(parsed.host, "0.0.0.0");
        assert_eq!(parsed.port, 2050);
        assert_eq!(parsed.secret.len(), 32);
    }

    #[test]
    fn tg_proxy_load_generates_a_secret() {
        let dir =
            std::env::temp_dir().join(format!("zapret-hub-tg-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("tg-proxy.conf");

        let config = load_tg_proxy_config(&path);
        assert!(config.validate().is_ok());
        assert_eq!(config.secret.len(), 32);
        assert!(path.is_file());
        assert_eq!(load_tg_proxy_config(&path), config);

        let secret = random_secret();
        assert_eq!(secret.len(), 32);
        assert!(secret.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_ne!(secret, random_secret());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tg_proxy_args_and_link() {
        let config = TgProxyConfig {
            host: "127.0.0.1".into(),
            port: 1443,
            secret: "0123456789abcdef0123456789abcdef".into(),
            fake_tls_domain: String::new(),
        };
        assert_eq!(
            tg_proxy_args(&config),
            vec![
                "-m",
                "proxy.tg_ws_proxy",
                "--host",
                "127.0.0.1",
                "--port",
                "1443",
                "--secret",
                "0123456789abcdef0123456789abcdef",
            ]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
        );
        assert_eq!(
            tg_proxy_link(&config),
            "tg://proxy?server=127.0.0.1&port=1443&secret=dd0123456789abcdef0123456789abcdef"
        );

        let fake = TgProxyConfig {
            fake_tls_domain: "example.com".into(),
            ..config.clone()
        };
        assert!(tg_proxy_link(&fake).starts_with(
            "tg://proxy?server=127.0.0.1&port=1443&secret=ee0123456789abcdef0123456789abcdef"
        ));
        assert!(
            tg_proxy_args(&fake)
                .ends_with(&["--fake-tls-domain".to_string(), "example.com".to_string()])
        );

        let any = TgProxyConfig {
            host: "0.0.0.0".into(),
            ..config
        };
        assert!(tg_proxy_link(&any).contains("server=127.0.0.1"));
    }

    #[test]
    fn tg_proxy_paths_and_setup_commands() {
        assert_eq!(
            tg_proxy_bundle(&custom_engine()),
            Path::new("/bundle/engines/tg-ws-proxy")
        );

        let venv = Path::new("/data/venv");
        let bundle = Path::new("/bundle/tg-ws-proxy");
        let uv = tg_proxy_setup_commands(venv, bundle, true);
        assert_eq!(uv[0], ["uv", "venv", "--quiet", "/data/venv"]);
        assert_eq!(&uv[1][..4], ["uv", "pip", "install", "--quiet"]);
        assert!(uv[1].contains(&"/data/venv/bin/python".to_string()));
        assert!(uv[1].contains(&"/bundle/tg-ws-proxy/requirements.txt".to_string()));

        let fallback = tg_proxy_setup_commands(venv, bundle, false);
        assert_eq!(fallback[0], ["python3", "-m", "venv", "/data/venv"]);
        assert_eq!(fallback[1][0], "/data/venv/bin/python");

        let dir =
            std::env::temp_dir().join(format!("zapret-hub-tg-ready-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bundle = dir.join("bundle");
        let venv = dir.join("venv");
        std::fs::create_dir_all(bundle.join("proxy")).unwrap();
        std::fs::create_dir_all(venv.join("bin")).unwrap();
        std::fs::write(bundle.join("proxy/tg_ws_proxy.py"), b"").unwrap();
        std::fs::write(venv.join("bin/python"), b"").unwrap();
        assert!(tg_proxy_ready(&bundle, &venv));
        std::fs::remove_file(bundle.join("proxy/tg_ws_proxy.py")).unwrap();
        assert!(!tg_proxy_ready(&bundle, &venv));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_buffer_is_bounded() {
        let mut buffer = LogBuffer::new(2);
        assert!(buffer.is_empty());
        buffer.push("one");
        buffer.push("two");
        buffer.push("three");
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.joined(), "two\nthree");
        assert_eq!(buffer.lines().collect::<Vec<_>>(), vec!["two", "three"]);
        buffer.clear();
        assert!(buffer.is_empty());
    }

    #[test]
    fn tray_icon_is_argb_with_transparent_corners() {
        let data = tray_icon_argb();
        assert_eq!(data.len(), (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize);
        assert_eq!(&data[0..4], &[0, 0, 0, 0]);
        assert!(
            data.chunks(4)
                .any(|pixel| pixel[0] == 255 && pixel[2] == 197 && pixel[3] == 94)
        );
    }
}
