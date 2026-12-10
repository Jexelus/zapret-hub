use crate::*;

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
