use crate::i18n::Language;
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
    /// Interface language.
    pub language: Language,
    /// Optional custom directory searched for the engine before the automatic
    /// bundle locations. May be an engine directory or an engines root.
    pub engine_path: Option<PathBuf>,
    /// Optional custom directory searched for `*.strategy` files before the
    /// bundled and cached repository presets.
    pub strategies_path: Option<PathBuf>,
    /// Optional directory where watchdog log files are written.
    pub log_dir: Option<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            tg_autostart: false,
            language: Language::default(),
            engine_path: None,
            strategies_path: None,
            log_dir: None,
        }
    }
}

fn parse_optional_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    (!value.is_empty()).then(|| PathBuf::from(value))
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
                "language" => {
                    if let Some(language) = Language::parse(value) {
                        settings.language = language;
                    }
                }
                "engine_path" => settings.engine_path = parse_optional_path(value),
                "strategies_path" => settings.strategies_path = parse_optional_path(value),
                "log_dir" => settings.log_dir = parse_optional_path(value),
                _ => {}
            }
        }
        settings
    }

    /// Serializes the settings file.
    pub fn render(&self) -> String {
        let mut text = format!(
            "close_to_tray = {}\ntg_autostart = {}\nlanguage = {}\n",
            self.close_to_tray,
            self.tg_autostart,
            self.language.code()
        );
        for (key, value) in [
            ("engine_path", &self.engine_path),
            ("strategies_path", &self.strategies_path),
            ("log_dir", &self.log_dir),
        ] {
            if let Some(path) = value {
                text.push_str(&format!("{key} = {}\n", path.display()));
            }
        }
        text
    }
}

/// Categories shown inside the Settings tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsCategory {
    /// Theme and appearance.
    #[default]
    Appearance,
    /// Interface language.
    Language,
    /// Window close behavior and the system tray.
    Window,
    /// Application and Telegram proxy autostart.
    Startup,
    /// Engine and strategy folders.
    Paths,
}

impl SettingsCategory {
    /// All categories, in the order they appear in the UI.
    pub const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Language,
        Self::Window,
        Self::Startup,
        Self::Paths,
    ];

    /// Stable identifier for element ids.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "settings-appearance",
            Self::Language => "settings-language",
            Self::Window => "settings-window",
            Self::Startup => "settings-startup",
            Self::Paths => "settings-paths",
        }
    }

    /// Label shown on the category selector.
    pub const fn label(self, language: Language) -> &'static str {
        match self {
            Self::Appearance => language.pick("Appearance", "Оформление"),
            Self::Language => language.pick("Language", "Язык"),
            Self::Window => language.pick("Window", "Окно"),
            Self::Startup => language.pick("Startup", "Автозапуск"),
            Self::Paths => language.pick("Paths", "Пути"),
        }
    }

    /// One-line explanation shown above the category controls.
    pub const fn description(self, language: Language) -> &'static str {
        match self {
            Self::Appearance => language.pick("Theme and visual preferences", "Тема и оформление"),
            Self::Language => language.pick("Interface language", "Язык интерфейса"),
            Self::Window => language.pick(
                "Window close behavior and the system tray",
                "Поведение окна и системный трей",
            ),
            Self::Startup => language.pick(
                "Launch the app and the Telegram proxy with the system",
                "Запуск приложения и Telegram-прокси вместе с системой",
            ),
            Self::Paths => language.pick(
                "Engine, strategy and log locations",
                "Расположение движка, стратегий и логов",
            ),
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
