use crate::prelude::*;
use crate::*;

/// Default strategy repository used by the Strategies tab.
pub const DEFAULT_STRATEGY_REPO: &str = "https://github.com/Jexelus/zapret-hub-strategies";

/// Loads every `*.strategy` file in `dir`, sorted by file name.
///
/// Files that cannot be read or parsed are skipped, and the first strategy wins
/// when two files declare the same id. A missing directory yields an empty
/// list, which keeps the engine usable without bundled strategies.
pub fn load_strategies(dir: &Path) -> Vec<Strategy> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "strategy"))
        .collect();
    files.sort();

    let mut strategies: Vec<Strategy> = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let fallback = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("strategy");
        let Some(strategy) = Strategy::from_manifest(&text, fallback) else {
            continue;
        };
        if strategies.iter().any(|existing| existing.id == strategy.id) {
            continue;
        }
        strategies.push(strategy);
    }
    strategies
}

/// Appends strategies from `fallback` that are not already in `primary`.
///
/// Ids from `primary` win, so a freshly loaded repository can override a
/// bundled preset while keeping the bundled presets that the repository does
/// not provide.
pub fn merge_strategies(primary: Vec<Strategy>, fallback: Vec<Strategy>) -> Vec<Strategy> {
    let mut merged = primary;
    for strategy in fallback {
        if !merged.iter().any(|existing| existing.id == strategy.id) {
            merged.push(strategy);
        }
    }
    merged
}

/// Merges bundled and repository presets using the platform's authoritative
/// source first.
///
/// Windows presets must keep the `--wf-*` capture filters from the bundled
/// engine, while the shared repository list targets Linux. On Linux the
/// repository stays primary so downloaded updates can override bundled
/// presets.
pub fn merge_strategies_for_platform(
    platform: Platform,
    bundled: Vec<Strategy>,
    repository: Vec<Strategy>,
) -> Vec<Strategy> {
    match platform {
        Platform::Windows => merge_strategies(bundled, repository),
        Platform::Linux => merge_strategies(repository, bundled),
    }
}

/// Loads strategies from a user-selected directory.
///
/// Both a folder containing `*.strategy` files directly and a repository-style
/// folder with a `strategies/` subdirectory are accepted.
pub fn load_custom_strategies(dir: &Path) -> Vec<Strategy> {
    load_strategies(&strategy_repo_search_dir(dir))
}

/// Merges presets with custom strategies taking priority over both the bundled
/// engine presets and the cached repository.
pub fn merge_custom_strategies(
    platform: Platform,
    custom: Vec<Strategy>,
    bundled: Vec<Strategy>,
    repository: Vec<Strategy>,
) -> Vec<Strategy> {
    let base = merge_strategies_for_platform(platform, bundled, repository);
    merge_strategies(custom, base)
}

/// Resolves the Linux directory where strategy repositories are cached.
///
/// Takes the environment values explicitly so the resolution stays testable.
/// Production code uses [`strategy_cache_root`], which also knows the Windows
/// `%LOCALAPPDATA%` layout.
pub fn resolve_strategy_cache_root(xdg_cache_home: Option<&Path>, home: Option<&Path>) -> PathBuf {
    let base = match (xdg_cache_home, home) {
        (Some(dir), _) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        (_, Some(dir)) if !dir.as_os_str().is_empty() => dir.join(".cache"),
        _ => std::env::temp_dir(),
    };
    base.join("zapret-hub").join("strategies")
}

/// Strategy repository cache root for the current user and platform.
pub fn strategy_cache_root() -> PathBuf {
    crate::paths::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("strategies")
}

/// Deterministic checkout directory for a strategy repository URL.
///
/// The URL is hashed so different repositories never share a checkout and the
/// same URL always resolves to the same directory.
pub fn strategy_repo_dir(cache_root: &Path, url: &str) -> PathBuf {
    cache_root.join(format!("{:016x}", fnv1a_64(url.trim().as_bytes())))
}

/// Clones a strategy repository on first use and resets it to the remote tip
/// on later calls. Returns the checkout directory.
///
/// Only strategy files are read from the checkout; anything else in the
/// repository is left untouched. Errors are returned as short human-readable
/// sentences, with permission problems mapped by [`explain_failure`].
pub fn fetch_strategy_repo<R: CommandRunner>(
    runner: &R,
    url: &str,
    dest: &Path,
) -> Result<PathBuf, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("enter a git repository URL".to_string());
    }

    let dest_str = dest.to_string_lossy().into_owned();
    if dest.join(".git").is_dir() {
        let fetch = runner.run(
            "git",
            &["-C", dest_str.as_str(), "fetch", "--depth", "1", "origin"],
        );
        if !fetch.success {
            return Err(explain_failure(&fetch.stderr));
        }
        let reset = runner.run(
            "git",
            &["-C", dest_str.as_str(), "reset", "--hard", "FETCH_HEAD"],
        );
        if !reset.success {
            return Err(explain_failure(&reset.stderr));
        }
    } else {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let clone = runner.run("git", &["clone", "--depth", "1", url, dest_str.as_str()]);
        if !clone.success {
            return Err(explain_failure(&clone.stderr));
        }
    }

    Ok(dest.to_path_buf())
}

/// Directory inside a strategy checkout that holds `*.strategy` files.
///
/// A repository may keep the files at the root or in a `strategies/`
/// subdirectory; the subdirectory wins when it exists.
pub fn strategy_repo_search_dir(checkout: &Path) -> PathBuf {
    let nested = checkout.join("strategies");
    if nested.is_dir() {
        nested
    } else {
        checkout.to_path_buf()
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
