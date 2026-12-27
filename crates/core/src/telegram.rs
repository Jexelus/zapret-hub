use crate::prelude::*;
use crate::*;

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
        self.validate_in(Language::English)
    }

    /// [`Self::validate`] with localized error messages.
    pub fn validate_in(&self, language: Language) -> Result<(), String> {
        if self.host.trim().is_empty() {
            return Err(language
                .pick("host must not be empty", "хост не может быть пустым")
                .to_string());
        }
        if self.port == 0 {
            return Err(language
                .pick(
                    "port must be 1..65535",
                    "порт должен быть в диапазоне 1..65535",
                )
                .to_string());
        }
        if self.secret.len() != 32 || !self.secret.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(language
                .pick(
                    "secret must be 32 hex characters",
                    "секрет должен состоять из 32 шестнадцатеричных символов",
                )
                .to_string());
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
    if !fill_random(&mut bytes) {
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

/// Fills `bytes` from the operating system's random source.
fn fill_random(bytes: &mut [u8]) -> bool {
    #[cfg(unix)]
    let filled = {
        use std::io::Read;

        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(bytes))
            .is_ok()
    };
    #[cfg(windows)]
    let filled = {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };

        unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            ) == 0
        }
    };
    #[cfg(not(any(unix, windows)))]
    let filled = {
        let _ = bytes;
        false
    };
    filled
}

/// Command-line arguments for `python -m proxy.tg_ws_proxy`.
pub fn tg_proxy_args(config: &TgProxyConfig) -> Vec<String> {
    let mut args = vec!["-m".to_string(), "proxy.tg_ws_proxy".to_string()];
    push_tg_proxy_flags(&mut args, config);
    args
}

/// Arguments shared by the Python module and the compiled binary.
fn push_tg_proxy_flags(args: &mut Vec<String>, config: &TgProxyConfig) {
    args.extend([
        "--host".to_string(),
        config.host.clone(),
        "--port".to_string(),
        config.port.to_string(),
        "--secret".to_string(),
        config.secret.clone(),
    ]);
    let domain = config.fake_tls_domain.trim();
    if !domain.is_empty() {
        args.push("--fake-tls-domain".to_string());
        args.push(domain.to_string());
    }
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
    crate::paths::data_dir().map(|dir| dir.join("tg-ws-proxy").join("venv"))
}

/// Python executable inside the proxy environment for the current platform.
pub fn tg_proxy_python(venv: &Path) -> PathBuf {
    tg_proxy_python_on(Platform::current(), venv)
}

/// Python executable inside the proxy environment for an explicit platform.
pub fn tg_proxy_python_on(platform: Platform, venv: &Path) -> PathBuf {
    match platform {
        Platform::Linux => venv.join("bin").join("python"),
        Platform::Windows => venv.join("Scripts").join("python.exe"),
    }
}

/// Prebuilt `tg-ws-proxy` executable inside `bundle` for `platform`, if present.
///
/// Release archives ship a Nuitka-built binary next to the Python sources so
/// the proxy runs without a Python environment.
pub fn tg_proxy_binary(platform: Platform, bundle: &Path) -> Option<PathBuf> {
    let name = match platform {
        Platform::Linux => "tg-ws-proxy",
        Platform::Windows => "tg-ws-proxy.exe",
    };
    let path = bundle.join(name);
    path.is_file().then_some(path)
}

/// Whether the proxy can run from the vendored package or a bundled binary.
pub fn tg_proxy_ready(bundle: &Path, venv: &Path) -> bool {
    tg_proxy_ready_on(Platform::current(), bundle, venv)
}

/// [`tg_proxy_ready`] for an explicit platform.
///
/// A bundled binary is enough on its own; otherwise the Python package and the
/// environment's interpreter must both exist.
pub fn tg_proxy_ready_on(platform: Platform, bundle: &Path, venv: &Path) -> bool {
    tg_proxy_binary(platform, bundle).is_some()
        || (bundle.join("proxy").join("tg_ws_proxy.py").is_file()
            && tg_proxy_python_on(platform, venv).is_file())
}

/// Program and arguments that launch the proxy for `config`.
///
/// A bundled binary always wins over the Python package because it works
/// without a Python installation. Without a binary the function falls back to
/// the environment's interpreter running `-m proxy.tg_ws_proxy`.
pub fn tg_proxy_launch(
    platform: Platform,
    bundle: &Path,
    venv: Option<&Path>,
    config: &TgProxyConfig,
) -> Option<(PathBuf, Vec<String>)> {
    if let Some(binary) = tg_proxy_binary(platform, bundle) {
        return Some((binary, tg_proxy_binary_args(config)));
    }
    let venv = venv?;
    if !bundle.join("proxy").join("tg_ws_proxy.py").is_file() {
        return None;
    }
    let python = tg_proxy_python_on(platform, venv);
    python.is_file().then(|| (python, tg_proxy_args(config)))
}

/// Arguments for the compiled proxy binary (no `-m proxy.tg_ws_proxy`).
fn tg_proxy_binary_args(config: &TgProxyConfig) -> Vec<String> {
    let mut args = Vec::new();
    push_tg_proxy_flags(&mut args, config);
    args
}

/// Commands that create the environment and install the proxy requirements.
///
/// Both variants are safe to re-run: an existing environment is reused instead
/// of rejecting the setup.
pub fn tg_proxy_setup_commands(venv: &Path, bundle: &Path, use_uv: bool) -> Vec<Vec<String>> {
    tg_proxy_setup_commands_on(Platform::current(), venv, bundle, use_uv)
}

/// [`tg_proxy_setup_commands`] for an explicit platform.
pub fn tg_proxy_setup_commands_on(
    platform: Platform,
    venv: &Path,
    bundle: &Path,
    use_uv: bool,
) -> Vec<Vec<String>> {
    let requirements = bundle
        .join("requirements.txt")
        .to_string_lossy()
        .into_owned();
    let venv_path = venv.to_string_lossy().into_owned();
    let python = tg_proxy_python_on(platform, venv)
        .to_string_lossy()
        .into_owned();
    if use_uv {
        vec![
            vec![
                "uv".to_string(),
                "venv".to_string(),
                "--allow-existing".to_string(),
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
        let system_python = match platform {
            Platform::Linux => "python3",
            Platform::Windows => "python",
        };
        vec![
            vec![
                system_python.to_string(),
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

/// Whether the app may attach to a proxy it did not start.
///
/// Windows never adopts a foreign process: the proxy is always spawned as a
/// child and its lifetime is tied to the app (a job object kills it even if
/// the app terminates abruptly). Linux scans `/proc` so a proxy that survived
/// a restart can be reused instead of starting a second one on an occupied
/// port.
pub fn tg_proxy_adoptable(platform: Platform) -> bool {
    platform != Platform::Windows
}

/// Finds a running `tg-ws-proxy` that matches `config` by scanning `/proc`.
///
/// This lets the app adopt a proxy that survived a restart instead of trying
/// to start a second one on an occupied port. On Windows the proxy is always a
/// child, so no adoption is attempted.
pub fn find_tg_proxy(config: &TgProxyConfig) -> Option<u32> {
    if !tg_proxy_adoptable(Platform::current()) {
        let _ = config;
        return None;
    }
    #[cfg(unix)]
    {
        find_tg_proxy_in(Path::new("/proc"), config)
    }
    #[cfg(not(unix))]
    {
        let _ = config;
        None
    }
}

/// Command that asks a proxy process to stop on `platform`.
///
/// Windows takes down the whole process tree with `taskkill /T /F` because a
/// launcher such as the venv `python.exe` may own child processes. Linux sends
/// `SIGTERM`; the caller escalates to `SIGKILL` if the process stays alive.
pub fn tg_proxy_stop_command(platform: Platform, pid: u32) -> (&'static str, Vec<String>) {
    let pid = pid.to_string();
    match platform {
        Platform::Linux => ("kill", vec!["-TERM".to_string(), pid]),
        Platform::Windows => (
            "taskkill",
            vec!["/PID".to_string(), pid, "/T".to_string(), "/F".to_string()],
        ),
    }
}

/// Scans `proc_root` for a matching proxy process.
///
/// Public so tests can point it at a temporary directory instead of the real
/// `/proc`. A process matches when its command line runs
/// `proxy.tg_ws_proxy` with the same `--port` and `--secret` as `config`.
pub fn find_tg_proxy_in(proc_root: &Path, config: &TgProxyConfig) -> Option<u32> {
    let entries = std::fs::read_dir(proc_root).ok()?;
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(raw) = std::fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        if tg_proxy_cmdline_matches(&raw, config) {
            return Some(pid);
        }
    }
    None
}

/// Whether the process `pid` under `proc_root` still runs the proxy for `config`.
///
/// Uses the same command-line match as [`find_tg_proxy_in`], so both the Python
/// module (`-m proxy.tg_ws_proxy`) and the bundled `tg-ws-proxy` executable are
/// recognized. A missing process, an empty command line or a different
/// port/secret does not match.
pub fn tg_proxy_pid_matches(proc_root: &Path, pid: u32, config: &TgProxyConfig) -> bool {
    std::fs::read(proc_root.join(pid.to_string()).join("cmdline"))
        .map(|raw| tg_proxy_cmdline_matches(&raw, config))
        .unwrap_or(false)
}

/// Splits a NUL-separated `/proc/<pid>/cmdline` image and checks it against
/// `config`.
fn tg_proxy_cmdline_matches(raw: &[u8], config: &TgProxyConfig) -> bool {
    if raw.is_empty() {
        return false;
    }
    let args: Vec<String> = raw
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    tg_proxy_args_match(&args, config)
}

/// Whether a process command line is the bundled proxy with this configuration.
fn tg_proxy_args_match(args: &[String], config: &TgProxyConfig) -> bool {
    let runs_module = args
        .windows(2)
        .any(|pair| pair[0] == "-m" && pair[1] == "proxy.tg_ws_proxy")
        || args.iter().any(|arg| arg.ends_with("proxy/tg_ws_proxy.py"))
        || args.first().is_some_and(|arg| is_tg_proxy_binary(arg));
    if !runs_module {
        return false;
    }

    let port_matches =
        arg_value(args, "--port").and_then(|value| value.parse::<u16>().ok()) == Some(config.port);
    port_matches && arg_value(args, "--secret") == Some(config.secret.as_str())
}

/// Whether `path` looks like the released proxy executable.
fn is_tg_proxy_binary(path: &str) -> bool {
    matches!(
        Path::new(path).file_name().and_then(|name| name.to_str()),
        Some("tg-ws-proxy" | "tg-ws-proxy.exe")
    )
}

/// Value that follows `flag` in an argument list.
fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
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
