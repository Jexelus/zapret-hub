use crate::app::prelude::*;
use crate::app::*;

use std::time::Duration;

pub(crate) fn load_check_targets(engine: &Engine) -> Vec<CheckTarget> {
    std::fs::read_to_string(engine.check_dir().join("targets.txt"))
        .ok()
        .map(|text| parse_check_targets(&text))
        .filter(|targets| !targets.is_empty())
        .unwrap_or_else(|| parse_check_targets(FALLBACK_TARGETS))
}

pub(crate) fn run_target(target: &CheckTarget) -> TargetRow {
    let runner = SystemCommands;
    let status = |protocol| {
        probe_target(&runner, target, protocol, CHECK_TIMEOUT_SECS).map(|probe| probe.status)
    };

    TargetRow {
        name: target.name.clone(),
        http: status(CheckProtocol::Http11),
        tls12: status(CheckProtocol::Tls12),
        tls13: status(CheckProtocol::Tls13),
        ping: target.ping.as_deref().map(|host| probe_ping(&runner, host)),
    }
}

fn temp_work_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ))
}

/// Events streamed from a running strategy check.
pub(crate) enum SandboxEvent {
    /// Inputs are ready; each strategy will produce at most this many probes.
    Started { probes_per_strategy: usize },
    /// One result line produced by the check script.
    Line(SandboxLine),
    /// The whole run failed before per-strategy results were produced.
    Failed(String),
    /// The user cancelled the run.
    Cancelled,
    /// No more events follow.
    Finished,
}

/// Runs every requested preset and streams results as they arrive.
///
/// Both check scripts already produce one result record per line while they
/// work; forwarding those records lets the UI finish each strategy card
/// independently instead of waiting for the whole batch. Setting `cancel`
/// stops the running check script and emits [`SandboxEvent::Cancelled`]
pub(crate) fn run_sandbox_streaming(
    engine: Engine,
    strategies: Vec<Strategy>,
    targets: Vec<CheckTarget>,
    events: async_channel::Sender<SandboxEvent>,
    language: Language,
    cancel: CancelToken,
) {
    let probes_per_strategy = targets
        .iter()
        .filter(|target| {
            target
                .url
                .as_ref()
                .is_some_and(|url| !url.chars().any(|ch| ch == '\n' || ch == '\t'))
        })
        .count()
        * CheckProtocol::ALL.len();

    let result = if engine.platform == Platform::Windows {
        run_windows_check_streaming(
            &engine,
            &strategies,
            &targets,
            probes_per_strategy,
            &events,
            language,
            &cancel,
        )
    } else {
        run_linux_check_streaming(
            &engine,
            &strategies,
            &targets,
            probes_per_strategy,
            &events,
            language,
            &cancel,
        )
    };
    if cancel.is_cancelled() {
        let _ = events.send_blocking(SandboxEvent::Cancelled);
    } else {
        if let Err(err) = result {
            let _ = events.send_blocking(SandboxEvent::Failed(err));
        }
        let _ = events.send_blocking(SandboxEvent::Finished);
    }
}

fn run_linux_check_streaming(
    engine: &Engine,
    strategies: &[Strategy],
    targets: &[CheckTarget],
    probes_per_strategy: usize,
    events: &async_channel::Sender<SandboxEvent>,
    language: Language,
    cancel: &CancelToken,
) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Ok(());
    }
    let script = engine.check_dir().join("run-strategy.sh");
    if !script.is_file() {
        return Err(match language {
            Language::English => format!("check script not found: {}", script.display()),
            Language::Russian => format!("скрипт проверки не найден: {}", script.display()),
        });
    }

    let dir = temp_work_dir("zapret-hub-check");
    let inputs = match prepare_sandbox(engine, strategies, targets, &dir) {
        Ok(inputs) => inputs,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(err);
        }
    };
    if cancel.is_cancelled() {
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(());
    }
    let _ = events.send_blocking(SandboxEvent::Started {
        probes_per_strategy,
    });

    let script = script.to_string_lossy().into_owned();
    let workdir = inputs.dir.to_string_lossy().into_owned();
    let binary = inputs.engine.binary.to_string_lossy().into_owned();
    let timeout = CHECK_TIMEOUT_SECS.to_string();
    let base = [
        "sh",
        script.as_str(),
        workdir.as_str(),
        binary.as_str(),
        timeout.as_str(),
    ];
    let result = stream_linux_privileged(&base, events, language, cancel);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

struct StreamOutcome {
    success: bool,
    saw_lines: bool,
    stderr: String,
    cancelled: bool,
}

/// Tries passwordless sudo first, then falls back to pkexec when no result
/// lines were produced (for example when sudo requires a password).
fn stream_linux_privileged(
    base: &[&str],
    events: &async_channel::Sender<SandboxEvent>,
    language: Language,
    cancel: &CancelToken,
) -> Result<(), String> {
    let mut sudo_args = Vec::with_capacity(base.len() + 1);
    sudo_args.push("-n");
    sudo_args.extend_from_slice(base);

    let first = match stream_process("sudo", &sudo_args, events, cancel) {
        Ok(outcome) => outcome,
        Err(_) => {
            if cancel.is_cancelled() {
                return Ok(());
            }
            return stream_process("pkexec", base, events, cancel)
                .and_then(|outcome| check_stream(outcome, language));
        }
    };
    if cancel.is_cancelled() || first.cancelled {
        return Ok(());
    }
    if first.success || first.saw_lines {
        return check_stream(first, language);
    }
    stream_process("pkexec", base, events, cancel)
        .and_then(|outcome| check_stream(outcome, language))
}

fn check_stream(outcome: StreamOutcome, language: Language) -> Result<(), String> {
    if outcome.cancelled {
        return Ok(());
    }
    if outcome.success || outcome.saw_lines {
        Ok(())
    } else {
        let message = last_line(&outcome.stderr).unwrap_or_else(|| {
            language
                .pick("isolated check failed", "изолированная проверка не удалась")
                .to_string()
        });
        Err(explain_failure(&message))
    }
}

/// Spawns a command and forwards parsed result lines from its stdout.
fn stream_process(
    program: &str,
    args: &[&str],
    events: &async_channel::Sender<SandboxEvent>,
    cancel: &CancelToken,
) -> Result<StreamOutcome, String> {
    let mut saw_lines = false;
    let outcome = stream_command_cancellable(program, args, cancel, |line| {
        if cancel.is_cancelled() {
            return;
        }
        if let Some(parsed) = parse_sandbox_line(line) {
            saw_lines = true;
            let _ = events.send_blocking(SandboxEvent::Line(parsed));
        }
    })?;
    Ok(StreamOutcome {
        success: outcome.success,
        saw_lines,
        stderr: outcome.stderr,
        cancelled: outcome.cancelled,
    })
}

fn run_windows_check_streaming(
    engine: &Engine,
    strategies: &[Strategy],
    targets: &[CheckTarget],
    probes_per_strategy: usize,
    events: &async_channel::Sender<SandboxEvent>,
    language: Language,
    cancel: &CancelToken,
) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Ok(());
    }
    let script = engine.check_dir().join("run-strategy.ps1");
    if !script.is_file() {
        return Err(match language {
            Language::English => format!("check script not found: {}", script.display()),
            Language::Russian => format!("скрипт проверки не найден: {}", script.display()),
        });
    }

    let dir = temp_work_dir("zapret-hub-check");
    let inputs = match prepare_windows_check(engine, strategies, targets, &dir) {
        Ok(inputs) => inputs,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(err);
        }
    };
    if cancel.is_cancelled() {
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(());
    }
    let _ = events.send_blocking(SandboxEvent::Started {
        probes_per_strategy,
    });

    // The elevated script appends results.tsv while it works, so the check can
    // run on a worker thread and its results can be polled concurrently.
    let results = inputs.dir.join("results.tsv");
    let worker_engine = engine.clone();
    let worker_dir = inputs.dir.clone();
    let worker =
        std::thread::spawn(move || run_windows_check(&SystemCommands, &worker_engine, &worker_dir));

    let mut offset = 0usize;
    let mut saw_lines = false;
    let mut saw_global = false;
    let mut cancelled = false;
    loop {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }
        for line in read_complete_result_lines(&results, &mut offset) {
            emit_stream_line(&line, events, &mut saw_lines, &mut saw_global);
        }
        if worker.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if cancelled {
        // The elevated PowerShell script cannot be signalled from here; let it
        // restore the service and clean the temporary directory afterwards.
        let cleanup_dir = dir.clone();
        std::thread::spawn(move || {
            let _ = worker.join();
            let _ = std::fs::remove_dir_all(&cleanup_dir);
        });
        return Ok(());
    }
    for line in read_complete_result_lines(&results, &mut offset) {
        emit_stream_line(&line, events, &mut saw_lines, &mut saw_global);
    }

    let result = worker.join().map_err(|_| {
        language
            .pick(
                "strategy check thread panicked",
                "поток проверки стратегий аварийно завершился",
            )
            .to_string()
    })?;
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(lines) => {
            if !saw_lines {
                for line in lines {
                    let _ = events.send_blocking(SandboxEvent::Line(line));
                }
            }
            Ok(())
        }
        Err(_) if saw_global => Ok(()),
        Err(err) if saw_lines => {
            let _ = events.send_blocking(SandboxEvent::Failed(err));
            Ok(())
        }
        Err(err) => Err(err),
    }
}

fn emit_stream_line(
    line: &str,
    events: &async_channel::Sender<SandboxEvent>,
    saw_lines: &mut bool,
    saw_global: &mut bool,
) {
    if let Some(parsed) = parse_sandbox_line(line) {
        *saw_lines = true;
        if matches!(&parsed, SandboxLine::StrategyFailed { strategy_id, .. } if strategy_id == "*")
        {
            *saw_global = true;
        }
        let _ = events.send_blocking(SandboxEvent::Line(parsed));
    }
}

/// Reads only newline-terminated lines appended to `path` since the last call.
fn read_complete_result_lines(path: &Path, offset: &mut usize) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Some(rest) = text.get(*offset..) else {
        *offset = text.len();
        return Vec::new();
    };

    let mut lines = Vec::new();
    let mut consumed = 0;
    for part in rest.split_inclusive('\n') {
        if !part.ends_with('\n') {
            break;
        }
        lines.push(part.trim_end_matches(['\r', '\n']).to_string());
        consumed += part.len();
    }
    *offset += consumed;
    lines
}

pub(crate) fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}
pub(crate) fn apply_strategy_blocking(
    engine: Engine,
    strategy: Strategy,
    language: Language,
) -> Result<String, String> {
    if engine.platform == Platform::Windows {
        return apply_windows_strategy(
            &SystemCommands,
            &windows_service_engine(&engine),
            &strategy,
        );
    }

    let script = engine.check_dir().join("apply-strategy.sh");
    if !script.is_file() {
        return Err(match language {
            Language::English => format!("apply script not found: {}", script.display()),
            Language::Russian => format!("скрипт применения не найден: {}", script.display()),
        });
    }

    let install_root = strategy_install_root(&engine);
    let system_bin_dir = system_binary_dir(&engine);

    let dir = temp_work_dir("zapret-hub-apply");

    let result = (|| {
        let sandbox = copy_engine_runtime(&engine, &dir.join("engine"))?;
        let installed = engine_at_root(&engine, &install_root);
        write_strategy_args(&dir, &strategy, &installed)?;

        let script_arg = script.to_string_lossy().into_owned();
        let workdir = dir.to_string_lossy().into_owned();
        let sandbox_arg = sandbox.root.to_string_lossy().into_owned();
        let install_arg = install_root.to_string_lossy().into_owned();
        let config_arg = engine.config.to_string_lossy().into_owned();
        let service_arg = engine.service.clone();
        let bin_arg = system_bin_dir.to_string_lossy().into_owned();
        let process_arg = engine.process.clone();
        let base = vec![
            "sh",
            script_arg.as_str(),
            workdir.as_str(),
            strategy.id.as_str(),
            sandbox_arg.as_str(),
            install_arg.as_str(),
            config_arg.as_str(),
            service_arg.as_str(),
            bin_arg.as_str(),
            process_arg.as_str(),
        ];

        let mut sudo_args = vec!["-n"];
        sudo_args.extend(base.iter().copied());
        let mut outcome = SystemCommands.run("sudo", &sudo_args);
        if !outcome.success {
            outcome = SystemCommands.run("pkexec", &base);
        }

        match parse_apply_output(&outcome.stdout) {
            Ok(apply) => Ok(apply.strategy_id),
            Err(message) => {
                if outcome.success {
                    Err(message)
                } else {
                    Err(last_line(&outcome.stderr).unwrap_or(message))
                }
            }
        }
    })();

    let _ = std::fs::remove_dir_all(&dir);
    result
}

pub(crate) fn push_log(log: &Arc<Mutex<LogBuffer>>, line: impl Into<String>) {
    if let Ok(mut log) = log.lock() {
        log.push(line);
    }
}

pub(crate) fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    log: Arc<Mutex<LogBuffer>>,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else {
                break;
            };
            push_log(&log, line);
        }
    });
}

pub(crate) fn run_tg_setup(
    venv: &Path,
    bundle: &Path,
    log: &Arc<Mutex<LogBuffer>>,
    language: Language,
) -> Result<(), String> {
    let use_uv = quiet_command("uv")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    for command in tg_proxy_setup_commands(venv, bundle, use_uv) {
        let (program, args) = command.split_first().ok_or_else(|| {
            language
                .pick("empty setup command", "пустая команда установки")
                .to_string()
        })?;
        push_log(log, format!("$ {program} {}", args.join(" ")));
        let output = quiet_command(program)
            .args(args)
            .output()
            .map_err(|err| format!("{program}: {err}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        for line in stdout.lines().chain(stderr.lines()) {
            push_log(log, line.to_string());
        }
        if !output.status.success() {
            return Err(format!("{program} failed ({})", output.status));
        }
    }
    Ok(())
}
