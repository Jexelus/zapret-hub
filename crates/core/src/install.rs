use crate::prelude::*;
use crate::*;

/// Strategy written into a freshly generated config.
pub const DEFAULT_INSTALL_STRATEGY: &str = "flowseal-general-alt";

/// Which parts of a system zapret2 installation are present.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemInstall {
    /// `/opt/zapret2/nfq2/nfqws2` exists.
    pub binary: bool,
    /// The zapret2 config file exists.
    pub config: bool,
    /// A `zapret2.service` unit exists in one of the systemd directories.
    pub unit: bool,
}

impl SystemInstall {
    /// Whether the engine, its config and the service unit are all present.
    pub fn is_complete(&self) -> bool {
        self.binary && self.config && self.unit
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
    system_install_state_at(
        engine,
        &system_binary_target(engine),
        &engine.config,
        &systemd_unit_dirs(),
    )
}

/// Same as [`system_install_state`] with injectable paths for tests.
pub fn system_install_state_at(
    engine: &Engine,
    binary_dir: &Path,
    config: &Path,
    unit_dirs: &[PathBuf],
) -> SystemInstall {
    let unit_name = format!("{}.service", engine.service);
    SystemInstall {
        binary: binary_dir.join("nfqws2").is_file(),
        config: config.is_file(),
        unit: unit_dirs.iter().any(|dir| dir.join(&unit_name).is_file()),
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
    let strategies = load_strategies(&engine.strategy_dir());
    let strategy = strategies
        .iter()
        .find(|strategy| strategy.id == DEFAULT_INSTALL_STRATEGY)
        .or_else(|| strategies.first())
        .ok_or_else(|| "the engine bundle has no strategies".to_string())?;

    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let installed = engine_at_root(engine, &strategy_install_root(engine));
    write_strategy_args(dir, strategy, &installed)?;
    Ok(dir.join(format!("{}.args", strategy.id)))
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

    let outcome = run_privileged(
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
