use super::*;

#[test]
fn settings_roundtrip_and_defaults() {
    assert!(AppSettings::default().close_to_tray);
    assert!(!AppSettings::parse("close_to_tray = false\n").close_to_tray);
    assert!(AppSettings::parse("# comment\nclose_to_tray = true\n").close_to_tray);
    assert!(AppSettings::parse("garbage").close_to_tray);

    let path =
        std::env::temp_dir().join(format!("zapret-hub-settings-test-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let settings = AppSettings {
        close_to_tray: false,
    };
    write_settings(&path, &settings).unwrap();
    assert_eq!(read_settings(&path), settings);
    assert_eq!(
        read_settings(&path.with_extension("missing")),
        AppSettings::default()
    );
    let _ = std::fs::remove_file(&path);
}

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
    assert!(state.update(true, Some("b".into()), strategies));
    assert!(state.revision > revision);
    let strategies = state.strategies.clone();
    assert!(!state.update(true, Some("b".into()), strategies));
    let menu = build_tray_menu(&state);
    assert!(
        menu.children
            .iter()
            .any(|item| item.label == "Stop zapret2")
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
fn tray_icon_is_argb_with_transparent_corners() {
    let data = tray_icon_argb();
    assert_eq!(data.len(), (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize);
    assert_eq!(&data[0..4], &[0, 0, 0, 0]);
    assert!(
        data.chunks(4)
            .any(|pixel| pixel[0] == 255 && pixel[2] == 197 && pixel[3] == 94)
    );
}
