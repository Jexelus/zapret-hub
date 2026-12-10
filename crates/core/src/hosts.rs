use crate::prelude::*;
use crate::*;

/// One host or IP list file shown in the Hosts tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostList {
    /// File name shown in the UI.
    pub name: String,
    /// Absolute path of the file.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
    /// Number of non-empty lines.
    pub lines: usize,
}

/// Directory with the host lists used by the engine.
///
/// The bundled engine keeps them in `lists/`; a system zapret2 install keeps
/// them in `ipset/`. The first directory that exists wins.
pub fn host_list_dir(engine: &Engine) -> PathBuf {
    let lists = engine.root.join("lists");
    if lists.is_dir() {
        lists
    } else {
        engine.root.join("ipset")
    }
}

/// Lists every `*.txt` file in [`host_list_dir`], sorted by name.
pub fn discover_host_lists(engine: &Engine) -> Vec<HostList> {
    let dir = host_list_dir(engine);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "txt"))
        .collect();
    paths.sort();

    paths
        .iter()
        .filter_map(|path| host_list_meta(path))
        .collect()
}

/// Reads the metadata of one host list file.
pub fn host_list_meta(path: &Path) -> Option<HostList> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(HostList {
        name: path.file_name()?.to_string_lossy().into_owned(),
        path: path.to_path_buf(),
        bytes: text.len() as u64,
        lines: text.lines().filter(|line| !line.trim().is_empty()).count(),
    })
}

/// Reads a host list file.
pub fn read_host_list(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| err.to_string())
}

/// Writes a host list file through a temporary sibling so a crash cannot leave
/// a half-written list behind.
pub fn write_host_list(path: &Path, content: &str) -> Result<(), String> {
    let temp = path.with_extension("txt.zapret-hub.tmp");
    std::fs::write(&temp, content).map_err(|err| err.to_string())?;
    if let Err(err) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(err.to_string());
    }
    Ok(())
}

/// Copies a bundle host list into the installed strategy runtime.
///
/// Strategies are applied as a snapshot of the bundle, and the running engine
/// reads `<config dir>/zapret-hub/lists`. Mirroring keeps that snapshot in
/// sync when a list is edited; restarting the service is still required for
/// `nfqws2` to reload it. Returns `None` when no installed runtime exists or
/// the file does not belong to [`host_list_dir`].
pub fn mirror_host_list(
    engine: &Engine,
    source: &Path,
    content: &str,
) -> Result<Option<PathBuf>, String> {
    let Some(name) = source.file_name() else {
        return Ok(None);
    };
    let bundle_dir = host_list_dir(engine);
    if source.parent() != Some(bundle_dir.as_path()) {
        return Ok(None);
    }
    let lists = strategy_install_root(engine).join("lists");
    if !lists.is_dir() {
        return Ok(None);
    }
    let target = lists.join(name);
    write_host_list(&target, content)?;
    Ok(Some(target))
}
