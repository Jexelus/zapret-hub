use super::common::*;
use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "zapret-hub-autostart-{name}-{}-{unique}",
        std::process::id()
    ))
}

#[test]
fn linux_autostart_entry_quotes_paths_with_spaces() {
    let entry = linux_autostart_entry(Path::new("/home/user/My Apps/zapret-hub"));

    assert!(entry.starts_with("[Desktop Entry]\n"));
    assert!(entry.contains("Name=zapret-hub"));
    assert!(entry.contains("Exec=\"/home/user/My Apps/zapret-hub\""));
    assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
}

#[test]
fn linux_autostart_entry_escapes_reserved_characters() {
    let entry = linux_autostart_entry(Path::new("/opt/My $App/100%/zapret-hub"));

    assert!(entry.contains(r#"Exec="/opt/My \$App/100%%/zapret-hub""#));
}

#[test]
fn linux_autostart_toggle_writes_and_removes_the_entry() {
    let dir = temp_dir("linux");
    assert!(!linux_autostart_enabled(&dir));

    let exe = Path::new("/opt/zapret-hub/zapret-hub");
    set_linux_autostart(&dir, exe, true).unwrap();
    assert!(linux_autostart_enabled(&dir));
    let text = std::fs::read_to_string(linux_autostart_path(&dir)).unwrap();
    assert_eq!(text, linux_autostart_entry(exe));

    set_linux_autostart(&dir, exe, false).unwrap();
    assert!(!linux_autostart_enabled(&dir));
    // Removing a missing entry is not an error.
    set_linux_autostart(&dir, exe, false).unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn windows_run_value_quotes_the_executable() {
    assert_eq!(
        windows_run_value(Path::new(r"C:\Program Files\zapret-hub\zapret-hub.exe")),
        r#""C:\Program Files\zapret-hub\zapret-hub.exe""#
    );
}

#[test]
fn windows_autostart_uses_the_per_user_run_key() {
    let runner = successful_runner();
    set_windows_autostart(&runner, Path::new(r"C:\Tools\zapret-hub.exe"), true).unwrap();

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "reg.exe");
    assert_eq!(
        calls[0].1,
        vec![
            "add".to_string(),
            WINDOWS_RUN_KEY.to_string(),
            "/v".to_string(),
            AUTOSTART_NAME.to_string(),
            "/t".to_string(),
            "REG_SZ".to_string(),
            "/d".to_string(),
            r#""C:\Tools\zapret-hub.exe""#.to_string(),
            "/f".to_string(),
        ]
    );

    let runner = successful_runner();
    set_windows_autostart(&runner, Path::new("ignored"), false).unwrap();
    let calls = runner.calls.borrow();
    assert_eq!(
        calls[0].1,
        vec![
            "delete".to_string(),
            WINDOWS_RUN_KEY.to_string(),
            "/v".to_string(),
            AUTOSTART_NAME.to_string(),
            "/f".to_string(),
        ]
    );
}

#[test]
fn windows_autostart_reports_failures_and_reads_state() {
    assert!(windows_autostart_enabled(&successful_runner()));
    assert!(!windows_autostart_enabled(&failing_runner("not found")));

    let error = set_windows_autostart(&failing_runner("Access is denied."), Path::new("x"), true)
        .unwrap_err();
    assert!(error.contains("administrator"));
}
