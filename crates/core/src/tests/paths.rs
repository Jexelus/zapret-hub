use super::*;

fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<PathBuf> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| PathBuf::from(value))
    }
}

#[test]
fn linux_directories_prefer_xdg_then_home() {
    let env = env_of(&[
        ("XDG_CONFIG_HOME", "/xdg/config"),
        ("XDG_DATA_HOME", "/xdg/data"),
        ("XDG_CACHE_HOME", "/xdg/cache"),
        ("HOME", "/home/u"),
    ]);

    assert_eq!(
        config_dir_on(Platform::Linux, &env),
        Some(PathBuf::from("/xdg/config/zapret-hub"))
    );
    assert_eq!(
        data_dir_on(Platform::Linux, &env),
        Some(PathBuf::from("/xdg/data/zapret-hub"))
    );
    assert_eq!(
        cache_dir_on(Platform::Linux, &env),
        Some(PathBuf::from("/xdg/cache/zapret-hub"))
    );

    let home_only = env_of(&[("HOME", "/home/u")]);
    assert_eq!(
        config_dir_on(Platform::Linux, &home_only),
        Some(PathBuf::from("/home/u/.config/zapret-hub"))
    );
    assert_eq!(
        data_dir_on(Platform::Linux, &home_only),
        Some(PathBuf::from("/home/u/.local/share/zapret-hub"))
    );
    assert_eq!(
        cache_dir_on(Platform::Linux, &home_only),
        Some(PathBuf::from("/home/u/.cache/zapret-hub"))
    );

    let empty = env_of(&[("XDG_CONFIG_HOME", ""), ("HOME", "")]);
    assert_eq!(config_dir_on(Platform::Linux, &empty), None);
}

#[test]
fn user_paths_expand_a_leading_tilde() {
    let linux = env_of(&[("HOME", "/home/u")]);
    assert_eq!(
        expand_user_path_on(Platform::Linux, Path::new("~"), &linux),
        PathBuf::from("/home/u")
    );
    assert_eq!(
        expand_user_path_on(Platform::Linux, Path::new("~/engines"), &linux),
        PathBuf::from("/home/u/engines")
    );
    assert_eq!(
        expand_user_path_on(Platform::Linux, Path::new("/opt/zapret2"), &linux),
        PathBuf::from("/opt/zapret2")
    );
    assert_eq!(
        expand_user_path_on(Platform::Linux, Path::new("~other/x"), &linux),
        PathBuf::from("~other/x")
    );

    let windows = env_of(&[("USERPROFILE", r"C:\Users\u")]);
    assert_eq!(
        expand_user_path_on(Platform::Windows, Path::new(r"~\logs"), &windows),
        PathBuf::from(r"C:\Users\u").join("logs")
    );

    let empty = env_of(&[("HOME", "")]);
    assert_eq!(
        expand_user_path_on(Platform::Linux, Path::new("~/logs"), &empty),
        PathBuf::from("~/logs")
    );
}

#[test]
fn windows_directories_use_appdata_and_localappdata() {
    let appdata = r"C:\Users\u\AppData\Roaming";
    let local = r"C:\Users\u\AppData\Local";
    let profile = r"C:\Users\u";
    let env_pairs = [
        ("APPDATA", appdata),
        ("LOCALAPPDATA", local),
        ("USERPROFILE", profile),
    ];
    let env = env_of(&env_pairs);

    assert_eq!(
        config_dir_on(Platform::Windows, &env),
        Some(PathBuf::from(appdata).join("zapret-hub"))
    );
    assert_eq!(
        data_dir_on(Platform::Windows, &env),
        Some(PathBuf::from(local).join("zapret-hub"))
    );
    assert_eq!(
        cache_dir_on(Platform::Windows, &env),
        Some(PathBuf::from(local).join("zapret-hub"))
    );

    let profile_env = [("USERPROFILE", profile)];
    let profile_only = env_of(&profile_env);
    let home = PathBuf::from(profile);
    assert_eq!(
        config_dir_on(Platform::Windows, &profile_only),
        Some(home.join("AppData").join("Roaming").join("zapret-hub"))
    );
    assert_eq!(
        data_dir_on(Platform::Windows, &profile_only),
        Some(home.join("AppData").join("Local").join("zapret-hub"))
    );
}

#[test]
fn platform_parses_manifest_values() {
    assert_eq!(Platform::parse("linux"), Some(Platform::Linux));
    assert_eq!(Platform::parse(" Windows "), Some(Platform::Windows));
    assert_eq!(Platform::parse("win"), Some(Platform::Windows));
    assert_eq!(Platform::parse("macos"), None);

    assert_eq!(Platform::Linux.id(), "linux");
    assert_eq!(Platform::Windows.id(), "windows");
    assert_eq!(Platform::Linux.default_engine_id(), "zapret2");
    assert_eq!(Platform::Windows.default_engine_id(), "zapret2-windows");
    assert_eq!(Platform::current(), Platform::default());
    assert_eq!(Platform::current() == Platform::Windows, cfg!(windows));
}

#[test]
fn open_path_uses_the_platform_file_manager() {
    assert_eq!(
        Platform::Linux.open_path_command(Path::new("/opt/zapret2/strategies")),
        (
            "xdg-open".to_string(),
            vec!["/opt/zapret2/strategies".to_string()]
        )
    );
    assert_eq!(
        Platform::Windows.open_path_command(Path::new(r"C:\ProgramData\zapret")),
        (
            "powershell.exe".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                "Invoke-Item 'C:\\ProgramData\\zapret'".to_string()
            ]
        )
    );
    let quoted = Platform::Windows.open_path_command(Path::new(r"C:\it's here"));
    assert_eq!(quoted.1[3], "Invoke-Item 'C:\\it''s here'");
}

#[test]
fn open_url_uses_the_platform_opener() {
    assert_eq!(
        Platform::Linux.open_url_command("tg://proxy?server=127.0.0.1"),
        (
            "xdg-open".to_string(),
            vec!["tg://proxy?server=127.0.0.1".to_string()]
        )
    );
    assert_eq!(
        Platform::Windows.open_url_command("tg://proxy?server=127.0.0.1&port=1443"),
        (
            "powershell.exe".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                "Start-Process 'tg://proxy?server=127.0.0.1&port=1443'".to_string()
            ]
        )
    );
    let quoted = Platform::Windows.open_url_command("tg://proxy?secret=it's");
    assert_eq!(quoted.1[3], "Start-Process 'tg://proxy?secret=it''s'");
}
