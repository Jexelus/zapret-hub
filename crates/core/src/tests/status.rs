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

    assert_eq!(active.state_label(), "active");
    assert_eq!(inactive.state_label(), "inactive");
}

#[test]
fn pid_label_reports_pid_or_missing_process() {
    let mut status = ZapretStatus::probe(&Stub::default(), &Engine::default());
    assert_eq!(status.pid_label("nfqws2"), "nfqws2 process not running");

    status.pid = Some(777);
    assert_eq!(status.pid_label("nfqws2"), "nfqws2 · pid 777");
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
