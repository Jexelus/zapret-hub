use super::common::*;
use super::*;
use crate::command::run_privileged_script_at;

#[test]
fn service_actions_have_stable_verbs_and_labels() {
    assert_eq!(
        ServiceAction::ALL.map(ServiceAction::verb),
        ["start", "stop", "restart"]
    );
    assert_eq!(
        ServiceAction::ALL.map(|action| action.past_tense(Language::English)),
        ["Started", "Stopped", "Restarted"]
    );
    assert_eq!(
        ServiceAction::ALL.map(|action| action.past_tense(Language::Russian)),
        ["Запущено", "Остановлено", "Перезапущено"]
    );
    assert_eq!(ServiceAction::Start.label(Language::English), "Start");
    assert_eq!(ServiceAction::Start.label(Language::Russian), "Запустить");
    assert_eq!(ServiceAction::Stop.label(Language::Russian), "Остановить");
    assert_eq!(
        ServiceAction::Restart.label(Language::Russian),
        "Перезапустить"
    );
    assert_eq!(ServiceAction::Stop.id(), "service-stop");
    assert_eq!(ServiceAction::Restart.id(), "service-restart");
}

#[test]
fn control_service_runs_systemctl_on_the_engine_unit() {
    let runner = successful_runner();
    let outcome = control_service(&runner, &Engine::default(), ServiceAction::Restart);

    assert!(outcome.success);
    assert_eq!(outcome.service, "zapret2");
    assert_eq!(outcome.summary(Language::English), "Restarted zapret2");
    assert_eq!(outcome.summary(Language::Russian), "Перезапущено zapret2");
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
    assert_eq!(outcome.summary(Language::English), "Started custom-service");
    assert_eq!(
        outcome.summary(Language::Russian),
        "Запущено custom-service"
    );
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
        outcome.summary(Language::English),
        "Cannot stop zapret2: permission denied — authenticate with polkit"
    );
    assert_eq!(
        outcome.summary(Language::Russian),
        "Не удалось остановить zapret2: доступ запрещён — авторизуйтесь через polkit"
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
    let outcome = control_service_privileged(&fallback, &Engine::default(), ServiceAction::Restart);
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
fn windows_service_actions_use_sc_commands() {
    assert_eq!(
        ServiceAction::Start.windows_commands("zapret"),
        vec![vec!["start".to_string(), "zapret".to_string()]]
    );
    assert_eq!(
        ServiceAction::Restart.windows_commands("zapret"),
        vec![
            vec!["stop".to_string(), "zapret".to_string()],
            vec!["start".to_string(), "zapret".to_string()],
        ]
    );
}

#[test]
fn windows_control_runs_sc_for_every_step() {
    let runner = successful_runner();
    let outcome = control_service(&runner, &windows_engine(), ServiceAction::Restart);

    assert!(outcome.success);
    assert_eq!(outcome.service, "zapret");
    assert_eq!(outcome.summary(Language::English), "Restarted zapret");
    assert_eq!(
        runner.calls.borrow().as_slice(),
        &[
            (
                "sc.exe".to_string(),
                vec!["stop".to_string(), "zapret".to_string()],
            ),
            (
                "sc.exe".to_string(),
                vec!["start".to_string(), "zapret".to_string()],
            ),
        ]
    );
}

#[test]
fn windows_control_reports_the_first_failure() {
    let runner = failing_runner("Access is denied.\n");
    let outcome = control_service(&runner, &windows_engine(), ServiceAction::Start);

    assert!(!outcome.success);
    assert_eq!(
        outcome.summary(Language::English),
        "Cannot start zapret: permission denied — run as administrator"
    );
    assert_eq!(
        outcome.summary(Language::Russian),
        "Не удалось запустить zapret: доступ запрещён — запустите от имени администратора"
    );
}

#[test]
fn windows_privileged_control_uses_powershell_runas() {
    let runner = successful_runner();
    let outcome = control_service_privileged(&runner, &windows_engine(), ServiceAction::Stop);

    assert!(outcome.success);
    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "powershell.exe");
    assert_eq!(
        calls[0].1,
        vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string(),
            windows_elevated_script("sc.exe", &["stop", "zapret"]),
        ]
    );
}

#[test]
fn windows_privileged_restart_uses_one_elevated_net_command() {
    let runner = successful_runner();
    let outcome = control_service_privileged(&runner, &windows_engine(), ServiceAction::Restart);

    assert!(outcome.success);
    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "powershell.exe");
    assert_eq!(
        &calls[0].1[..3],
        &["-NoProfile", "-NonInteractive", "-Command"]
    );
    let script = &calls[0].1[3];
    assert!(script.contains("'cmd.exe'"));
    assert!(script.contains("'net stop zapret & net start zapret'"));
}

#[test]
fn windows_elevated_script_quotes_arguments_and_forwards_the_exit_code() {
    assert_eq!(
        windows_elevated_script("sc.exe", &["start", "zapret"]),
        "$ErrorActionPreference = 'Stop'; $p = Start-Process -FilePath 'sc.exe' -ArgumentList @('start','zapret') -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode"
    );
    assert_eq!(
        windows_elevated_script("it's.exe", &[]),
        "$ErrorActionPreference = 'Stop'; $p = Start-Process -FilePath 'it''s.exe' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode"
    );
}

#[test]
fn powershell_encoded_command_uses_utf16_base64() {
    assert_eq!(encode_powershell_command("echo hi"), "ZQBjAGgAbwAgAGgAaQA=");
}

#[test]
fn elevated_script_output_is_read_back_from_the_log() {
    struct LoggingRunner {
        log: PathBuf,
    }

    impl CommandRunner for LoggingRunner {
        fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
            None
        }

        fn run(&self, _: &str, _: &[&str]) -> CommandOutcome {
            // PowerShell 5.1 `*>` writes UTF-16LE with a BOM.
            let mut bytes = vec![0xFF, 0xFE];
            for unit in "System error 5. Access is denied.".encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            std::fs::write(&self.log, bytes).unwrap();
            CommandOutcome {
                success: false,
                stderr: String::new(),
                ..Default::default()
            }
        }
    }

    let log = std::env::temp_dir().join(format!(
        "zapret-hub-test-elevated-{}.log",
        std::process::id()
    ));
    let runner = LoggingRunner { log: log.clone() };
    let outcome = run_privileged_script_at(&runner, "exit 1", &log);

    assert!(!outcome.success);
    assert_eq!(outcome.stderr, "System error 5. Access is denied.");
    assert!(!log.exists(), "the temporary log is removed after reading");
}

#[test]
fn elevated_script_uses_encoded_command() {
    let log = std::env::temp_dir().join(format!(
        "zapret-hub-test-encoded-{}.log",
        std::process::id()
    ));
    let runner = successful_runner();
    let _ = run_privileged_script_at(&runner, "exit 0", &log);

    let calls = runner.calls.borrow();
    let script = calls[0].1.last().unwrap();
    assert!(script.contains("'-EncodedCommand'"));
    assert!(!script.contains("'-Command'"));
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
    assert_eq!(
        explain_failure("Access is denied."),
        "permission denied — run as administrator"
    );
}

#[test]
fn default_run_reports_success_from_stdout() {
    let present = |_: &str, _: &[&str]| Some("ok".to_string());
    let absent = |_: &str, _: &[&str]| None;

    assert!(present.run("tool", &[]).success);
    assert!(!absent.run("tool", &[]).success);
}

#[cfg(unix)]
#[test]
fn stream_command_delivers_lines_before_the_process_exits() {
    let started = std::time::Instant::now();
    let mut first_at = None;
    let mut lines = Vec::new();
    let outcome = stream_command(
        "sh",
        &["-c", "printf 'one\\n'; sleep 2; printf 'two\\n'"],
        |line| {
            if first_at.is_none() {
                first_at = Some(started.elapsed());
            }
            lines.push(line.to_string());
        },
    )
    .unwrap();

    let first_at = first_at.expect("first line");
    assert!(
        first_at < Duration::from_millis(1500),
        "the first line must arrive while the command is still running"
    );
    assert_eq!(lines, ["one", "two"]);
    assert!(outcome.success);
    assert!(outcome.stderr.is_empty());
}

#[cfg(unix)]
#[test]
fn stream_command_captures_stderr_and_exit_status() {
    let mut lines = Vec::new();
    let outcome = stream_command("sh", &["-c", "echo out; echo err >&2; exit 3"], |line| {
        lines.push(line.to_string())
    })
    .unwrap();

    assert_eq!(lines, ["out"]);
    assert!(!outcome.success);
    assert!(!outcome.cancelled);
    assert!(outcome.stderr.contains("err"));
}

#[test]
fn stream_command_reports_spawn_failures() {
    let error = stream_command("zapret-hub-definitely-missing-binary", &[], |_| {}).unwrap_err();
    assert!(error.contains("zapret-hub-definitely-missing-binary"));
}

#[test]
fn cancel_token_is_shared_between_clones() {
    let token = CancelToken::new();
    let clone = token.clone();
    assert!(!token.is_cancelled());
    clone.cancel();
    assert!(token.is_cancelled());
    assert!(clone.is_cancelled());
    token.reset();
    assert!(!clone.is_cancelled());

    let other = CancelToken::new();
    clone.cancel();
    assert!(!other.is_cancelled());
}

#[test]
fn cancellable_stream_skips_spawn_when_already_cancelled() {
    let token = CancelToken::new();
    token.cancel();
    let outcome =
        stream_command_cancellable("zapret-hub-definitely-missing-binary", &[], &token, |_| {
            panic!("no lines expected")
        })
        .unwrap();

    assert!(outcome.cancelled);
    assert!(!outcome.success);
}

#[cfg(unix)]
#[test]
fn cancellable_stream_stops_the_process_when_cancelled_from_a_line() {
    let token = CancelToken::new();
    let trigger = token.clone();
    let started = std::time::Instant::now();
    let mut lines = Vec::new();
    let outcome =
        stream_command_cancellable("sh", &["-c", "printf 'one\\n'; sleep 30"], &token, |line| {
            lines.push(line.to_string());
            trigger.cancel();
        })
        .unwrap();

    assert!(outcome.cancelled);
    assert!(!outcome.success);
    assert_eq!(lines, ["one"]);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "cancellation took {:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn cancellable_stream_stops_a_quiet_process_from_another_thread() {
    let token = CancelToken::new();
    let trigger = token.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        trigger.cancel();
    });
    let started = std::time::Instant::now();
    let outcome = stream_command_cancellable("sh", &["-c", "sleep 30"], &token, |_| {}).unwrap();

    assert!(outcome.cancelled);
    assert!(!outcome.success);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "cancellation took {:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn cancellable_stream_keeps_working_without_cancellation() {
    let token = CancelToken::new();
    let mut lines = Vec::new();
    let outcome = stream_command_cancellable(
        "sh",
        &["-c", "printf 'first\\n'; printf 'second\\n'"],
        &token,
        |line| lines.push(line.to_string()),
    )
    .unwrap();

    assert!(!outcome.cancelled);
    assert!(outcome.success);
    assert_eq!(lines, ["first", "second"]);
}
