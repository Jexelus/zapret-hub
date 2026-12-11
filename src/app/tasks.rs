use crate::app::prelude::*;
use crate::app::*;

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

/// Runs a strategy check: the Linux sandbox script or the elevated Windows
/// script that temporarily stops the service.
pub(crate) fn run_sandbox_blocking(
    engine: Engine,
    strategies: Vec<Strategy>,
    targets: Vec<CheckTarget>,
) -> Result<Vec<SandboxLine>, String> {
    if engine.platform == Platform::Windows {
        let script = engine.check_dir().join("run-strategy.ps1");
        if !script.is_file() {
            return Err(format!("check script not found: {}", script.display()));
        }

        let dir = temp_work_dir("zapret-hub-check");
        let inputs = match prepare_windows_check(&engine, &strategies, &targets, &dir) {
            Ok(inputs) => inputs,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(err);
            }
        };
        let result = run_windows_check(&SystemCommands, &engine, &inputs.dir);
        let _ = std::fs::remove_dir_all(&dir);
        return result;
    }

    let script = engine.check_dir().join("run-strategy.sh");
    if !script.is_file() {
        return Err(format!("check script not found: {}", script.display()));
    }

    let dir = temp_work_dir("zapret-hub-check");

    let inputs = match prepare_sandbox(&engine, &strategies, &targets, &dir) {
        Ok(inputs) => inputs,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(err);
        }
    };

    let script_arg = script.to_string_lossy().into_owned();
    let workdir = inputs.dir.to_string_lossy().into_owned();
    let binary = inputs.engine.binary.to_string_lossy().into_owned();
    let timeout = CHECK_TIMEOUT_SECS.to_string();
    let base = vec![
        "sh",
        script_arg.as_str(),
        workdir.as_str(),
        binary.as_str(),
        timeout.as_str(),
    ];

    let mut sudo_args = vec!["-n"];
    sudo_args.extend(base.iter().copied());
    let mut outcome = SystemCommands.run("sudo", &sudo_args);
    if !outcome.success {
        outcome = SystemCommands.run("pkexec", &base);
    }
    let _ = std::fs::remove_dir_all(&dir);

    if outcome.success {
        Ok(parse_sandbox_output(&outcome.stdout))
    } else {
        Err(last_line(&outcome.stderr)
            .or_else(|| last_line(&outcome.stdout))
            .unwrap_or_else(|| "isolated check failed".to_string()))
    }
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
        return Err(format!("apply script not found: {}", script.display()));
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
) -> Result<(), String> {
    let use_uv = quiet_command("uv")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    for command in tg_proxy_setup_commands(venv, bundle, use_uv) {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| "empty setup command".to_string())?;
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
