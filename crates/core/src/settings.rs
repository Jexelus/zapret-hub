use crate::prelude::*;

/// Persisted preferences that survive restarts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSettings {
    /// Minimize the window to the system tray instead of quitting on close.
    pub close_to_tray: bool,
    /// Start the bundled Telegram proxy together with the app.
    ///
    /// Effective only when the app itself is registered to start at login.
    pub tg_autostart: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            tg_autostart: false,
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
            let enabled = matches!(value.trim(), "1" | "true" | "yes" | "on");
            match key.trim() {
                "close_to_tray" => settings.close_to_tray = enabled,
                "tg_autostart" => settings.tg_autostart = enabled,
                _ => {}
            }
        }
        settings
    }

    /// Serializes the settings file.
    pub fn render(&self) -> String {
        format!(
            "close_to_tray = {}\ntg_autostart = {}\n",
            self.close_to_tray, self.tg_autostart
        )
    }
}

/// Categories shown inside the Settings tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsCategory {
    /// Theme and appearance.
    #[default]
    Appearance,
    /// Window close behavior and the system tray.
    Window,
    /// Application and Telegram proxy autostart.
    Startup,
    /// Engine and strategy folders.
    Paths,
}

impl SettingsCategory {
    /// All categories, in the order they appear in the UI.
    pub const ALL: [Self; 4] = [Self::Appearance, Self::Window, Self::Startup, Self::Paths];

    /// Stable identifier for element ids.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "settings-appearance",
            Self::Window => "settings-window",
            Self::Startup => "settings-startup",
            Self::Paths => "settings-paths",
        }
    }

    /// Label shown on the category selector.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Window => "Window",
            Self::Startup => "Startup",
            Self::Paths => "Paths",
        }
    }

    /// One-line explanation shown above the category controls.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Appearance => "Theme and visual preferences",
            Self::Window => "Window close behavior and the system tray",
            Self::Startup => "Launch the app and the Telegram proxy with the system",
            Self::Paths => "Open the engine and strategy folders",
        }
    }
}

/// Default settings file path: `$XDG_CONFIG_HOME/zapret-hub/settings` on
/// Linux, `%APPDATA%\zapret-hub\settings` on Windows.
pub fn settings_path() -> Option<PathBuf> {
    crate::paths::config_dir().map(|dir| dir.join("settings"))
}

/// Configuration file for the Telegram MTProto proxy.
pub fn tg_proxy_config_path() -> Option<PathBuf> {
    crate::paths::config_dir().map(|dir| dir.join("tg-proxy.conf"))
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
