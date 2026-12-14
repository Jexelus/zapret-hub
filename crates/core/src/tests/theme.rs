use super::*;

#[test]
fn theme_preference_starts_on_system() {
    assert_eq!(ThemePreference::default(), ThemePreference::System);
    assert_eq!(ThemePreference::initial(), ThemePreference::System);
}

#[test]
fn theme_preference_lists_all_modes_in_order() {
    assert_eq!(
        ThemePreference::ALL,
        [
            ThemePreference::System,
            ThemePreference::Light,
            ThemePreference::Dark,
        ]
    );
}

#[test]
fn theme_preference_resolves_against_system_appearance() {
    assert!(!ThemePreference::System.resolve(false));
    assert!(ThemePreference::System.resolve(true));
    assert!(!ThemePreference::Light.resolve(true));
    assert!(ThemePreference::Dark.resolve(false));
}

#[test]
fn theme_preference_labels_and_ids_are_stable() {
    assert_eq!(ThemePreference::System.label(Language::English), "System");
    assert_eq!(ThemePreference::Light.label(Language::English), "Light");
    assert_eq!(ThemePreference::Dark.label(Language::English), "Dark");
    assert_eq!(
        ThemePreference::System.label(Language::Russian),
        "Системная"
    );
    assert_eq!(ThemePreference::Light.label(Language::Russian), "Светлая");
    assert_eq!(ThemePreference::Dark.label(Language::Russian), "Тёмная");
    assert_eq!(ThemePreference::System.id(), "theme-system");
    assert_eq!(ThemePreference::Light.id(), "theme-light");
    assert_eq!(ThemePreference::Dark.id(), "theme-dark");
}

#[test]
fn app_build_label_shows_version_and_short_build_hash() {
    assert_eq!(
        app_build_label("0.4.6", "f7055cf1234567890"),
        "zapret-hub v0.4.6 · build f7055cf"
    );
    assert_eq!(
        app_build_label("0.4.6", "dev"),
        "zapret-hub v0.4.6 · build dev"
    );
}

#[test]
fn tab_starts_on_engine_settings() {
    assert_eq!(Tab::default(), Tab::Engine);
}

#[test]
fn tab_lists_all_sections_in_order() {
    assert_eq!(
        Tab::ALL,
        [
            Tab::Engine,
            Tab::Strategies,
            Tab::Hosts,
            Tab::Telegram,
            Tab::Settings
        ]
    );
}

#[test]
fn tab_labels_ids_and_descriptions_are_stable() {
    assert_eq!(Tab::Engine.label(Language::English), "Engine settings");
    assert_eq!(Tab::Strategies.label(Language::English), "Strategies");
    assert_eq!(Tab::Hosts.label(Language::English), "Hosts");
    assert_eq!(Tab::Telegram.label(Language::English), "Telegram");
    assert_eq!(Tab::Settings.label(Language::English), "Settings");
    assert_eq!(Tab::Engine.label(Language::Russian), "Настройки движка");
    assert_eq!(Tab::Strategies.label(Language::Russian), "Стратегии");
    assert_eq!(Tab::Hosts.label(Language::Russian), "Хосты");
    assert_eq!(Tab::Telegram.label(Language::Russian), "Telegram");
    assert_eq!(Tab::Settings.label(Language::Russian), "Настройки");
    assert_eq!(Tab::Engine.id(), "tab-engine");
    assert_eq!(Tab::Strategies.id(), "tab-strategies");
    assert_eq!(Tab::Hosts.id(), "tab-hosts");
    assert_eq!(Tab::Telegram.id(), "tab-telegram");
    assert_eq!(Tab::Settings.id(), "tab-settings");
    assert_eq!(
        Tab::Engine.description(Language::English),
        "Traffic, service control and the loaded engine"
    );
    assert_eq!(
        Tab::Strategies.description(Language::English),
        "Presets, target checks and remote strategy sources"
    );
    assert_eq!(
        Tab::Hosts.description(Language::English),
        "Host and IP lists used by the strategy presets"
    );
    assert_eq!(
        Tab::Telegram.description(Language::English),
        "MTProto WebSocket proxy for Telegram Desktop"
    );
    assert_eq!(
        Tab::Settings.description(Language::English),
        "Appearance and application preferences"
    );
    for tab in Tab::ALL {
        assert!(!tab.description(Language::Russian).is_empty());
    }
    assert_eq!(
        Tab::Engine.description(Language::Russian),
        "Трафик, управление службой и загруженный движок"
    );
}
