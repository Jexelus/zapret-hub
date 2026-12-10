use crate::prelude::*;

/// Persisted preferences that survive restarts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
    /// Minimize the window to the system tray instead of quitting on close.
    pub close_to_tray: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
        }
    }
}

impl AppSettings {
    /// Parses the `key = value` settings file, falling back to defaults.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() == "close_to_tray" {
                settings.close_to_tray = matches!(value.trim(), "1" | "true" | "yes" | "on");
            }
        }
        settings
    }

    /// Serializes the settings file.
    pub fn render(&self) -> String {
        format!("close_to_tray = {}\n", self.close_to_tray)
    }
}

/// Default settings file path: `$XDG_CONFIG_HOME/zapret-hub/settings`.
pub fn settings_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("settings"))
}

/// Configuration file for the Telegram MTProto proxy.
pub fn tg_proxy_config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("tg-proxy.conf"))
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("zapret-hub"))
}

/// Reads settings, returning defaults when the file is missing or unreadable.
pub fn read_settings(path: &Path) -> AppSettings {
    std::fs::read_to_string(path)
        .map(|text| AppSettings::parse(&text))
        .unwrap_or_default()
}

/// Writes settings atomically.
pub fn write_settings(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, settings.render()).map_err(|err| err.to_string())?;
    std::fs::rename(&tmp, path).map_err(|err| err.to_string())
}
