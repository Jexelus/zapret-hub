use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_log(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("zapret-hub-watchdog-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("watchdog.log")
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn watchdog_log_path_is_the_requested_location_on_linux() {
    #[cfg(not(windows))]
    {
        assert_eq!(
            watchdog_log_path(),
            PathBuf::from("/tmp/zapret-hub/watchdog.log")
        );
        assert_eq!(WATCHDOG_LOG_PATH, "/tmp/zapret-hub/watchdog.log");
    }
    assert_eq!(WATCHDOG_RETENTION_DAYS, 7);
    assert_eq!(WATCHDOG_RETENTION, Duration::from_secs(7 * 24 * 60 * 60));
}

#[test]
fn watchdog_log_path_for_uses_a_custom_log_directory() {
    assert_eq!(watchdog_log_path_for(None), watchdog_log_path());
    assert_eq!(
        watchdog_log_path_for(Some(Path::new(""))),
        watchdog_log_path()
    );

    let dir = std::env::temp_dir().join(format!("zapret-hub-watchdog-dir-{}", std::process::id()));
    assert_eq!(watchdog_log_path_for(Some(&dir)), dir.join("watchdog.log"));

    let watchdog = Watchdog::for_log_dir(Some(&dir));
    assert_eq!(watchdog.path(), dir.join("watchdog.log"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clones_share_the_watchdog_path() {
    let first = temp_log("shared-first");
    let second = temp_log("shared-second");
    let watchdog = Watchdog::at(&first);
    let hook = watchdog.clone();

    watchdog.set_path(&second);
    assert_eq!(hook.path(), second);
    hook.connection("connection lost", "details");

    assert!(!first.exists());
    assert!(
        std::fs::read_to_string(&second)
            .unwrap()
            .contains("connection lost")
    );

    let _ = std::fs::remove_dir_all(first.parent().unwrap());
    let _ = std::fs::remove_dir_all(second.parent().unwrap());
}

#[test]
fn watchdog_timestamps_round_trip_through_utc_format() {
    assert_eq!(format_watchdog_timestamp(at(0)), "1970-01-01T00:00:00Z");
    assert_eq!(
        format_watchdog_timestamp(at(1_700_000_000)),
        "2023-11-14T22:13:20Z"
    );
    // 2024 is a leap year, 2100 is not.
    assert_eq!(
        format_watchdog_timestamp(at(1_709_164_800)),
        "2024-02-29T00:00:00Z"
    );
    assert_eq!(
        format_watchdog_timestamp(at(4_107_542_400)),
        "2100-03-01T00:00:00Z"
    );

    for seconds in [
        0,
        1,
        951_782_400,
        1_700_000_000,
        1_709_164_800,
        4_107_542_400,
    ] {
        let formatted = format_watchdog_timestamp(at(seconds));
        assert_eq!(
            parse_watchdog_timestamp(&formatted),
            Some(at(seconds)),
            "round trip failed for {formatted}"
        );
    }
}

#[test]
fn watchdog_timestamp_rejects_malformed_values() {
    assert_eq!(parse_watchdog_timestamp("not-a-date"), None);
    assert_eq!(parse_watchdog_timestamp("2026-13-01T00:00:00Z"), None);
    assert_eq!(parse_watchdog_timestamp("2026-02-30T00:00:00Z"), None);
    assert_eq!(parse_watchdog_timestamp("2026-01-01T24:00:00Z"), None);
    assert_eq!(parse_watchdog_timestamp("2026-01-01T00:00:60Z"), None);
    assert_eq!(parse_watchdog_timestamp("2026-01-01T00:00:00"), None);
}

#[test]
fn format_entry_includes_kind_context_detail_and_backtrace() {
    let entry = format_watchdog_entry(
        at(1_700_000_000),
        WatchdogKind::Check,
        "strategy check failed",
        "line one\nline two",
        "   0: foo\n   1: bar",
    );

    assert!(entry.starts_with("[2023-11-14T22:13:20Z] [check] strategy check failed\n"));
    assert!(entry.contains("  line one\n  line two\n"));
    assert!(entry.contains("Backtrace:\n"));
    assert!(entry.contains("     0: foo\n"));
    assert!(entry.contains("     1: bar\n"));
}

#[test]
fn record_creates_directories_and_writes_full_backtrace() {
    let path = temp_log("record");
    let watchdog = Watchdog::at(&path);
    assert_eq!(watchdog.path(), path);

    watchdog
        .record(
            WatchdogKind::Connection,
            "target check failed: Discord",
            "HTTP=ERROR, TLS1.2=SSL",
        )
        .unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("] [connection] target check failed: Discord\n"));
    assert!(text.contains("  HTTP=ERROR, TLS1.2=SSL\n"));
    let (_, frames) = text.split_once("Backtrace:\n").expect("backtrace section");
    assert!(
        frames.lines().any(|line| !line.trim().is_empty()),
        "expected captured backtrace frames:\n{text}"
    );

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn record_appends_entries_and_prunes_older_than_a_week() {
    let path = temp_log("prune-record");
    let watchdog = Watchdog::at(&path);
    let now = SystemTime::now();
    let eight_days_ago = now - Duration::from_secs(8 * 24 * 60 * 60);
    let six_days_ago = now - Duration::from_secs(6 * 24 * 60 * 60);

    let old = format_watchdog_entry(
        eight_days_ago,
        WatchdogKind::Connection,
        "old failure",
        "old detail",
        "   0: old frame",
    );
    let recent = format_watchdog_entry(
        six_days_ago,
        WatchdogKind::Check,
        "recent failure",
        "recent detail",
        "   0: recent frame",
    );
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{old}{recent}")).unwrap();

    watchdog
        .record(WatchdogKind::Check, "new failure", "new detail")
        .unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("old failure"));
    assert!(!text.contains("old frame"));
    assert!(!text.contains("old detail"));
    assert!(text.contains("recent failure"));
    assert!(text.contains("recent frame"));
    assert!(text.contains("new failure"));
    assert_eq!(text.matches("] [check] recent failure").count(), 1);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn prune_keeps_blocks_within_the_week_and_drops_whole_multiline_entries() {
    let path = temp_log("prune");
    let watchdog = Watchdog::at(&path);
    let now = at(1_800_000_000);
    let cutoff = now - WATCHDOG_RETENTION;

    let too_old = format_watchdog_entry(
        cutoff - Duration::from_secs(1),
        WatchdogKind::Check,
        "too old",
        "detail old",
        "   0: frame old",
    );
    let boundary = format_watchdog_entry(
        cutoff,
        WatchdogKind::Check,
        "at boundary",
        "detail boundary",
        "   0: frame boundary",
    );
    let newer = format_watchdog_entry(
        now - Duration::from_secs(60),
        WatchdogKind::Connection,
        "newer",
        "detail new",
        "   0: frame new",
    );
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{too_old}{boundary}{newer}")).unwrap();

    let removed = watchdog.prune(now).unwrap();
    assert_eq!(removed, 1);

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("too old"));
    assert!(!text.contains("frame old"));
    assert!(text.contains("at boundary"));
    assert!(text.contains("frame boundary"));
    assert!(text.contains("newer"));
    assert!(text.contains("frame new"));

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn prune_is_a_noop_when_the_log_is_missing_or_all_entries_are_fresh() {
    let path = temp_log("missing");
    assert_eq!(Watchdog::at(&path).prune(SystemTime::now()).unwrap(), 0);
    assert!(!path.exists());

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let fresh = format_watchdog_entry(
        SystemTime::now(),
        WatchdogKind::Lifecycle,
        "started",
        "",
        "   0: frame",
    );
    std::fs::write(&path, &fresh).unwrap();
    assert_eq!(Watchdog::at(&path).prune(SystemTime::now()).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), fresh);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn connection_watch_logs_only_unexpected_active_to_inactive_transitions() {
    let path = temp_log("connection-watch");
    let watchdog = Watchdog::at(&path);
    let mut watch = ConnectionWatch::new();

    // The first poll only establishes the baseline.
    assert!(!watch.observe_service(&watchdog, false, "zapret2"));
    assert!(!watch.observe_service(&watchdog, true, "zapret2"));
    assert!(!path.exists());

    // Staying active is not an error, while an active service that
    // disappears between two polls is reported.
    assert!(!watch.observe_service(&watchdog, true, "zapret2"));
    assert!(watch.observe_service(&watchdog, false, "zapret2"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("] [connection] zapret2 connection lost\n"));
    assert!(text.contains("previous poll and is now inactive"));
    assert!(text.contains("Backtrace:\n"));

    // A user-requested stop is not reported.
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(!watch.observe_service(&watchdog, true, "zapret2"));
    watch.expect_change();
    assert!(!watch.observe_service(&watchdog, false, "zapret2"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn convenience_helpers_write_typed_entries() {
    let path = temp_log("helpers");
    let watchdog = Watchdog::at(&path);
    watchdog.lifecycle("started", "version 1.0");
    watchdog.connection("proxy failed", "spawn error");
    watchdog.check("check failed", "boom");

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("] [lifecycle] started\n"));
    assert!(text.contains("] [connection] proxy failed\n"));
    assert!(text.contains("] [check] check failed\n"));

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn lifecycle_entries_omit_the_backtrace_section() {
    let path = temp_log("lifecycle-no-backtrace");
    let watchdog = Watchdog::at(&path);
    watchdog.lifecycle("watchdog started", "zapret-hub test");

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("] [lifecycle] watchdog started\n"));
    assert!(text.contains("  zapret-hub test\n"));
    assert!(!text.contains("\nBacktrace:\n"));
    assert!(!text.contains("watchdog::Watchdog"));

    watchdog.connection("proxy failed", "spawn error");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("\nBacktrace:\n").count(), 1);
    assert!(text.contains("] [connection] proxy failed\n"));

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
