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
    ///
    /// The command set follows [`Engine::platform`]: `systemctl` / `pgrep` on
    /// Linux and `tasklist` on Windows.
    pub fn probe<R: CommandRunner>(runner: &R, engine: &Engine) -> Self {
        let (active, pid, checked_at) = match engine.platform {
            Platform::Linux => probe_linux(runner, engine),
            Platform::Windows => probe_windows(runner, engine),
        };

        let binary = engine.binary.to_string_lossy();
        let version_args: Vec<&str> = engine.version_args.iter().map(String::as_str).collect();
        let version = engine
            .version_file
            .as_deref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .or_else(|| runner.stdout(&binary, &version_args))
            .map(|out| parse_version(&out))
            .unwrap_or_else(|| format!("{} not found", engine.process));

        Self {
            active,
            pid,
            version,
            config: engine.config.display().to_string(),
            checked_at,
        }
    }

    /// `active` / `inactive` label for the service.
    pub fn state_label(&self, language: Language) -> &'static str {
        match (self.active, language) {
            (true, Language::English) => "active",
            (false, Language::English) => "inactive",
            (true, Language::Russian) => "работает",
            (false, Language::Russian) => "остановлен",
        }
    }

    /// Human-readable description of the engine process.
    pub fn pid_label(&self, process: &str, language: Language) -> String {
        match (self.pid, language) {
            (Some(pid), _) => format!("{process} · pid {pid}"),
            (None, Language::English) => format!("{process} process not running"),
            (None, Language::Russian) => format!("процесс {process} не запущен"),
        }
    }

    /// Version shown in the UI, localizing the fallback values.
    pub fn version_label(&self, language: Language) -> String {
        if self.version == VERSION_UNKNOWN {
            return language.pick("unknown", "неизвестно").to_string();
        }
        if language == Language::Russian
            && let Some(process) = self.version.strip_suffix(" not found")
        {
            return format!("{process} не найден");
        }
        self.version.clone()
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

fn probe_linux<R: CommandRunner>(runner: &R, engine: &Engine) -> (bool, Option<u32>, String) {
    let active_args = ["is-active", engine.service.as_str()];
    let active = runner
        .stdout("systemctl", &active_args)
        .is_some_and(|out| parse_active(&out));

    let pid_args = ["-x", engine.process.as_str()];
    let pid = runner
        .stdout("pgrep", &pid_args)
        .as_deref()
        .and_then(parse_pid);

    let checked_at = runner
        .stdout("date", &["+%H:%M:%S"])
        .map(|out| parse_checked_at(&out))
        .unwrap_or_default();

    (active, pid, checked_at)
}

fn probe_windows<R: CommandRunner>(runner: &R, engine: &Engine) -> (bool, Option<u32>, String) {
    let filter = format!("IMAGENAME eq {}", engine.process);
    let pid = runner
        .stdout("tasklist", &["/FI", filter.as_str(), "/FO", "CSV", "/NH"])
        .as_deref()
        .and_then(parse_tasklist_pid);

    let checked_at = runner
        .stdout("cmd", &["/C", "echo %TIME%"])
        .as_deref()
        .and_then(parse_windows_time)
        .unwrap_or_default();

    (pid.is_some(), pid, checked_at)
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

/// Parses the PID from `tasklist /FO CSV /NH` output.
///
/// The first column is the image name and the second one the PID, for example
/// `"winws2.exe","4242","Console",...`. Informational `INFO:` lines and
/// empty results are ignored.
pub fn parse_tasklist_pid(stdout: &str) -> Option<u32> {
    for line in stdout.lines() {
        let line = line.trim();
        if !line.starts_with('"') {
            continue;
        }
        let mut fields = line.split("\",\"");
        fields.next()?;
        let pid = fields.next()?.trim_matches('"').trim();
        if let Ok(pid) = pid.parse::<u32>() {
            return Some(pid);
        }
    }
    None
}

/// Parses the local time printed by `cmd /C echo %TIME%`.
///
/// Windows appends fractional seconds with a locale-dependent separator (`.` or
/// `,`) and may use a single-digit hour; the result is normalized to
/// `HH:MM:SS`.
pub fn parse_windows_time(stdout: &str) -> Option<String> {
    let token = stdout.split_whitespace().next()?;
    let token = token.split(['.', ',']).next()?;
    let mut parts = token.split(':');
    let hour = parts.next()?.parse::<u32>().ok()?;
    let minute = parts.next()?.parse::<u32>().ok()?;
    let second = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(format!("{hour:02}:{minute:02}:{second:02}"))
}
