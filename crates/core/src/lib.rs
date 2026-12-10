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
            root: dir.to_path_buf(),
        })
    }

    /// Directory holding this engine's bundled and downloaded strategies.
    pub fn strategy_dir(&self) -> PathBuf {
        self.root.join("strategies")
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
    /// Traffic, service control, strategies and the loaded engine.
    #[default]
    Engine,
    /// Appearance and other preferences.
    Settings,
}

impl Tab {
    /// All tabs, in the order they appear in the sidebar.
    pub const ALL: [Self; 2] = [Self::Engine, Self::Settings];

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::Engine => "tab-engine",
            Self::Settings => "tab-settings",
        }
    }

    /// Label shown in the sidebar and as the page heading.
    pub fn label(self) -> &'static str {
        match self {
            Self::Engine => "Engine settings",
            Self::Settings => "Settings",
        }
    }

    /// Short description shown under the page heading.
    pub fn description(self) -> &'static str {
        match self {
            Self::Engine => "Traffic, service control and strategies",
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
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Err(err) => CommandOutcome {
                success: false,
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
    /// Format: one `key = value` per line, `#` starts a comment line. `args` is
    /// required and may contain `=`. Missing `id` falls back to `fallback_id`
    /// (normally the file stem), and `name` falls back to the id.
    pub fn from_manifest(text: &str, fallback_id: &str) -> Option<Self> {
        let mut id = None;
        let mut name = None;
        let mut description = None;
        let mut args = None;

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
        assert_eq!(Tab::ALL, [Tab::Engine, Tab::Settings]);
    }

    #[test]
    fn tab_labels_ids_and_descriptions_are_stable() {
        assert_eq!(Tab::Engine.label(), "Engine settings");
        assert_eq!(Tab::Settings.label(), "Settings");
        assert_eq!(Tab::Engine.id(), "tab-engine");
        assert_eq!(Tab::Settings.id(), "tab-settings");
        assert_eq!(
            Tab::Engine.description(),
            "Traffic, service control and strategies"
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
}
