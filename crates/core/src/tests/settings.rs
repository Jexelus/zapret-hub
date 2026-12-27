use super::*;

#[cfg(unix)]
use std::os::unix::net::UnixListener;

#[test]
fn settings_roundtrip_and_defaults() {
    assert!(AppSettings::default().close_to_tray);
    assert!(!AppSettings::default().tg_autostart);
    assert!(!AppSettings::parse("close_to_tray = false\n").close_to_tray);
    assert!(AppSettings::parse("# comment\nclose_to_tray = true\n").close_to_tray);
    assert!(AppSettings::parse("garbage").close_to_tray);
    assert!(
        AppSettings::parse("tg_autostart = true\n").tg_autostart,
        "the Telegram autostart flag must be parsed"
    );
    assert!(
        !AppSettings::parse("tg_autostart = false\n").tg_autostart,
        "the Telegram autostart flag must default to off"
    );

    assert_eq!(AppSettings::default().language, Language::English);
    assert_eq!(
        AppSettings::parse("language = ru\n").language,
        Language::Russian
    );
    assert_eq!(
        AppSettings::parse("language = EN\n").language,
        Language::English
    );
    assert_eq!(
        AppSettings::parse("language = klingon\n").language,
        Language::English,
        "unknown language values must be ignored"
    );

    let path =
        std::env::temp_dir().join(format!("zapret-hub-settings-test-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let settings = AppSettings {
        close_to_tray: false,
        tg_autostart: true,
        language: Language::Russian,
        engine_path: None,
        strategies_path: None,
        log_dir: None,
    };
    write_settings(&path, &settings).unwrap();
    assert_eq!(read_settings(&path), settings);
    assert_eq!(
        settings.render(),
        "close_to_tray = false\ntg_autostart = true\nlanguage = ru\n"
    );
    assert_eq!(
        read_settings(&path.with_extension("missing")),
        AppSettings::default()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn settings_paths_are_parsed_rendered_and_reset() {
    assert_eq!(AppSettings::default().engine_path, None);
    assert_eq!(AppSettings::default().strategies_path, None);
    assert_eq!(AppSettings::default().log_dir, None);

    let parsed = AppSettings::parse(
        "engine_path = /opt/custom/engines\n\
         strategies_path = /home/user/my=strategies\n\
         log_dir = /var/log/zapret hub\n",
    );
    assert_eq!(
        parsed.engine_path,
        Some(PathBuf::from("/opt/custom/engines"))
    );
    assert_eq!(
        parsed.strategies_path,
        Some(PathBuf::from("/home/user/my=strategies"))
    );
    assert_eq!(parsed.log_dir, Some(PathBuf::from("/var/log/zapret hub")));

    let rendered = parsed.render();
    assert!(rendered.contains("engine_path = /opt/custom/engines\n"));
    assert!(rendered.contains("strategies_path = /home/user/my=strategies\n"));
    assert!(rendered.contains("log_dir = /var/log/zapret hub\n"));
    assert_eq!(AppSettings::parse(&rendered), parsed);

    let cleared = AppSettings::parse("engine_path = \nstrategies_path =\nlog_dir = \n");
    assert_eq!(cleared, AppSettings::default());
}

#[cfg(unix)]
#[test]
fn instance_listener_allows_only_one_primary() {
    let path = std::env::temp_dir().join(format!(
        "zapret-hub-instance-test-{}.sock",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);

    let primary = match InstanceListener::acquire(&path).unwrap() {
        InstanceAcquire::Primary(listener) => listener,
        InstanceAcquire::Secondary => panic!("first acquire must be primary"),
    };
    assert!(matches!(
        InstanceListener::acquire(&path).unwrap(),
        InstanceAcquire::Secondary
    ));
    assert!(primary.wait_for_show());

    drop(primary);
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn instance_listener_replaces_a_stale_socket() {
    let path =
        std::env::temp_dir().join(format!("zapret-hub-stale-test-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    drop(UnixListener::bind(&path).unwrap());
    assert!(path.exists());

    let primary = match InstanceListener::acquire(&path).unwrap() {
        InstanceAcquire::Primary(listener) => listener,
        InstanceAcquire::Secondary => panic!("stale socket must be replaced"),
    };
    drop(primary);
    let _ = std::fs::remove_file(&path);
}

#[cfg(windows)]
#[test]
fn named_instance_allows_only_one_primary() {
    let suffix = format!("{}-{}", std::process::id(), line!());
    let mutex = format!("Local\\zapret-hub-test-mutex-{suffix}");
    let event = format!("Local\\zapret-hub-test-event-{suffix}");

    let primary = match InstanceListener::acquire_named(&mutex, &event).unwrap() {
        InstanceAcquire::Primary(listener) => listener,
        InstanceAcquire::Secondary => panic!("first acquire must be primary"),
    };
    assert!(matches!(
        InstanceListener::acquire_named(&mutex, &event).unwrap(),
        InstanceAcquire::Secondary
    ));
    assert!(primary.wait_for_show());
    drop(primary);

    assert!(matches!(
        InstanceListener::acquire_named(&mutex, &event).unwrap(),
        InstanceAcquire::Primary(_)
    ));
}

#[test]
fn tray_menu_reflects_state_and_actions() {
    let mut state = TrayState::default();
    state.update(
        false,
        None,
        vec![
            TrayStrategy {
                id: "a".into(),
                name: "A".into(),
            },
            TrayStrategy {
                id: "b".into(),
                name: "B".into(),
            },
        ],
        Language::English,
    );
    let menu = build_tray_menu(&state);
    assert!(
        menu.children
            .iter()
            .any(|item| item.label == "Start zapret2")
    );
    assert_eq!(tray_action_for(&menu, 1), Some(TrayAction::Open));
    assert_eq!(tray_action_for(&menu, 11), Some(TrayAction::ToggleService));
    assert_eq!(
        tray_action_for(&menu, 100),
        Some(TrayAction::ApplyStrategy("a".into()))
    );
    let strategies = find_tray_item(&menu, 20).unwrap();
    assert_eq!(strategies.children.len(), 2);
    assert_eq!(
        strategies.children[0].kind,
        TrayMenuKind::Radio { checked: false }
    );

    let revision = state.revision;
    let strategies = state.strategies.clone();
    assert!(state.update(true, Some("b".into()), strategies, Language::English));
    assert!(state.revision > revision);
    let strategies = state.strategies.clone();
    assert!(!state.update(true, Some("b".into()), strategies, Language::English));
    let menu = build_tray_menu(&state);
    assert!(
        menu.children
            .iter()
            .any(|item| item.label == "Stop zapret2")
    );

    let revision = state.revision;
    let strategies = state.strategies.clone();
    assert!(
        state.update(true, Some("b".into()), strategies, Language::Russian),
        "changing the language must bump the revision"
    );
    assert!(state.revision > revision);
    let menu = build_tray_menu(&state);
    assert!(
        menu.children
            .iter()
            .any(|item| item.label == "Остановить zapret2")
    );
    assert!(
        menu.children
            .iter()
            .any(|item| item.label == "zapret2: работает")
    );
    assert_eq!(tray_action_for(&menu, 901), Some(TrayAction::Quit));
    assert!(
        menu.children
            .iter()
            .any(|item| item.label == "Выйти из zapret-hub")
    );
    let strategies = find_tray_item(&menu, 20).unwrap();
    assert!(
        strategies
            .children
            .iter()
            .any(|item| { item.id == 101 && item.kind == TrayMenuKind::Radio { checked: true } })
    );
}

#[test]
fn parse_hypr_workspace_name_reads_json() {
    assert_eq!(
            parse_hypr_workspace_name(
                "{\n    \"address\": \"1\",\n    \"id\": 1,\n    \"name\": \"1\",\n    \"monitor\": \"DP-1\"\n}"
            )
            .as_deref(),
            Some("1")
        );
    assert_eq!(
        parse_hypr_workspace_name(r#"{"name":"special:magic"}"#).as_deref(),
        Some("special:magic")
    );
    assert_eq!(parse_hypr_workspace_name("garbage"), None);
}

#[test]
fn tray_icon_ico_has_a_single_32bit_entry() {
    let ico = tray_icon_ico();
    let size = TRAY_ICON_SIZE;
    let xor_size = (size * size * 4) as usize;
    let mask_row = (size.div_ceil(32) * 4) as usize;
    let mask_size = mask_row * size as usize;
    let image_size = 40 + xor_size + mask_size;

    assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
    assert_eq!(ico[6], size as u8);
    assert_eq!(ico[7], size as u8);
    assert_eq!(u16::from_le_bytes([ico[10], ico[11]]), 1);
    assert_eq!(u16::from_le_bytes([ico[12], ico[13]]), 32);
    assert_eq!(
        u32::from_le_bytes([ico[14], ico[15], ico[16], ico[17]]),
        image_size as u32
    );
    assert_eq!(u32::from_le_bytes([ico[18], ico[19], ico[20], ico[21]]), 22);
    assert_eq!(ico.len(), 22 + image_size);

    let image = &ico[22..];
    assert_eq!(&image[8..12], &((size as i32) * 2).to_le_bytes());
    assert!(image.windows(4).any(|px| px == [94, 197, 34, 255]));
}

#[test]
fn settings_categories_have_stable_labels_and_ids() {
    assert_eq!(SettingsCategory::default(), SettingsCategory::Appearance);
    assert_eq!(
        SettingsCategory::ALL.map(SettingsCategory::id),
        [
            "settings-appearance",
            "settings-language",
            "settings-window",
            "settings-startup",
            "settings-paths"
        ]
    );
    assert_eq!(
        SettingsCategory::ALL.map(|category| category.label(Language::English)),
        ["Appearance", "Language", "Window", "Startup", "Paths"]
    );
    assert_eq!(
        SettingsCategory::ALL.map(|category| category.label(Language::Russian)),
        ["Оформление", "Язык", "Окно", "Автозапуск", "Пути"]
    );
    for language in Language::ALL {
        assert!(
            SettingsCategory::ALL
                .iter()
                .all(|category| !category.description(language).is_empty())
        );
    }
}

#[test]
fn tray_icon_is_argb_with_transparent_corners() {
    let data = tray_icon_argb();
    assert_eq!(data.len(), (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize);
    assert_eq!(&data[0..4], &[0, 0, 0, 0]);
    assert!(
        data.chunks(4)
            .any(|pixel| pixel[0] == 255 && pixel[2] == 197 && pixel[3] == 94)
    );
}
