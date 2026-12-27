//! Per-platform application directories.
//!
//! Linux follows the XDG base-directory specification, while Windows uses the
//! roaming `%APPDATA%` directory for configuration and `%LOCALAPPDATA%` for
//! machine-local data and caches. The `_on` variants take an explicit platform
//! and environment lookup so the path rules stay unit-testable.

use crate::Platform;
use crate::prelude::*;

/// Environment lookup used by the `_on` functions.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn non_empty(path: Option<PathBuf>) -> Option<PathBuf> {
    path.filter(|path| !path.as_os_str().is_empty())
}

/// User configuration directory (`.../zapret-hub`).
pub fn config_dir() -> Option<PathBuf> {
    config_dir_on(Platform::current(), &env)
}

/// User data directory (`.../zapret-hub`).
pub fn data_dir() -> Option<PathBuf> {
    data_dir_on(Platform::current(), &env)
}

/// User cache directory (`.../zapret-hub`).
pub fn cache_dir() -> Option<PathBuf> {
    cache_dir_on(Platform::current(), &env)
}

/// Resolves [`config_dir`] for an explicit platform and environment.
pub fn config_dir_on(platform: Platform, env: Env) -> Option<PathBuf> {
    let base = match platform {
        Platform::Linux => non_empty(env("XDG_CONFIG_HOME"))
            .or_else(|| non_empty(env("HOME")).map(|home| home.join(".config"))),
        Platform::Windows => non_empty(env("APPDATA")).or_else(|| {
            non_empty(env("USERPROFILE")).map(|home| home.join("AppData").join("Roaming"))
        }),
    }?;
    Some(base.join("zapret-hub"))
}

/// Resolves [`data_dir`] for an explicit platform and environment.
pub fn data_dir_on(platform: Platform, env: Env) -> Option<PathBuf> {
    let base = match platform {
        Platform::Linux => non_empty(env("XDG_DATA_HOME"))
            .or_else(|| non_empty(env("HOME")).map(|home| home.join(".local").join("share"))),
        Platform::Windows => non_empty(env("LOCALAPPDATA")).or_else(|| {
            non_empty(env("USERPROFILE")).map(|home| home.join("AppData").join("Local"))
        }),
    }?;
    Some(base.join("zapret-hub"))
}

/// Expands a leading `~` using the current user's home directory.
///
/// Paths without a leading `~` (or without a home directory in the
/// environment) are returned unchanged.
pub fn expand_user_path(path: &Path) -> PathBuf {
    expand_user_path_on(Platform::current(), path, &env)
}

/// [`expand_user_path`] for an explicit platform and environment.
pub fn expand_user_path_on(platform: Platform, path: &Path, env: Env) -> PathBuf {
    let text = path.to_string_lossy();
    let home = match platform {
        Platform::Linux => non_empty(env("HOME")),
        Platform::Windows => non_empty(env("USERPROFILE")),
    };
    let Some(home) = home else {
        return path.to_path_buf();
    };
    if text == "~" {
        return home;
    }
    match text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None => path.to_path_buf(),
    }
}

/// Resolves [`cache_dir`] for an explicit platform and environment.
pub fn cache_dir_on(platform: Platform, env: Env) -> Option<PathBuf> {
    let base = match platform {
        Platform::Linux => non_empty(env("XDG_CACHE_HOME"))
            .or_else(|| non_empty(env("HOME")).map(|home| home.join(".cache"))),
        Platform::Windows => non_empty(env("LOCALAPPDATA")).or_else(|| {
            non_empty(env("USERPROFILE")).map(|home| home.join("AppData").join("Local"))
        }),
    }?;
    Some(base.join("zapret-hub"))
}
