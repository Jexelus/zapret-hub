use crate::prelude::*;
use crate::*;

/// Strategy written into a freshly generated config.
pub const DEFAULT_INSTALL_STRATEGY: &str = "flowseal-general-alt";

/// Which parts of a system zapret2 installation are present.
///
/// On Linux the fields check `nfqws2`, the config, the `ipset/` helpers used by
/// the firewall rules and the systemd unit. On Windows they check `winws2`, the
/// strategy record and the WinDivert files that must sit next to the binary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemInstall {
    /// The engine binary exists (`/opt/zapret2/nfq2/nfqws2` or `winws2.exe`).
    pub binary: bool,
    /// The Linux config or the Windows strategy record exists.
    pub config: bool,
    /// A `zapret2.service` unit exists, or the WinDivert DLL/driver do.
    pub unit: bool,
    /// The Linux `ipset/create_ipset.sh` helper exists (always true on Windows).
    ///
    /// Without it the init script cannot create the `nozapret` nft set and the
    /// firewall jump rules are never installed, so traffic is not bypassed.
    pub ipset_helpers: bool,
}

impl SystemInstall {
    /// Whether the engine, its config, the ipset helpers and the unit are present.
    pub fn is_complete(&self) -> bool {
        self.binary && self.config && self.unit && self.ipset_helpers
    }
}

/// Directory where the installed service keeps its init scripts and config.
pub fn system_base_dir(engine: &Engine) -> PathBuf {
    engine
        .config
        .parent()
        .unwrap_or_else(|| Path::new("/opt"))
        .to_path_buf()
}

/// Directory where the installed service expects `nfqws2`.
pub fn system_binary_target(engine: &Engine) -> PathBuf {
    system_base_dir(engine).join("nfq2")
}

/// Systemd unit search directories, in `systemd` lookup order.
pub fn systemd_unit_dirs() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/etc/systemd/system"),
        PathBuf::from("/usr/local/lib/systemd/system"),
        PathBuf::from("/usr/lib/systemd/system"),
        PathBuf::from("/lib/systemd/system"),
    ]
}

/// Checks the three parts of the system installation used by the UI.
pub fn system_install_state(engine: &Engine) -> SystemInstall {
    match engine.platform {
        Platform::Linux => system_install_state_at(
            engine,
            &system_binary_target(engine),
            &engine.config,
            &systemd_unit_dirs(),
        ),
        Platform::Windows => {
            windows_install_state(&windows_installed_engine(&windows_install_root()))
        }
    }
}

/// Folder shown in Settings for the loaded engine layout.
///
/// After a service installation this is the persistent install root; before
/// that it is the loaded bundle (next to the executable or in the temporary
/// download directory).
pub fn engine_folder(engine: &Engine, installed: bool) -> PathBuf {
    if !installed {
        return engine.root.clone();
    }
    match engine.platform {
        Platform::Windows => windows_install_root(),
        Platform::Linux => Engine::system_zapret2().root,
    }
}

/// Strategies directory next to [`engine_folder`].
pub fn strategy_folder(engine: &Engine, installed: bool) -> PathBuf {
    engine_folder(engine, installed).join("strategies")
}

/// Persistent root used by the Windows `zapret` service.
pub fn windows_install_root() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("zapret")
}

/// Engine layout for a Windows service installed at `root`.
///
/// The strategy record stays in the per-user data directory, matching the
/// bundled manifest, while the binaries and data files live under `root`.
pub fn windows_installed_engine_at(root: &Path, config: &Path) -> Engine {
    let mut engine = Engine::system_winws_at(root.to_path_buf());
    engine.config = config.to_path_buf();
    engine
}

/// [`windows_installed_engine_at`] with the current user's strategy record.
pub fn windows_installed_engine(root: &Path) -> Engine {
    let config = crate::paths::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("strategy.args");
    windows_installed_engine_at(root, &config)
}

/// Engine that the Windows service is actually configured to run.
///
/// A standalone executable downloads its bundle into the temporary directory.
/// Once the service is installed in `%ProgramData%\zapret`, service operations
/// must target that persistent copy; otherwise applying a strategy would point
/// the service back at the temporary download.
pub fn windows_service_engine(engine: &Engine) -> Engine {
    let installed = windows_installed_engine(&windows_install_root());
    if installed.root != engine.root && installed.binary.is_file() {
        installed
    } else {
        engine.clone()
    }
}

/// Checks the Windows bundle, its strategy record and the WinDivert files.
pub fn windows_install_state(engine: &Engine) -> SystemInstall {
    let dir = engine.binary.parent();
    SystemInstall {
        binary: engine.binary.is_file(),
        config: engine.config.is_file(),
        unit: dir.is_some_and(|dir| {
            dir.join("WinDivert.dll").is_file() && dir.join("WinDivert64.sys").is_file()
        }),
        // ipset helpers are a Linux-only part of the firewall setup.
        ipset_helpers: true,
    }
}

/// Same as [`system_install_state`] with injectable paths for tests.
pub fn system_install_state_at(
    engine: &Engine,
    binary_dir: &Path,
    config: &Path,
    unit_dirs: &[PathBuf],
) -> SystemInstall {
    let unit_name = format!("{}.service", engine.service);
    let base = config.parent().unwrap_or_else(|| Path::new("/"));
    SystemInstall {
        binary: binary_dir.join("nfqws2").is_file(),
        config: config.is_file(),
        unit: unit_dirs.iter().any(|dir| dir.join(&unit_name).is_file()),
        ipset_helpers: base.join("ipset").join("create_ipset.sh").is_file(),
    }
}

/// Path to the installer shipped with the engine bundle.
pub fn install_script_path(engine: &Engine) -> PathBuf {
    engine.root.join("install").join("install.sh")
}

/// Writes the initial strategy arguments used by a fresh installation.
///
/// Paths are expanded against the persistent install root, so the config points
/// at `<config dir>/zapret-hub/...` where the installer copies the assets.
pub fn write_default_strategy_args(engine: &Engine, dir: &Path) -> Result<PathBuf, String> {
    let strategy = default_install_strategy(engine)?;

    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let installed = engine_at_root(engine, &strategy_install_root(engine));
    write_strategy_args(dir, &strategy, &installed)?;
    Ok(dir.join(format!("{}.args", strategy.id)))
}

/// The preset used by a fresh installation.
pub fn default_install_strategy(engine: &Engine) -> Result<Strategy, String> {
    let strategies = load_strategies(&engine.strategy_dir());
    strategies
        .iter()
        .find(|strategy| strategy.id == DEFAULT_INSTALL_STRATEGY)
        .or_else(|| strategies.first())
        .cloned()
        .ok_or_else(|| "the engine bundle has no strategies".to_string())
}

/// Installs the bundled engine and its systemd unit with root privileges.
///
/// `args_file` comes from [`write_default_strategy_args`] and contains one
/// expanded strategy argument per line. The script never overwrites an existing
/// config, enables the unit and starts it.
pub fn install_zapret2<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    args_file: &Path,
) -> Result<String, String> {
    if engine.platform == Platform::Windows {
        return Err("use install_windows_zapret2 for Windows engines".to_string());
    }

    let script = install_script_path(engine);
    if !script.is_file() {
        return Err(format!("install script not found: {}", script.display()));
    }

    let base = system_base_dir(engine);
    let binary_dir = system_binary_target(engine);
    let script = script.to_string_lossy().into_owned();
    let engine_root = engine.root.to_string_lossy().into_owned();
    let base = base.to_string_lossy().into_owned();
    let config = engine.config.to_string_lossy().into_owned();
    let binary_dir = binary_dir.to_string_lossy().into_owned();
    let args_file = args_file.to_string_lossy().into_owned();

    let outcome = run_privileged_on(
        engine.platform,
        runner,
        "/bin/sh",
        &[
            script.as_str(),
            engine_root.as_str(),
            base.as_str(),
            config.as_str(),
            engine.service.as_str(),
            binary_dir.as_str(),
            args_file.as_str(),
        ],
    );

    if outcome.success {
        Ok(outcome.stdout.trim().to_string())
    } else {
        Err(explain_failure(&outcome.stderr))
    }
}

/// Expands a preset into arguments for a Windows service.
pub fn windows_strategy_args(engine: &Engine, strategy: &Strategy) -> Result<Vec<String>, String> {
    let args = split_args(&strategy.expand_args(engine));
    if args.is_empty() {
        return Err("strategy has no arguments".to_string());
    }
    if args
        .iter()
        .any(|arg| arg.chars().any(|ch| ch == '\n' || ch == '\t'))
    {
        return Err("strategy argument contains a newline or tab".to_string());
    }
    Ok(args)
}

/// Builds the `binPath` command line stored in the Windows service.
///
/// Arguments with spaces are quoted again because [`split_args`] removes the
/// manifest quotes. The result is consumed by `sc.exe` and later by the SCM.
pub fn windows_service_command_line(binary: &Path, args: &[String]) -> String {
    let mut line = quote_windows_arg(&binary.to_string_lossy());
    for arg in args {
        line.push(' ');
        line.push_str(&quote_windows_arg(arg));
    }
    line
}

fn quote_windows_arg(value: &str) -> String {
    if !value.is_empty() && !value.chars().any(|ch| ch.is_whitespace() || ch == '"') {
        return value.to_string();
    }

    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    let mut backslashes = 0;
    for ch in value.chars() {
        match ch {
            '\\' => {
                backslashes += 1;
                quoted.push('\\');
            }
            '"' => {
                // 2n+1 backslashes before an escaped quote.
                quoted.push_str(&"\\".repeat(backslashes + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                backslashes = 0;
                quoted.push(ch);
            }
        }
    }
    // Double trailing backslashes so they do not escape the closing quote.
    quoted.push_str(&"\\".repeat(backslashes));
    quoted.push('"');
    quoted
}

/// Quotes the service command line for `sc.exe`.
///
/// Windows PowerShell 5.1 strips embedded double quotes when it marshals
/// arguments to native programs, so `--name=Domain Quic` would arrive as two
/// arguments and the stored `ImagePath` would be invalid. A backslash before
/// each quote makes the native command line parser restore the quotes.
fn powershell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''").replace('"', "\\\""))
}

/// PowerShell script that creates or updates the service and restarts it.
///
/// The whole script runs in one elevated PowerShell, so the user sees a single
/// UAC prompt. It deliberately does not enable `$ErrorActionPreference = 'Stop'`:
/// PowerShell 5.1 turns native stderr from `net stop` on a stopped service into
/// a terminating error, which would abort the script before `net start`.
pub fn windows_service_update_script(service: &str, command_line: &str, create: bool) -> String {
    let action = if create {
        format!(
            "create {service} binPath= {} DisplayName= 'zapret' start= auto",
            powershell_quote(command_line)
        )
    } else {
        format!(
            "config {service} binPath= {} start= auto",
            powershell_quote(command_line)
        )
    };
    format!(
        "& sc.exe {action}; if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}; net stop {service} >$null 2>&1; net start {service}; exit $LASTEXITCODE"
    )
}

/// Installs the Windows engine bundle as the `zapret` service and starts it.
///
/// The bundle is used in place; callers that downloaded it into a temporary
/// directory use [`install_windows_bundle`] to copy it into a persistent root.
pub fn install_windows_zapret2<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
) -> Result<String, String> {
    install_windows_bundle(runner, engine, engine)
}

/// Copies `source` into `target` and installs the Windows `zapret` service.
///
/// The copy and the service update run inside one elevated PowerShell script,
/// so the user sees a single UAC prompt. Strategies are expanded against
/// `target`, which keeps the service command line pointing at the persistent
/// installation instead of the temporary download directory.
pub fn install_windows_bundle<R: CommandRunner>(
    runner: &R,
    source: &Engine,
    target: &Engine,
) -> Result<String, String> {
    if source.platform != Platform::Windows || target.platform != Platform::Windows {
        return Err("not a Windows engine".to_string());
    }
    let state = windows_install_state(source);
    if !state.binary {
        return Err(format!("winws2.exe not found: {}", source.binary.display()));
    }
    if !state.unit {
        return Err(format!(
            "WinDivert.dll and WinDivert64.sys are required next to {}",
            source.binary.display()
        ));
    }

    let strategy = default_install_strategy(source)?;
    let args = windows_strategy_args(target, &strategy)?;
    let command_line = windows_service_command_line(&target.binary, &args);
    let exists = runner
        .run("sc.exe", &["query", target.service.as_str()])
        .success;
    let script = windows_install_script(source, target, &command_line, !exists);
    let outcome = run_privileged_script(runner, &script);
    if !outcome.success {
        return Err(explain_failure(&outcome.stderr));
    }

    // The record is written only after the service update succeeds, so a
    // failed installation keeps showing the install card after a restart.
    write_strategy_args_file(&target.config, &strategy, target)?;
    Ok(strategy.id)
}

/// Elevated script that copies the bundle into the install root and updates
/// the service in one UAC prompt.
pub fn windows_install_script(
    source: &Engine,
    target: &Engine,
    command_line: &str,
    create: bool,
) -> String {
    let mut script = String::new();
    if source.root != target.root {
        script.push_str(&format!(
            "net stop {} >$null 2>&1; New-Item -ItemType Directory -Force -Path {} -ErrorAction Stop | Out-Null; Copy-Item -Path {} -Destination {} -Recurse -Force -ErrorAction Stop; if (!(Test-Path {})) {{ exit 1 }}; ",
            target.service,
            powershell_quote(&target.root.to_string_lossy()),
            powershell_quote(&source.root.join("*").to_string_lossy()),
            powershell_quote(&target.root.to_string_lossy()),
            powershell_quote(&target.binary.to_string_lossy()),
        ));
    }
    script.push_str(&windows_service_update_script(
        &target.service,
        command_line,
        create,
    ));
    script
}

/// Applies a preset to the Windows service and restarts it.
///
/// The previous strategy record is restored when the service update fails.
pub fn apply_windows_strategy<R: CommandRunner>(
    runner: &R,
    engine: &Engine,
    strategy: &Strategy,
) -> Result<String, String> {
    if engine.platform != Platform::Windows {
        return Err("not a Windows engine".to_string());
    }
    let state = windows_install_state(engine);
    if !state.binary || !state.unit {
        return Err("install zapret2 first".to_string());
    }

    let args = windows_strategy_args(engine, strategy)?;
    let previous = std::fs::read(&engine.config).ok();
    write_strategy_args_file(&engine.config, strategy, engine)?;

    let command_line = windows_service_command_line(&engine.binary, &args);
    let exists = runner
        .run("sc.exe", &["query", engine.service.as_str()])
        .success;
    let script = windows_service_update_script(&engine.service, &command_line, !exists);
    let outcome = run_privileged_script(runner, &script);
    if outcome.success {
        Ok(strategy.id.clone())
    } else {
        match previous {
            Some(bytes) => {
                let _ = std::fs::write(&engine.config, bytes);
            }
            None => {
                let _ = std::fs::remove_file(&engine.config);
            }
        }
        Err(explain_failure(&outcome.stderr))
    }
}
