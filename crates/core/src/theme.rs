use crate::i18n::Language;

/// User preference for the color scheme.
///
/// The app starts in [`ThemePreference::System`], so the initial theme follows
/// the desktop appearance. The chosen preference is kept for the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreference {
    /// Follow the system light/dark appearance.
    #[default]
    System,
    /// Always use the light theme.
    Light,
    /// Always use the dark theme.
    Dark,
}

impl ThemePreference {
    /// All preferences, in the order they are offered in the UI.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The preference used when the app starts.
    pub fn initial() -> Self {
        Self::System
    }

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::System => "theme-system",
            Self::Light => "theme-light",
            Self::Dark => "theme-dark",
        }
    }

    /// Short label shown on the theme button.
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::System => language.pick("System", "Системная"),
            Self::Light => language.pick("Light", "Светлая"),
            Self::Dark => language.pick("Dark", "Тёмная"),
        }
    }

    /// Resolves the preference to whether the dark theme should be used,
    /// given the system's current appearance.
    pub fn resolve(self, system_is_dark: bool) -> bool {
        match self {
            Self::System => system_is_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Top-level sections shown in the sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// Traffic, service control and the loaded engine.
    #[default]
    Engine,
    /// Strategy presets and active-engine target checks.
    Strategies,
    /// Host and IP lists used by the engine.
    Hosts,
    /// Telegram MTProto WebSocket proxy.
    Telegram,
    /// Appearance and other preferences.
    Settings,
}

impl Tab {
    /// All tabs, in the order they appear in the sidebar.
    pub const ALL: [Self; 5] = [
        Self::Engine,
        Self::Strategies,
        Self::Hosts,
        Self::Telegram,
        Self::Settings,
    ];

    /// Stable identifier for element ids.
    pub fn id(self) -> &'static str {
        match self {
            Self::Engine => "tab-engine",
            Self::Strategies => "tab-strategies",
            Self::Hosts => "tab-hosts",
            Self::Telegram => "tab-telegram",
            Self::Settings => "tab-settings",
        }
    }

    /// Label shown in the sidebar and as the page heading.
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Engine => language.pick("Engine settings", "Настройки движка"),
            Self::Strategies => language.pick("Strategies", "Стратегии"),
            Self::Hosts => language.pick("Hosts", "Хосты"),
            Self::Telegram => language.pick("Telegram", "Telegram"),
            Self::Settings => language.pick("Settings", "Настройки"),
        }
    }

    /// Short description shown under the page heading.
    pub fn description(self, language: Language) -> &'static str {
        match self {
            Self::Engine => language.pick(
                "Traffic, service control and the loaded engine",
                "Трафик, управление службой и загруженный движок",
            ),
            Self::Strategies => language.pick(
                "Presets, target checks and remote strategy sources",
                "Пресеты, проверки целей и удалённые источники стратегий",
            ),
            Self::Hosts => language.pick(
                "Host and IP lists used by the strategy presets",
                "Списки хостов и IP, используемые пресетами",
            ),
            Self::Telegram => language.pick(
                "MTProto WebSocket proxy for Telegram Desktop",
                "MTProto WebSocket-прокси для Telegram Desktop",
            ),
            Self::Settings => language.pick(
                "Appearance and application preferences",
                "Оформление и параметры приложения",
            ),
        }
    }
}

/// Footer label with the application version and the short build hash.
///
/// `build.rs` injects the git revision into `ZAPRET_HUB_BUILD`; source builds
/// without git fall back to `dev`.
pub fn app_build_label(version: &str, build: &str) -> String {
    let build = build.get(..7).unwrap_or(build);
    format!("zapret-hub v{version} · build {build}")
}
