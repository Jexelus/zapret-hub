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

/// Runs a command with root privileges.
///
/// Tries passwordless `sudo -n` first and falls back to `pkexec`, so callers do
/// not leave a blocking polkit prompt in the background.
pub fn run_privileged<R: CommandRunner>(
    runner: &R,
    program: &str,
    args: &[&str],
) -> CommandOutcome {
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
    let result = run_privileged(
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
