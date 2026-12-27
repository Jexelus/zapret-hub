use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::prelude::*;
use crate::*;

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

/// Creates a command that does not open a console window on Windows.
///
/// zapret-hub uses the Windows GUI subsystem, so a console child would flash a
/// terminal window for every probe or helper process. `CREATE_NO_WINDOW` keeps
/// them invisible; on other platforms this is just [`Command::new`].
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(program);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
}

impl CommandRunner for SystemCommands {
    fn stdout(&self, program: &str, args: &[&str]) -> Option<String> {
        quiet_command(program)
            .args(args)
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
        match quiet_command(program).args(args).output() {
            Ok(output) => CommandOutcome {
                success: output.status.success(),
                code: output.status.code(),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Err(err) => CommandOutcome {
                stderr: err.to_string(),
                ..Default::default()
            },
        }
    }
}

/// Shared cancellation flag for long-running checks.
///
/// Clones point at the same flag, so the UI can request cancellation while a
/// background thread waits for the running check to finish.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Creates a fresh, non-cancelled token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Clears the flag so the token can be reused.
    pub fn reset(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
    }
}

/// Result of a command whose stdout was consumed line by line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamedCommand {
    /// Whether the process exited successfully.
    pub success: bool,
    /// Everything the process wrote to stderr.
    pub stderr: String,
    /// Whether the process was stopped by a [`CancelToken`].
    pub cancelled: bool,
}

/// Runs `program` and calls `on_line` for every complete stdout line.
///
/// Unlike [`CommandRunner::run`], this delivers output while the process is
/// still running, so strategy checks can update per-preset results as soon as
/// each preset finishes. Stderr is collected on a separate thread, otherwise a
/// chatty process could fill the pipe and block.
pub fn stream_command<F>(
    program: &str,
    args: &[&str],
    on_line: F,
) -> Result<StreamedCommand, String>
where
    F: FnMut(&str),
{
    stream_command_inner(program, args, None, on_line)
}

/// Like [`stream_command`], but stops the command when `cancel` is set.
///
/// Cancellation is checked between output lines and at least every 25 ms, so a
/// long-running check script can be stopped even while it is quiet. The child
/// is started in its own process group on Unix; cancellation sends `SIGTERM` to
/// that group first, giving the check script's `trap cleanup` a chance to
/// remove its network namespace, and only then falls back to `Child::kill`.
pub fn stream_command_cancellable<F>(
    program: &str,
    args: &[&str],
    cancel: &CancelToken,
    on_line: F,
) -> Result<StreamedCommand, String>
where
    F: FnMut(&str),
{
    stream_command_inner(program, args, Some(cancel), on_line)
}

fn stream_command_inner<F>(
    program: &str,
    args: &[&str],
    cancel: Option<&CancelToken>,
    mut on_line: F,
) -> Result<StreamedCommand, String>
where
    F: FnMut(&str),
{
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    use std::sync::mpsc::{RecvTimeoutError, channel};

    if cancel.is_some_and(CancelToken::is_cancelled) {
        return Ok(StreamedCommand {
            cancelled: true,
            ..Default::default()
        });
    }

    let mut command = quiet_command(program);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    if cancel.is_some() {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|err| format!("{program}: {err}"))?;
    let pid = child.id();

    let stderr = child.stderr.take();
    let stderr_reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_string(&mut text);
        }
        text
    });

    let stdout = child.stdout.take();
    let (line_sender, line_receiver) = channel::<String>();
    let stdout_reader = std::thread::spawn(move || {
        if let Some(stdout) = stdout {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line_sender.send(line).is_err() {
                    break;
                }
            }
        }
    });

    let mut cancelled = false;
    loop {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            cancelled = true;
            break;
        }
        match line_receiver.recv_timeout(Duration::from_millis(25)) {
            Ok(line) => on_line(&line),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    if cancelled {
        terminate_process_group(&mut child, pid);
    }
    drop(line_receiver);
    let stderr = if cancelled {
        // Do not block cancellation on a descendant that may still hold the
        // pipe open; the reader threads exit on EOF if that ever happens.
        String::new()
    } else {
        let _ = stdout_reader.join();
        stderr_reader.join().unwrap_or_default()
    };

    let status = child.wait().map_err(|err| format!("{program}: {err}"))?;
    Ok(StreamedCommand {
        success: status.success() && !cancelled,
        stderr,
        cancelled,
    })
}

/// Sends `SIGTERM` to the child process group on Unix and waits briefly for the
/// script to clean up before falling back to a hard kill.
fn terminate_process_group(child: &mut std::process::Child, pid: u32) {
    #[cfg(unix)]
    {
        // SAFETY: the child was spawned in its own process group, so a negative
        // pid addresses only that child and its descendants.
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGTERM);
        }
        let deadline = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
    let _ = child.kill();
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
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Start => language.pick("Start", "Запустить"),
            Self::Stop => language.pick("Stop", "Остановить"),
            Self::Restart => language.pick("Restart", "Перезапустить"),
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

    /// `sc.exe` invocations that perform the action on a Windows service.
    ///
    /// Windows has no `restart` verb, so a restart stops and then starts the
    /// service.
    pub fn windows_commands(self, service: &str) -> Vec<Vec<String>> {
        match self {
            Self::Start => vec![vec!["start".to_string(), service.to_string()]],
            Self::Stop => vec![vec!["stop".to_string(), service.to_string()]],
            Self::Restart => vec![
                vec!["stop".to_string(), service.to_string()],
                vec!["start".to_string(), service.to_string()],
            ],
        }
    }

    /// Past tense used in success messages.
    pub fn past_tense(self, language: Language) -> &'static str {
        match language {
            Language::English => match self {
                Self::Start => "Started",
                Self::Stop => "Stopped",
                Self::Restart => "Restarted",
            },
            Language::Russian => match self {
                Self::Start => "Запущено",
                Self::Stop => "Остановлено",
                Self::Restart => "Перезапущено",
            },
        }
    }

    fn russian_verb(self) -> &'static str {
        match self {
            Self::Start => "запустить",
            Self::Stop => "остановить",
            Self::Restart => "перезапустить",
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
    pub fn summary(&self, language: Language) -> String {
        if self.success {
            format!("{} {}", self.action.past_tense(language), self.service)
        } else {
            let message = translate_failure(&self.message, language);
            match language {
                Language::English => format!(
                    "Cannot {} {}: {}",
                    self.action.verb(),
                    self.service,
                    message
                ),
                Language::Russian => format!(
                    "Не удалось {} {}: {}",
                    self.action.russian_verb(),
                    self.service,
                    message
                ),
            }
        }
    }
}

fn translate_failure(message: &str, language: Language) -> String {
    match language {
        Language::English => message.to_string(),
        Language::Russian => match message {
            "permission denied — authenticate with polkit" => {
                "доступ запрещён — авторизуйтесь через polkit".to_string()
            }
            "permission denied — run as administrator" => {
                "доступ запрещён — запустите от имени администратора".to_string()
            }
            "the command failed without an error message" => {
                "команда завершилась без сообщения об ошибке".to_string()
            }
            other => other.to_string(),
        },
    }
}

/// Runs a command with root or administrator privileges.
///
/// Linux tries passwordless `sudo -n` first and falls back to `pkexec`, so
/// callers do not leave a blocking polkit prompt in the background. Windows
/// starts an elevated process through the UAC prompt with PowerShell.
pub fn run_privileged<R: CommandRunner>(
    runner: &R,
    program: &str,
    args: &[&str],
) -> CommandOutcome {
    run_privileged_on(Platform::current(), runner, program, args)
}

/// [`run_privileged`] for an explicit platform.
///
/// The platform is part of [`Engine`] rather than the build target, so both
/// elevation paths stay testable from a single host.
pub fn run_privileged_on<R: CommandRunner>(
    platform: Platform,
    runner: &R,
    program: &str,
    args: &[&str],
) -> CommandOutcome {
    match platform {
        Platform::Linux => {
            let mut sudo_args = Vec::with_capacity(args.len() + 2);
            sudo_args.push("-n");
            sudo_args.push(program);
            sudo_args.extend_from_slice(args);
            let sudo = runner.run("sudo", &sudo_args);
            if sudo.success {
                return sudo;
            }

            let mut pkexec_args = Vec::with_capacity(args.len() + 1);
            pkexec_args.push(program);
            pkexec_args.extend_from_slice(args);
            runner.run("pkexec", &pkexec_args)
        }
        Platform::Windows => {
            let script = windows_elevated_script(program, args);
            runner.run(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", script.as_str()],
            )
        }
    }
}

/// Runs a multi-command PowerShell script elevated through a single UAC prompt.
///
/// The outer, non-elevated PowerShell starts an elevated PowerShell that runs
/// the whole script, so installing or switching a Windows strategy does not
/// ask for administrator rights twice. The elevated process cannot redirect
/// its output to the caller, so it writes all streams to a temporary file that
/// is read back after it exits and exposed as the outcome's stderr.
pub fn run_privileged_script<R: CommandRunner>(runner: &R, script: &str) -> CommandOutcome {
    let log = elevated_log_path();
    run_privileged_script_at(runner, script, &log)
}

/// [`run_privileged_script`] with an explicit output file for tests.
pub(crate) fn run_privileged_script_at<R: CommandRunner>(
    runner: &R,
    script: &str,
    log: &Path,
) -> CommandOutcome {
    let _ = std::fs::remove_file(log);
    let redirect = format!(
        "& {{ {script} }} *> {}",
        powershell_quote(&log.to_string_lossy())
    );
    let encoded = encode_powershell_command(&redirect);
    let elevate = windows_elevated_script(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded],
    );
    let mut outcome = runner.run(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", &elevate],
    );
    if let Some(text) = read_elevated_log(log)
        && !text.is_empty()
    {
        if outcome.stderr.trim().is_empty() {
            outcome.stderr = text;
        } else {
            outcome.stderr.push('\n');
            outcome.stderr.push_str(&text);
        }
    }
    let _ = std::fs::remove_file(log);
    outcome
}

/// Unique temporary file the elevated process writes its output to.
fn elevated_log_path() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "zapret-hub-elevated-{}-{unique}.log",
        std::process::id()
    ))
}

/// Reads and decodes the elevated process log.
///
/// Windows PowerShell 5.1 `*>` redirection writes UTF-16LE with a BOM, so the
/// data is decoded explicitly instead of assuming UTF-8.
fn read_elevated_log(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = if let Some(body) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (pairs, _) = body.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        String::from_utf16_lossy(&units)
    } else {
        let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        String::from_utf8_lossy(body).into_owned()
    };
    Some(text.trim().to_string())
}

/// Wraps a value in a PowerShell single-quoted string.
fn powershell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Encodes a script for `powershell.exe -EncodedCommand`.
///
/// The command line of a `-Command` script goes through several PowerShell
/// quoting layers that strip backslash-escaped quotes. `-EncodedCommand` takes
/// UTF-16LE Base64 and executes the decoded text verbatim, so embedded quotes
/// reach native programs such as `sc.exe` intact.
pub fn encode_powershell_command(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(chunk.get(1).copied().unwrap_or(0));
        let third = u32::from(chunk.get(2).copied().unwrap_or(0));
        let bits = (first << 16) | (second << 8) | third;
        encoded.push(ALPHABET[(bits >> 18) as usize & 63] as char);
        encoded.push(ALPHABET[(bits >> 12) as usize & 63] as char);
        encoded.push(if chunk.len() > 1 {
            ALPHABET[(bits >> 6) as usize & 63] as char
        } else {
            '='
        });
        encoded.push(if chunk.len() > 2 {
            ALPHABET[bits as usize & 63] as char
        } else {
            '='
        });
    }
    encoded
}

/// PowerShell script that runs `program` elevated and waits for it.
///
/// `Start-Process -Verb RunAs` shows the UAC prompt. `-PassThru` together with
/// `-Wait` gives access to the child exit code, which is forwarded so callers
/// can report a failed `sc.exe` invocation. `$ErrorActionPreference = 'Stop'`
/// makes a cancelled UAC prompt a terminating error, so cancellation is not
/// mistaken for success.
pub fn windows_elevated_script(program: &str, args: &[&str]) -> String {
    let argument_list = if args.is_empty() {
        String::new()
    } else {
        let quoted: Vec<String> = args.iter().map(|arg| powershell_quote(arg)).collect();
        format!(" -ArgumentList @({})", quoted.join(","))
    };
    format!(
        "$ErrorActionPreference = 'Stop'; $p = Start-Process -FilePath {}{argument_list} -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode",
        powershell_quote(program)
    )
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
    match engine.platform {
        Platform::Linux => {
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
        Platform::Windows => control_windows_service(runner, engine, action, false),
    }
}

fn control_windows_service<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    action: ServiceAction,
    privileged: bool,
) -> ServiceOutcome {
    let mut success = true;
    let mut message = String::new();

    // `sc stop` only initiates the stop, so restarting through two elevated
    // `sc` calls could race. `net stop` waits for the service, and running both
    // verbs inside one elevated `cmd.exe` shows a single UAC prompt.
    let restart_command = format!("net stop {} & net start {}", engine.service, engine.service);
    let commands: Vec<(String, Vec<String>)> = if privileged && action == ServiceAction::Restart {
        vec![(
            "cmd.exe".to_string(),
            vec!["/C".to_string(), restart_command],
        )]
    } else {
        action
            .windows_commands(&engine.service)
            .into_iter()
            .map(|command| ("sc.exe".to_string(), command))
            .collect()
    };

    for (program, command) in commands {
        let args: Vec<&str> = command.iter().map(String::as_str).collect();
        let result = if privileged {
            run_privileged_on(Platform::Windows, runner, &program, &args)
        } else {
            runner.run(&program, &args)
        };
        if !result.success && message.is_empty() {
            message = explain_failure(&result.stderr);
        }
        success &= result.success;
    }

    ServiceOutcome {
        action,
        service: engine.service.clone(),
        success,
        message: if success { String::new() } else { message },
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
    match engine.platform {
        Platform::Linux => {
            let result = run_privileged_on(
                Platform::Linux,
                runner,
                "systemctl",
                &[action.verb(), engine.service.as_str()],
            );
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
        Platform::Windows => control_windows_service(runner, engine, action, true),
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
    } else if lower.contains("access is denied") || lower.contains("requires elevation") {
        "permission denied — run as administrator".to_string()
    } else if trimmed.is_empty() {
        "the command failed without an error message".to_string()
    } else {
        trimmed.to_string()
    }
}
