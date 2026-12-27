//! Diagnostic watchdog log for connection and check failures.
//!
//! Every entry is timestamped, tagged with its [`WatchdogKind`] and followed by
//! the full Rust backtrace captured at the moment of the failure. The log lives
//! at [`WATCHDOG_LOG_PATH`] (`/tmp/zapret-hub/watchdog.log` on Linux) and keeps
//! only the last [`WATCHDOG_RETENTION_DAYS`] days of entries: old blocks are
//! pruned whenever a new entry is written or [`Watchdog::prune`] is called.

use std::backtrace::Backtrace;
use std::io::Write;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::prelude::*;
use crate::*;

/// Path of the watchdog log on Linux.
pub const WATCHDOG_LOG_PATH: &str = "/tmp/zapret-hub/watchdog.log";

/// How many days of watchdog entries are kept.
pub const WATCHDOG_RETENTION_DAYS: u64 = 7;

/// Entries older than this are pruned from the watchdog log.
pub const WATCHDOG_RETENTION: Duration =
    Duration::from_secs(WATCHDOG_RETENTION_DAYS * 24 * 60 * 60);

/// Category of a watchdog entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchdogKind {
    /// A connection failed: a target probe, the service or the proxy.
    Connection,
    /// A check or test run failed.
    Check,
    /// An uncaught panic was caught by the panic hook.
    Panic,
    /// Informational lifecycle entry such as the watchdog starting up.
    Lifecycle,
}

impl WatchdogKind {
    /// Stable tag written at the start of each log entry.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Connection => "connection",
            Self::Check => "check",
            Self::Panic => "panic",
            Self::Lifecycle => "lifecycle",
        }
    }
}

/// Serializes pruning and appending inside one process.
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn lock_log() -> MutexGuard<'static, ()> {
    LOG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Resolves the watchdog log path for the current platform.
///
/// Linux uses the fixed `/tmp/zapret-hub/watchdog.log` path requested by the
/// watchdog; Windows uses `%TEMP%\zapret-hub\watchdog.log` because `/tmp` does
/// not exist there.
pub fn watchdog_log_path() -> PathBuf {
    #[cfg(not(windows))]
    {
        PathBuf::from(WATCHDOG_LOG_PATH)
    }
    #[cfg(windows)]
    {
        std::env::temp_dir().join("zapret-hub").join("watchdog.log")
    }
}

/// Watchdog log path for an optional custom log directory.
///
/// An empty or missing directory falls back to [`watchdog_log_path`]; a custom
/// directory puts `watchdog.log` inside it. A leading `~` is expanded with
/// [`expand_user_path`].
pub fn watchdog_log_path_for(log_dir: Option<&Path>) -> PathBuf {
    match log_dir.filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => expand_user_path(dir).join("watchdog.log"),
        None => watchdog_log_path(),
    }
}

/// Appends diagnostic entries to the watchdog log and enforces the one-week
/// retention limit.
///
/// Clones share the path, so the app can retarget the log directory at runtime
/// while the installed panic hook keeps writing to the new location.
#[derive(Clone, Debug)]
pub struct Watchdog {
    path: Arc<RwLock<PathBuf>>,
}

impl Watchdog {
    /// Watchdog writing to the platform default path.
    pub fn default_path() -> Self {
        Self::at(watchdog_log_path())
    }

    /// Watchdog writing to `<log_dir>/watchdog.log`, or the platform default
    /// when no custom directory is configured.
    pub fn for_log_dir(log_dir: Option<&Path>) -> Self {
        Self::at(watchdog_log_path_for(log_dir))
    }

    /// Watchdog writing to an explicit path, used by tests.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Arc::new(RwLock::new(path.into())),
        }
    }

    /// Current path of the log file.
    pub fn path(&self) -> PathBuf {
        self.path
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Retargets every clone of this watchdog to a new log path.
    pub fn set_path(&self, path: impl Into<PathBuf>) {
        *self
            .path
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = path.into();
    }

    /// Appends a timestamped entry with the full backtrace of the caller.
    ///
    /// Lifecycle entries are informational and omit the backtrace section;
    /// error entries capture and include one. Entries older than a week are
    /// pruned before the new entry is appended.
    pub fn record(&self, kind: WatchdogKind, context: &str, detail: &str) -> std::io::Result<()> {
        let now = SystemTime::now();
        let backtrace =
            (kind != WatchdogKind::Lifecycle).then(|| Backtrace::force_capture().to_string());
        let path = self.path();
        let _guard = lock_log();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = prune_watchdog_log(&path, now, WATCHDOG_RETENTION);
        let entry = format_watchdog_entry_inner(now, kind, context, detail, backtrace.as_deref());
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        file.write_all(entry.as_bytes())?;
        Ok(())
    }

    /// Removes entries older than the retention limit and returns how many
    /// blocks were dropped.
    pub fn prune(&self, now: SystemTime) -> std::io::Result<usize> {
        let path = self.path();
        let _guard = lock_log();
        prune_watchdog_log(&path, now, WATCHDOG_RETENTION)
    }

    /// Records an informational lifecycle entry without a backtrace.
    pub fn lifecycle(&self, context: &str, detail: &str) {
        let _ = self.record(WatchdogKind::Lifecycle, context, detail);
    }

    /// Records a connection failure with a full backtrace.
    pub fn connection(&self, context: &str, detail: &str) {
        let _ = self.record(WatchdogKind::Connection, context, detail);
    }

    /// Records a check/test failure with a full backtrace.
    pub fn check(&self, context: &str, detail: &str) {
        let _ = self.record(WatchdogKind::Check, context, detail);
    }
}

/// Formats one complete watchdog entry.
///
/// The entry starts with `[timestamp] [kind] context`, followed by the
/// indented detail and backtrace lines. The timestamp makes the block
/// parseable by [`prune_watchdog_log`].
pub fn format_watchdog_entry(
    timestamp: SystemTime,
    kind: WatchdogKind,
    context: &str,
    detail: &str,
    backtrace: &str,
) -> String {
    format_watchdog_entry_inner(timestamp, kind, context, detail, Some(backtrace))
}

/// Shared formatter; `None` omits the backtrace section for lifecycle entries.
fn format_watchdog_entry_inner(
    timestamp: SystemTime,
    kind: WatchdogKind,
    context: &str,
    detail: &str,
    backtrace: Option<&str>,
) -> String {
    let mut entry = format!(
        "[{}] [{}] {}\n",
        format_watchdog_timestamp(timestamp),
        kind.label(),
        context.trim()
    );
    let detail = detail.trim_end();
    if !detail.is_empty() {
        for line in detail.lines() {
            entry.push_str("  ");
            entry.push_str(line);
            entry.push('\n');
        }
    }
    if let Some(backtrace) = backtrace {
        entry.push_str("Backtrace:\n");
        let frames = backtrace.trim_end();
        if frames.is_empty() {
            entry.push_str("  unavailable\n");
        } else {
            for line in frames.lines() {
                entry.push_str("  ");
                entry.push_str(line);
                entry.push('\n');
            }
        }
    }
    entry
}

/// Formats a `SystemTime` as `YYYY-MM-DDTHH:MM:SSZ` in UTC.
pub fn format_watchdog_timestamp(time: SystemTime) -> String {
    let seconds = unix_seconds(time);
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Parses a UTC timestamp in the format produced by
/// [`format_watchdog_timestamp`].
pub fn parse_watchdog_timestamp(text: &str) -> Option<SystemTime> {
    let text = text.trim().strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;

    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some()
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
    {
        return None;
    }

    let mut time_parts = time.split(':');
    let hour: u32 = time_parts.next()?.parse().ok()?;
    let minute: u32 = time_parts.next()?.parse().ok()?;
    let second: u32 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let seconds = days * 86_400 + i64::from(hour * 3600 + minute * 60 + second);
    if seconds < 0 {
        return None;
    }
    UNIX_EPOCH.checked_add(Duration::from_secs(seconds as u64))
}

/// Removes watchdog blocks whose header timestamp is older than `retention`
/// relative to `now`.
///
/// A block starts at a line beginning with `[<timestamp>]`; detail and
/// backtrace lines stay attached to their block so a removed entry never leaves
/// orphaned frames behind. Malformed leading lines without a timestamp are kept.
pub fn prune_watchdog_log(
    path: &Path,
    now: SystemTime,
    retention: Duration,
) -> std::io::Result<usize> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err),
    };
    let text = String::from_utf8_lossy(&bytes);
    let cutoff = now.checked_sub(retention).unwrap_or(UNIX_EPOCH);

    let mut blocks: Vec<(Option<SystemTime>, String)> = Vec::new();
    for line in text.split_inclusive('\n') {
        if let Some(timestamp) = entry_timestamp(line) {
            blocks.push((Some(timestamp), line.to_string()));
        } else if let Some(last) = blocks.last_mut() {
            last.1.push_str(line);
        } else {
            blocks.push((None, line.to_string()));
        }
    }

    let mut kept = String::with_capacity(text.len());
    let mut removed = 0usize;
    for (timestamp, block) in blocks {
        if timestamp.is_some_and(|timestamp| timestamp < cutoff) {
            removed += 1;
        } else {
            kept.push_str(&block);
        }
    }
    if removed > 0 {
        std::fs::write(path, kept)?;
    }
    Ok(removed)
}

/// Tracks service state transitions and logs unexpected connection losses.
///
/// The first observation only establishes the baseline. A transition from
/// active to inactive is reported unless [`ConnectionWatch::expect_change`]
/// marked the next poll as caused by a user-requested action.
#[derive(Clone, Debug, Default)]
pub struct ConnectionWatch {
    service_active: Option<bool>,
    expected_change: bool,
}

impl ConnectionWatch {
    /// Creates a watch with no baseline state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Suppresses the next observed service transition.
    pub fn expect_change(&mut self) {
        self.expected_change = true;
    }

    /// Observes the service status and records an unexpected stop.
    ///
    /// Returns `true` when a connection-loss entry was written to `watchdog`.
    pub fn observe_service(&mut self, watchdog: &Watchdog, active: bool, service: &str) -> bool {
        let expected = std::mem::take(&mut self.expected_change);
        let previous = self.service_active.replace(active);
        if expected {
            return false;
        }
        if previous == Some(true) && !active {
            watchdog.connection(
                &format!("{service} connection lost"),
                &format!("service {service} was active on the previous poll and is now inactive"),
            );
            return true;
        }
        false
    }
}

fn entry_timestamp(line: &str) -> Option<SystemTime> {
    let rest = line.strip_prefix('[')?;
    let (timestamp, _) = rest.split_once(']')?;
    parse_watchdog_timestamp(timestamp)
}

fn unix_seconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(err) => -(err.duration().as_secs() as i64),
    }
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Converts days since the Unix epoch to a civil `(year, month, day)` date.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Converts a civil `(year, month, day)` date to days since the Unix epoch.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = (year - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}
