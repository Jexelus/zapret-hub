use crate::prelude::*;
use crate::*;

/// Descriptive configuration of a DPI bypass engine.
///
/// The built-in [`Engine::system_zapret2`] mirrors a system installation. A
/// bundled engine is discovered from `engines/<id>/engine.conf`, and the same
/// manifest format can describe a different engine later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    /// Stable identifier, also the directory name under `engines/`.
    pub id: String,
    /// Human-readable name shown in the UI.
    pub name: String,
    /// systemd unit that runs the engine.
    pub service: String,
    /// Process name used by `pgrep -x`.
    pub process: String,
    /// Binary invoked for the version probe.
    pub binary: PathBuf,
    /// Arguments passed to the binary for the version probe.
    pub version_args: Vec<String>,
    /// Optional file that holds the version when the binary cannot be run.
    pub version_file: Option<PathBuf>,
    /// Config file shown in the UI.
    pub config: PathBuf,
    /// Directory that contains `engine.conf` and the bundled strategies.
    pub root: PathBuf,
    /// Platform whose service and process model this engine follows.
    pub platform: Platform,
}

impl Default for Engine {
    fn default() -> Self {
        Self::system_zapret2()
    }
}

impl Engine {
    /// The system-installed zapret2 layout used when no bundle is found on
    /// Linux.
    pub fn system_zapret2() -> Self {
        Self {
            id: "zapret2".to_string(),
            name: "zapret2".to_string(),
            service: "zapret2".to_string(),
            process: "nfqws2".to_string(),
            binary: PathBuf::from(SYSTEM_VERSION_BIN),
            version_args: vec!["--version".to_string()],
            version_file: None,
            config: PathBuf::from(SYSTEM_CONFIG_PATH),
            root: PathBuf::from("/opt/zapret2"),
            platform: Platform::Linux,
        }
    }

    /// The Windows layout used when no bundle is found: Flowseal's package is
    /// normally installed into `%ProgramData%\zapret` and runs as the `zapret`
    /// service.
    pub fn system_winws() -> Self {
        crate::windows_installed_engine(&crate::windows_install_root())
    }

    /// [`Self::system_winws`] with an explicit installation root.
    pub fn system_winws_at(root: PathBuf) -> Self {
        Self {
            id: "zapret2-windows".to_string(),
            name: "zapret2".to_string(),
            service: "zapret".to_string(),
            process: "winws2.exe".to_string(),
            binary: root.join("bin").join("winws2.exe"),
            version_args: vec!["--version".to_string()],
            version_file: Some(root.join("version.txt")),
            config: root.join("strategy.args"),
            root,
            platform: Platform::Windows,
        }
    }

    /// Fallback layout for the host platform.
    pub fn system_default() -> Self {
        match Platform::current() {
            Platform::Linux => Self::system_zapret2(),
            Platform::Windows => Self::system_winws(),
        }
    }

    /// Parses an engine manifest.
    ///
    /// Format: one `key = value` per line, `#` starts a comment line. Required
    /// keys are `id`, `service`, `process` and `binary`; `name` defaults to
    /// `id`, `version_args` to `--version`, and `config` to `<dir>/config`.
    /// Relative `binary`, `version_file` and `config` paths resolve against
    /// `dir`.
    pub fn from_manifest(text: &str, dir: &Path) -> Option<Self> {
        let mut id = None;
        let mut name = None;
        let mut service = None;
        let mut process = None;
        let mut binary = None;
        let mut version_args = None;
        let mut version_file = None;
        let mut config = None;
        let mut platform = None;

        let lines = logical_lines(text);
        for line in &lines {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = strip_quotes(value.trim());
            match key.trim() {
                "id" => id = Some(value),
                "name" => name = Some(value),
                "service" => service = Some(value),
                "process" => process = Some(value),
                "binary" => binary = Some(value),
                "version_args" => version_args = Some(value),
                "version_file" => version_file = Some(value),
                "config" => config = Some(value),
                "platform" => platform = Platform::parse(value),
                _ => {}
            }
        }

        let id = id?;
        let service = service?;
        let process = process?;
        let binary = binary?;
        let name = name.unwrap_or(id);

        Some(Self {
            id: id.to_string(),
            name: name.to_string(),
            service: service.to_string(),
            process: process.to_string(),
            binary: resolve_path(binary, dir),
            version_args: version_args
                .map(|args| args.split_whitespace().map(str::to_string).collect())
                .unwrap_or_else(|| vec!["--version".to_string()]),
            version_file: version_file.map(|value| resolve_path(value, dir)),
            config: resolve_path(config.unwrap_or("config"), dir),
            root: dir.to_path_buf(),
            platform: platform.unwrap_or_default(),
        })
    }

    /// Directory holding this engine's bundled and downloaded strategies.
    pub fn strategy_dir(&self) -> PathBuf {
        self.root.join("strategies")
    }

    /// Directory holding the default strategy-check target list.
    pub fn check_dir(&self) -> PathBuf {
        self.root.join("check")
    }

    /// Loads `<engine_dir>/engine.conf`.
    pub fn load_from_dir(engine_dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(engine_dir.join("engine.conf")).ok()?;
        Self::from_manifest(&text, engine_dir)
    }

    /// Loads the selected engine from `root/<id>/engine.conf` in the first root
    /// that has it.
    pub fn discover_from(roots: &[PathBuf], id: &str) -> Option<Self> {
        roots
            .iter()
            .find_map(|root| Self::load_from_dir(&root.join(id)))
    }

    /// Finds the engine to run.
    ///
    /// Selection order: `ZAPRET_HUB_ENGINE` (default `zapret2` on Linux,
    /// `zapret2-windows` on Windows), then the bundle at
    /// `$ZAPRET_HUB_ENGINE_DIR`, next to the executable, and finally in the
    /// source tree. Falls back to [`Self::system_default`].
    pub fn discover() -> Self {
        Self::discover_with(None)
    }

    /// [`Self::discover`] with an optional custom directory checked first.
    ///
    /// The custom directory may either be an engine directory containing
    /// `engine.conf` or an engines root with one directory per engine. When
    /// nothing is found there the usual automatic discovery runs.
    pub fn discover_with(custom_root: Option<&Path>) -> Self {
        let selected = selected_engine_id();
        if let Some(root) = custom_root
            && let Some(engine) = Self::discover_from_path_for(root, &selected)
        {
            return engine;
        }
        Self::discover_from(&Self::bundle_roots(), &selected).unwrap_or_else(Self::system_default)
    }

    /// Loads an engine from a user-selected directory using the default engine
    /// id for the platform or `ZAPRET_HUB_ENGINE`.
    pub fn discover_from_path(root: &Path) -> Option<Self> {
        Self::discover_from_path_for(root, &selected_engine_id())
    }

    /// [`Self::discover_from_path`] with an explicit selected engine id.
    ///
    /// A directory with its own `engine.conf` wins; otherwise `<root>/<id>` is
    /// tried, followed by the first sorted subdirectory with a manifest.
    pub fn discover_from_path_for(root: &Path, selected_id: &str) -> Option<Self> {
        if root.join("engine.conf").is_file() {
            return Self::load_from_dir(root);
        }
        if let Some(engine) = Self::load_from_dir(&root.join(selected_id)) {
            return Some(engine);
        }
        let mut candidates: Vec<PathBuf> = std::fs::read_dir(root)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.join("engine.conf").is_file())
            .collect();
        candidates.sort();
        candidates.iter().find_map(|path| Self::load_from_dir(path))
    }

    pub(crate) fn bundle_roots() -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Ok(dir) = std::env::var("ZAPRET_HUB_ENGINE_DIR")
            && !dir.trim().is_empty()
        {
            roots.push(PathBuf::from(dir));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(parent) = exe.parent()
        {
            roots.push(parent.join("engines"));
        }
        // The bundle lives at the workspace root during `cargo run`, while
        // this crate's manifest directory is `crates/core`.
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        roots.push(manifest.join("engines"));
        if let Some(workspace) = manifest.parent().and_then(Path::parent) {
            roots.push(workspace.join("engines"));
        }
        // Engines downloaded by a standalone executable live in the temporary
        // directory, so no folders have to sit next to the exe.
        roots.push(engine_download_bundle_root());
        roots
    }
}

fn selected_engine_id() -> String {
    std::env::var("ZAPRET_HUB_ENGINE")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| Platform::current().default_engine_id().to_string())
}
