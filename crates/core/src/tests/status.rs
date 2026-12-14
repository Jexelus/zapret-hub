use super::common::*;
use super::*;

#[test]
fn parse_active_accepts_exact_active_output() {
    assert!(parse_active("active\n"));
    assert!(parse_active("  active  "));
}

#[test]
fn parse_active_rejects_other_states() {
    for out in [
        "inactive\n",
        "failed\n",
        "active (running)\n",
        "activating\n",
        "",
    ] {
        assert!(!parse_active(out), "expected inactive for {out:?}");
    }
}

#[test]
fn parse_pid_reads_first_token() {
    assert_eq!(parse_pid("1234\n"), Some(1234));
    assert_eq!(parse_pid("  42 99\n"), Some(42));
    assert_eq!(parse_pid("0"), Some(0));
}

#[test]
fn parse_pid_handles_empty_and_garbage() {
    assert_eq!(parse_pid(""), None);
    assert_eq!(parse_pid("   \n"), None);
    assert_eq!(parse_pid("nfqws2\n"), None);
    assert_eq!(parse_pid("-1\n"), None);
}

#[test]
fn parse_version_keeps_first_line() {
    assert_eq!(parse_version("nfqws2 v1.2.3\nbuild xyz\n"), "nfqws2 v1.2.3");
    assert_eq!(parse_version("  v0.9  \n"), "v0.9");
}

#[test]
fn parse_version_falls_back_to_unknown() {
    assert_eq!(parse_version(""), VERSION_UNKNOWN);
}

#[test]
fn parse_checked_at_trims_output() {
    assert_eq!(parse_checked_at("12:34:56\n"), "12:34:56");
    assert_eq!(parse_checked_at(""), "");
}

#[test]
fn probe_builds_status_from_commands() {
    let stub = Stub {
        systemctl: Some("active\n"),
        pgrep: Some("4242\n"),
        version: Some("nfqws2 v1.2.3\nextra\n"),
        date: Some("09:41:00\n"),
        ..Default::default()
    };

    assert_eq!(
        ZapretStatus::probe(&stub, &Engine::default()),
        ZapretStatus {
            active: true,
            pid: Some(4242),
            version: "nfqws2 v1.2.3".into(),
            config: SYSTEM_CONFIG_PATH.into(),
            checked_at: "09:41:00".into(),
        }
    );
}

#[test]
fn probe_degrades_gracefully_when_commands_fail() {
    let status = ZapretStatus::probe(&Stub::default(), &Engine::default());

    assert!(!status.active);
    assert_eq!(status.pid, None);
    assert_eq!(status.version, "nfqws2 not found");
    assert_eq!(status.config, SYSTEM_CONFIG_PATH);
    assert_eq!(status.checked_at, "");
}

#[test]
fn probe_treats_inactive_service_and_empty_version_as_unknown() {
    let stub = Stub {
        systemctl: Some("inactive\n"),
        version: Some(""),
        ..Default::default()
    };
    let status = ZapretStatus::probe(&stub, &Engine::default());

    assert!(!status.active);
    assert_eq!(status.version, VERSION_UNKNOWN);
    assert_eq!(status.version_label(Language::English), VERSION_UNKNOWN);
    assert_eq!(status.version_label(Language::Russian), "неизвестно");
}

#[test]
fn probe_windows_reads_tasklist_and_local_time() {
    let stub = Stub {
        tasklist: Some("\"winws2.exe\",\"4242\",\"Console\",\"1\",\"18 000 K\"\n"),
        time: Some(" 9:41:00,12\n"),
        version: Some("winws2 v2.0.0\n"),
        ..Default::default()
    };
    let engine = windows_engine();
    let status = ZapretStatus::probe(&stub, &engine);

    assert!(status.active);
    assert_eq!(status.pid, Some(4242));
    assert_eq!(status.version, "winws2 v2.0.0");
    assert_eq!(status.config, engine.config.display().to_string());
    assert_eq!(status.checked_at, "09:41:00");
    assert_eq!(status.state_label(Language::English), "active");
    assert_eq!(status.state_label(Language::Russian), "работает");
    assert_eq!(
        status.pid_label("winws2.exe", Language::English),
        "winws2.exe · pid 4242"
    );
    assert_eq!(
        status.pid_label("winws2.exe", Language::Russian),
        "winws2.exe · pid 4242"
    );
}

#[test]
fn probe_prefers_a_version_file_over_running_the_binary() {
    let path = std::env::temp_dir().join(format!(
        "zapret-hub-version-file-test-{}",
        std::process::id()
    ));
    std::fs::write(&path, "winws2 2.0.0\n").unwrap();
    let mut engine = windows_engine();
    engine.version_file = Some(path.clone());
    let stub = Stub {
        tasklist: Some("\"winws2.exe\",\"7\",\"Console\",\"1\",\"1 K\"\n"),
        time: Some("10:00:00\n"),
        ..Default::default()
    };

    let status = ZapretStatus::probe(&stub, &engine);
    assert_eq!(status.version, "winws2 2.0.0");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn probe_windows_degrades_when_the_process_is_missing() {
    let stub = Stub {
        tasklist: Some("INFO: No tasks are running which match the specified criteria.\n"),
        time: Some("12:00:00\n"),
        ..Default::default()
    };
    let status = ZapretStatus::probe(&stub, &windows_engine());

    assert!(!status.active);
    assert_eq!(status.pid, None);
    assert_eq!(status.version, "winws2.exe not found");
    assert_eq!(
        status.version_label(Language::English),
        "winws2.exe not found"
    );
    assert_eq!(
        status.version_label(Language::Russian),
        "winws2.exe не найден"
    );
    assert_eq!(status.checked_at, "12:00:00");
}

#[test]
fn parse_tasklist_pid_reads_the_csv_pid_column() {
    assert_eq!(
        parse_tasklist_pid("\"winws2.exe\",\"1234\",\"Console\",\"1\",\"1 K\"\n"),
        Some(1234)
    );
    assert_eq!(
        parse_tasklist_pid(
            "some header\n\"winws2.exe\",\"77\",\"Console\",\"1\",\"1 K\"\n\"other.exe\",\"88\"\n"
        ),
        Some(77)
    );
    assert_eq!(parse_tasklist_pid(""), None);
    assert_eq!(parse_tasklist_pid("INFO: No tasks are running\n"), None);
    assert_eq!(parse_tasklist_pid("\"winws2.exe\",\"oops\"\n"), None);
}

#[test]
fn parse_windows_time_normalizes_fractional_and_short_hours() {
    assert_eq!(
        parse_windows_time("12:34:56.78\n").as_deref(),
        Some("12:34:56")
    );
    assert_eq!(
        parse_windows_time(" 9:05:07,50\n").as_deref(),
        Some("09:05:07")
    );
    assert_eq!(
        parse_windows_time("23:59:59\n").as_deref(),
        Some("23:59:59")
    );
    assert_eq!(parse_windows_time("24:00:00\n"), None);
    assert_eq!(parse_windows_time("not a time"), None);
    assert_eq!(parse_windows_time(""), None);
}

#[test]
fn state_label_reflects_activity() {
    let active = ZapretStatus {
        active: true,
        ..ZapretStatus::probe(&Stub::default(), &Engine::default())
    };
    let inactive = ZapretStatus {
        active: false,
        ..ZapretStatus::probe(&Stub::default(), &Engine::default())
    };

    assert_eq!(active.state_label(Language::English), "active");
    assert_eq!(inactive.state_label(Language::English), "inactive");
    assert_eq!(active.state_label(Language::Russian), "работает");
    assert_eq!(inactive.state_label(Language::Russian), "остановлен");
}

#[test]
fn pid_label_reports_pid_or_missing_process() {
    let mut status = ZapretStatus::probe(&Stub::default(), &Engine::default());
    assert_eq!(
        status.pid_label("nfqws2", Language::English),
        "nfqws2 process not running"
    );
    assert_eq!(
        status.pid_label("nfqws2", Language::Russian),
        "процесс nfqws2 не запущен"
    );

    status.pid = Some(777);
    assert_eq!(
        status.pid_label("nfqws2", Language::English),
        "nfqws2 · pid 777"
    );
    assert_eq!(
        status.pid_label("nfqws2", Language::Russian),
        "nfqws2 · pid 777"
    );
}

#[test]
fn checked_at_label_falls_back_to_em_dash() {
    let mut status = ZapretStatus::probe(&Stub::default(), &Engine::default());
    assert_eq!(status.checked_at_label(), "—");

    status.checked_at = "09:41:00".into();
    assert_eq!(status.checked_at_label(), "09:41:00");
}

#[test]
fn refresh_interval_is_two_seconds() {
    assert_eq!(REFRESH_INTERVAL, Duration::from_secs(2));
}
