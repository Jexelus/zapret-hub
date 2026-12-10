//! GPUI-free core of zapret-hub.
//!
//! Everything that can be reasoned about without opening a window lives here:
//! parsing `systemctl` / `pgrep` output, assembling [`ZapretStatus`] and
//! formatting the labels shown in the UI. Keeping this crate free of GPUI
//! dependencies makes the logic unit-testable with a plain `cargo test`.
//!
//! Command execution goes through the [`CommandRunner`] trait, so tests can
//! substitute canned output instead of touching the real system.

use std::process::Command;
use std::time::Duration;

/// How often the UI re-probes the system status.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// Where zapret2 keeps its active config.
pub const CONFIG_PATH: &str = "/opt/zapret2/config";

/// Path to the `nfqws2` binary used for the version probe.
pub const VERSION_BIN: &str = "/opt/zapret2/nfq2/nfqws2";

/// Shown when the `nfqws2` binary cannot be executed.
pub const VERSION_MISSING: &str = "nfqws2 not found";

/// Shown when the version command produced no usable output.
pub const VERSION_UNKNOWN: &str = "unknown";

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
    /// Probes the live system.
    pub fn read() -> Self {
        Self::probe(&SystemCommands)
    }

    /// Probes through an arbitrary [`CommandRunner`].
    pub fn probe<R: CommandRunner>(runner: &R) -> Self {
        let active = runner
            .stdout("systemctl", &["is-active", "zapret2"])
            .is_some_and(|out| parse_active(&out));

        let pid = runner
            .stdout("pgrep", &["-x", "nfqws2"])
            .as_deref()
            .and_then(parse_pid);

        let version = runner
            .stdout(VERSION_BIN, &["--version"])
            .map(|out| parse_version(&out))
            .unwrap_or_else(|| VERSION_MISSING.to_string());

        let checked_at = runner
            .stdout("date", &["+%H:%M:%S"])
            .map(|out| parse_checked_at(&out))
            .unwrap_or_default();

        Self {
            active,
            pid,
            version,
            config: CONFIG_PATH.to_string(),
            checked_at,
        }
    }

    /// `active` / `inactive` label for the service.
    pub fn state_label(&self) -> &'static str {
        if self.active { "active" } else { "inactive" }
    }

    /// Human-readable description of the `nfqws2` process.
    pub fn pid_label(&self) -> String {
        match self.pid {
            Some(pid) => format!("nfqws2 · pid {pid}"),
            None => "nfqws2 process not running".to_string(),
        }
    }
}

/// Parses `systemctl is-active` output. Only an exact `active` counts.
pub fn parse_active(stdout: &str) -> bool {
    stdout.trim() == "active"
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
            ZapretStatus::probe(&stub),
            ZapretStatus {
                active: true,
                pid: Some(4242),
                version: "nfqws2 v1.2.3".into(),
                config: CONFIG_PATH.into(),
                checked_at: "09:41:00".into(),
            }
        );
    }

    #[test]
    fn probe_degrades_gracefully_when_commands_fail() {
        let status = ZapretStatus::probe(&Stub::default());

        assert!(!status.active);
        assert_eq!(status.pid, None);
        assert_eq!(status.version, VERSION_MISSING);
        assert_eq!(status.config, CONFIG_PATH);
        assert_eq!(status.checked_at, "");
    }

    #[test]
    fn probe_treats_inactive_service_and_empty_version_as_unknown() {
        let stub = Stub {
            systemctl: Some("inactive\n"),
            version: Some(""),
            ..Default::default()
        };
        let status = ZapretStatus::probe(&stub);

        assert!(!status.active);
        assert_eq!(status.version, VERSION_UNKNOWN);
    }

    #[test]
    fn state_label_reflects_activity() {
        let active = ZapretStatus {
            active: true,
            ..ZapretStatus::probe(&Stub::default())
        };
        let inactive = ZapretStatus {
            active: false,
            ..ZapretStatus::probe(&Stub::default())
        };

        assert_eq!(active.state_label(), "active");
        assert_eq!(inactive.state_label(), "inactive");
    }

    #[test]
    fn pid_label_reports_pid_or_missing_process() {
        let mut status = ZapretStatus::probe(&Stub::default());
        assert_eq!(status.pid_label(), "nfqws2 process not running");

        status.pid = Some(777);
        assert_eq!(status.pid_label(), "nfqws2 · pid 777");
    }

    #[test]
    fn refresh_interval_is_two_seconds() {
        assert_eq!(REFRESH_INTERVAL, Duration::from_secs(2));
    }
}
