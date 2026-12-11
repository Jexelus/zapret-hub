use crate::prelude::*;
use crate::*;

/// Returns a copy of `engine` whose paths are rooted at `root`.
pub fn engine_at_root(engine: &Engine, root: &Path) -> Engine {
    let mut copy = engine.clone();
    copy.root = root.to_path_buf();
    if let Some(name) = engine.binary.file_name() {
        copy.binary = root.join("bin").join(name);
    }
    copy
}

/// Persistent directory for runtime assets used by an applied strategy.
///
/// It sits next to the zapret2 config, so the service user can read it.
pub fn strategy_install_root(engine: &Engine) -> PathBuf {
    engine
        .config
        .parent()
        .unwrap_or_else(|| Path::new("/opt"))
        .join("zapret-hub")
}

/// Directory of the binary the system service actually starts.
///
/// zapret2 starts `$ZAPRET_BASE/nfq2/nfqws2`. `nfqws2` reports its `EXEDIR`
/// from the path it was launched with, so when that path is a symlink the
/// blobs must live in the symlink's directory (`nfq2`), not next to the
/// canonical target. Falls back to the bundled binary directory when the
/// system layout is absent.
pub fn system_binary_dir(engine: &Engine) -> PathBuf {
    if let Some(base) = engine.config.parent() {
        let dir = base.join("nfq2");
        if dir.join("nfqws2").is_file() {
            return dir;
        }
    }
    engine
        .binary
        .parent()
        .unwrap_or_else(|| Path::new("/opt"))
        .to_path_buf()
}

/// Copies the engine runtime (`bin`, `lua`, `lists`) into `root`.
///
/// The copy is world-readable, so both the privilege-dropping sandbox `nfqws2`
/// and the system service user can load the helpers and lists.
pub fn copy_engine_runtime(engine: &Engine, root: &Path) -> Result<Engine, String> {
    let bin_src = engine.root.join("bin");
    if !bin_src.is_dir() {
        return Err("isolated checks need the bundled engine layout (bin/)".to_string());
    }
    if engine.binary.file_name().is_none() {
        return Err("engine binary path has no file name".to_string());
    }

    std::fs::create_dir_all(root).map_err(|err| err.to_string())?;
    set_unix_mode(root, 0o755);

    let copy = engine_at_root(engine, root);
    copy_tree(&bin_src, &copy.root.join("bin"))?;
    for part in ["lua", "lists"] {
        let src = engine.root.join(part);
        if src.is_dir() {
            copy_tree(&src, &copy.root.join(part))?;
        }
    }
    Ok(copy)
}

/// Writes one strategy's expanded arguments, one per line.
pub fn write_strategy_args(dir: &Path, strategy: &Strategy, engine: &Engine) -> Result<(), String> {
    write_strategy_args_file(&dir.join(format!("{}.args", strategy.id)), strategy, engine)
}

/// Writes one strategy's expanded arguments to an exact path.
///
/// The file is the Windows service-strategy record and the input of
/// [`parse_args_file`]. Callers validate the id and arguments the same way the
/// sandbox does.
pub fn write_strategy_args_file(
    path: &Path,
    strategy: &Strategy,
    engine: &Engine,
) -> Result<(), String> {
    if !safe_strategy_id(&strategy.id) {
        return Err("unsafe strategy id".to_string());
    }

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

    let mut body = String::new();
    for arg in &args {
        body.push_str(arg);
        body.push('\n');
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    std::fs::write(path, body).map_err(|err| err.to_string())
}
pub(crate) fn safe_strategy_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

/// Applies a Unix permission mode when the host supports it.
///
/// Windows has no executable bits; `std::fs::copy` already produces files that
/// can be launched based on their extension.
pub(crate) fn set_unix_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

pub(crate) fn copy_tree(src: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    set_unix_mode(dest, 0o755);

    let entries = std::fs::read_dir(src).map_err(|err| format!("{}: {err}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| err.to_string())?;
        let kind = entry.file_type().map_err(|err| err.to_string())?;
        let target = dest.join(entry.file_name());

        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|err| format!("{}: {err}", target.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let executable = entry
                    .metadata()
                    .map(|meta| meta.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false);
                set_unix_mode(&target, if executable { 0o755 } else { 0o644 });
            }
        }
    }
    Ok(())
}
