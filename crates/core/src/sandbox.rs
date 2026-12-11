use crate::prelude::*;
use crate::*;

/// One target/protocol result from an isolated strategy run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxProbe {
    /// Strategy that was running during the probe.
    pub strategy_id: String,
    /// Display name of the target.
    pub target: String,
    /// Protocol that was probed.
    pub protocol: CheckProtocol,
    /// Probe classification.
    pub status: CheckStatus,
}

/// A line of output produced by `check/run-strategy.sh`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SandboxLine {
    /// One target/protocol result.
    Probe(SandboxProbe),
    /// The strategy could not be started inside the sandbox.
    StrategyFailed {
        /// Strategy id.
        strategy_id: String,
        /// Last line of the engine log.
        message: String,
    },
}

/// Parses the tab-separated output of `check/run-strategy.sh`.
pub fn parse_sandbox_output(text: &str) -> Vec<SandboxLine> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("probe") => {
                let Some(strategy_id) = fields.next() else {
                    continue;
                };
                let Some(target) = fields.next() else {
                    continue;
                };
                let Some(protocol) = fields.next().and_then(check_protocol_from_label) else {
                    continue;
                };
                let Some(status) = fields.next().and_then(check_status_from_label) else {
                    continue;
                };
                lines.push(SandboxLine::Probe(SandboxProbe {
                    strategy_id: strategy_id.to_string(),
                    target: target.to_string(),
                    protocol,
                    status,
                }));
            }
            Some("failed") => {
                let Some(strategy_id) = fields.next() else {
                    continue;
                };
                let message = fields.collect::<Vec<_>>().join("\t");
                lines.push(SandboxLine::StrategyFailed {
                    strategy_id: strategy_id.to_string(),
                    message,
                });
            }
            _ => {}
        }
    }
    lines
}

/// Successful result of `check/apply-strategy.sh`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyOutcome {
    /// Strategy that was installed.
    pub strategy_id: String,
    /// Backup of the previous config, if the script created one.
    pub backup: PathBuf,
}

/// Parses the tab-separated output of `check/apply-strategy.sh`.
///
/// The script prints `applied<TAB><id><TAB><backup>` on success and
/// `error<TAB><message>` on failure. Lines that are not result lines (for
/// example engine logs) are ignored.
pub fn parse_apply_output(text: &str) -> Result<ApplyOutcome, String> {
    let mut error = None;
    for line in text.lines() {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("applied") => {
                let strategy_id = fields.next().unwrap_or("").to_string();
                if strategy_id.is_empty() {
                    error.get_or_insert_with(|| {
                        "apply output is missing the strategy id".to_string()
                    });
                    continue;
                }
                let backup = fields.next().unwrap_or("").to_string();
                return Ok(ApplyOutcome {
                    strategy_id,
                    backup: PathBuf::from(backup),
                });
            }
            Some("error") => {
                let message = fields.collect::<Vec<_>>().join("\t");
                error.get_or_insert_with(|| {
                    if message.is_empty() {
                        "apply failed".to_string()
                    } else {
                        message
                    }
                });
            }
            _ => {}
        }
    }
    Err(error.unwrap_or_else(|| "apply script produced no result".to_string()))
}

fn check_protocol_from_label(label: &str) -> Option<CheckProtocol> {
    CheckProtocol::ALL
        .into_iter()
        .find(|protocol| protocol.label() == label)
}

fn check_status_from_label(label: &str) -> Option<CheckStatus> {
    match label {
        "OK" => Some(CheckStatus::Ok),
        "SSL" => Some(CheckStatus::Ssl),
        "UNSUP" => Some(CheckStatus::Unsupported),
        "ERROR" => Some(CheckStatus::Error),
        _ => None,
    }
}

/// Prepared inputs for an isolated strategy run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxInputs {
    /// Directory with `order.txt`, `targets.tsv`, `<id>.args` and `engine/`.
    pub dir: PathBuf,
    /// Engine copy whose paths are used by the expanded strategy arguments.
    pub engine: Engine,
    /// Strategies that have an args file, in check order.
    pub strategy_ids: Vec<String>,
}
fn write_check_targets(targets: &[CheckTarget], path: &Path) -> Result<(), String> {
    let mut targets_text = String::new();
    for target in targets {
        let Some(url) = &target.url else {
            continue;
        };
        if url.chars().any(|ch| ch == '\n' || ch == '\t') {
            continue;
        }
        let name = target.name.replace(['\n', '\t'], " ");
        targets_text.push_str(&name);
        targets_text.push('\t');
        targets_text.push_str(url);
        targets_text.push('\n');
    }
    if targets_text.is_empty() {
        return Err("no URL targets to check".to_string());
    }
    std::fs::write(path, targets_text).map_err(|err| err.to_string())
}

fn write_check_order(
    engine: &Engine,
    strategies: &[Strategy],
    dir: &Path,
) -> Result<Vec<String>, String> {
    let mut order = String::new();
    let mut ids = Vec::new();
    for strategy in strategies {
        if write_strategy_args(dir, strategy, engine).is_err() {
            continue;
        }
        order.push_str(&strategy.id);
        order.push('\n');
        ids.push(strategy.id.clone());
    }
    if ids.is_empty() {
        return Err("no strategies to check".to_string());
    }
    std::fs::write(dir.join("order.txt"), order).map_err(|err| err.to_string())?;
    Ok(ids)
}

/// Copies the engine runtime and writes the sandbox input files.
///
/// Strategy arguments are written one per line, which the script reads into its
/// argv without shell evaluation.
pub fn prepare_sandbox(
    engine: &Engine,
    strategies: &[Strategy],
    targets: &[CheckTarget],
    dir: &Path,
) -> Result<SandboxInputs, String> {
    if engine.platform != Platform::Linux {
        return Err("isolated strategy checks are only supported on Linux".to_string());
    }

    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    set_unix_mode(dir, 0o755);
    let sandbox = copy_engine_runtime(engine, &dir.join("engine"))?;

    write_check_targets(targets, &dir.join("targets.tsv"))?;
    let ids = write_check_order(&sandbox, strategies, dir)?;

    Ok(SandboxInputs {
        dir: dir.to_path_buf(),
        engine: sandbox,
        strategy_ids: ids,
    })
}

/// Writes the inputs for a Windows check without copying the engine.
///
/// The strategy arguments are expanded against the bundle, so the temporary
/// winws2 process uses the same Lua helpers and lists as the service.
pub fn prepare_windows_check(
    engine: &Engine,
    strategies: &[Strategy],
    targets: &[CheckTarget],
    dir: &Path,
) -> Result<SandboxInputs, String> {
    if engine.platform != Platform::Windows {
        return Err("Windows strategy checks need a Windows engine".to_string());
    }

    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    write_check_targets(targets, &dir.join("targets.tsv"))?;
    let ids = write_check_order(engine, strategies, dir)?;

    Ok(SandboxInputs {
        dir: dir.to_path_buf(),
        engine: engine.clone(),
        strategy_ids: ids,
    })
}

/// Command that runs the elevated Windows check script.
pub fn windows_check_command(
    engine: &Engine,
    workdir: &Path,
    timeout_secs: u64,
) -> (String, Vec<String>) {
    let script = engine.check_dir().join("run-strategy.ps1");
    (
        "powershell.exe".to_string(),
        vec![
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script.to_string_lossy().into_owned(),
            "-WorkDir".to_string(),
            workdir.to_string_lossy().into_owned(),
            "-Binary".to_string(),
            engine.binary.to_string_lossy().into_owned(),
            "-TimeoutSeconds".to_string(),
            timeout_secs.max(1).to_string(),
            "-ServiceName".to_string(),
            engine.service.clone(),
        ],
    )
}

/// Runs the elevated Windows strategy check and parses its result file.
///
/// The script temporarily stops the zapret service, starts every preset as a
/// winws2 process, probes the targets and restores the service. Results are
/// read from `results.tsv` so the PowerShell console encoding does not matter.
pub fn run_windows_check<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    workdir: &Path,
) -> Result<Vec<SandboxLine>, String> {
    let (program, args) = windows_check_command(engine, workdir, CHECK_TIMEOUT_SECS);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = run_privileged_on(Platform::Windows, runner, &program, &args);

    let results = std::fs::read_to_string(workdir.join("results.tsv"))
        .ok()
        .or_else(|| (!outcome.stdout.is_empty()).then_some(outcome.stdout.clone()))
        .unwrap_or_default();
    let results = results.trim_start_matches('\u{feff}');
    let lines = parse_sandbox_output(results);
    if let Some(SandboxLine::StrategyFailed { message, .. }) = lines.iter().find(|line| {
        matches!(
            line,
            SandboxLine::StrategyFailed { strategy_id, .. } if strategy_id == "*"
        )
    }) {
        return Err(message.clone());
    }
    if !lines.is_empty() || outcome.success {
        return Ok(lines);
    }

    let message = last_line(&outcome.stderr)
        .or_else(|| last_line(&outcome.stdout))
        .unwrap_or_else(|| "Windows strategy check failed".to_string());
    Err(explain_failure(&message))
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}
