use super::common::*;
use super::*;

#[test]
fn parse_check_targets_reads_urls_pings_and_comments() {
    let text = "# targets\n\
            Discord = \"https://discord.com/app\"\n\
            DNS = \"PING:1.1.1.1\"\n\
            Bad =\n\
            NotUrl = \"ftp://example.com\"\n";
    let targets = parse_check_targets(text);

    assert_eq!(
        targets,
        vec![
            CheckTarget {
                name: "Discord".into(),
                url: Some("https://discord.com/app".into()),
                ping: Some("discord.com".into()),
            },
            CheckTarget {
                name: "DNS".into(),
                url: None,
                ping: Some("1.1.1.1".into()),
            },
        ]
    );
    assert!(parse_check_targets("").is_empty());
}

#[test]
fn check_protocols_have_stable_labels_and_curl_args() {
    assert_eq!(
        CheckProtocol::ALL.map(CheckProtocol::label),
        ["HTTP", "TLS1.2", "TLS1.3"]
    );
    assert_eq!(
        CheckProtocol::Http11.curl_args().to_vec(),
        vec!["--http1.1"]
    );
    assert_eq!(
        CheckProtocol::Tls12.curl_args().to_vec(),
        vec!["--tlsv1.2", "--tls-max", "1.2"]
    );
}

#[test]
fn classify_curl_matches_flowseal_states() {
    let outcome = |success: bool, code: Option<i32>, stderr: &str| CommandOutcome {
        success,
        code,
        stderr: stderr.to_string(),
        ..Default::default()
    };

    assert_eq!(classify_curl(&outcome(true, Some(0), "")), CheckStatus::Ok);
    assert_eq!(
        classify_curl(&outcome(
            false,
            Some(60),
            "SSL certificate problem: self-signed certificate"
        )),
        CheckStatus::Ssl
    );
    assert_eq!(
        classify_curl(&outcome(false, Some(6), "Could not resolve host: x")),
        CheckStatus::Ssl
    );
    assert_eq!(
        classify_curl(&outcome(false, Some(35), "SSL_connect failed")),
        CheckStatus::Unsupported
    );
    assert_eq!(
        classify_curl(&outcome(false, Some(1), "Unsupported protocol")),
        CheckStatus::Unsupported
    );
    assert_eq!(
        classify_curl(&outcome(false, Some(28), "Operation timed out")),
        CheckStatus::Error
    );
}

#[test]
fn probe_target_builds_the_curl_command() {
    let runner = successful_runner();
    let target = CheckTarget {
        name: "X".into(),
        url: Some("https://example.com/".into()),
        ping: Some("example.com".into()),
    };

    let probe = probe_target(&runner, &target, CheckProtocol::Tls13, 5).unwrap();
    assert_eq!(probe.status, CheckStatus::Ok);
    assert_eq!(probe.http_code, None);

    let calls = runner.calls.borrow();
    let (program, args) = &calls[0];
    assert_eq!(program, "curl");
    for expected in ["-q", "--noproxy", "-I", "-m", "5", "--tlsv1.3", "1.3"] {
        assert!(args.iter().any(|arg| arg == expected), "missing {expected}");
    }
    assert_eq!(args.last().unwrap(), "https://example.com/");
}

#[test]
fn probe_target_on_windows_uses_nul_as_the_output_device() {
    let runner = successful_runner();
    let target = CheckTarget {
        name: "X".into(),
        url: Some("https://example.com/".into()),
        ping: None,
    };

    probe_target_on(
        Platform::Windows,
        &runner,
        &target,
        CheckProtocol::Http11,
        5,
    )
    .unwrap();

    let calls = runner.calls.borrow();
    let args = &calls[0].1;
    assert!(args.iter().any(|arg| arg == "NUL"));
    assert!(!args.iter().any(|arg| arg == "/dev/null"));
}

#[test]
fn probe_target_ignores_ping_only_targets() {
    let runner = successful_runner();
    let target = CheckTarget {
        name: "DNS".into(),
        url: None,
        ping: Some("1.1.1.1".into()),
    };

    assert!(probe_target(&runner, &target, CheckProtocol::Http11, 3).is_none());
    assert!(runner.calls.borrow().is_empty());
}

#[test]
fn parse_http_code_ignores_zero_and_garbage() {
    assert_eq!(parse_http_code("200\n"), Some(200));
    assert_eq!(parse_http_code(" 404 "), Some(404));
    assert_eq!(parse_http_code("000"), None);
    assert_eq!(parse_http_code(""), None);
    assert_eq!(parse_http_code("oops"), None);
}

#[test]
fn parse_ping_time_extracts_milliseconds() {
    assert_eq!(
        parse_ping_time("64 bytes from 1.1.1.1: time=12.3 ms"),
        Some(12.3)
    );
    assert_eq!(parse_ping_time("time=0.123ms"), Some(0.123));
    assert_eq!(parse_ping_time("Reply from 1.1.1.1: time<1ms"), Some(0.5));
    assert_eq!(parse_ping_time("time=7ms"), Some(7.0));
    assert_eq!(parse_ping_time("time<oops"), None);
    assert_eq!(parse_ping_time("no timing here"), None);
}

#[test]
fn probe_ping_on_windows_uses_windows_flags() {
    let runner = successful_runner();
    assert_eq!(
        probe_ping_on(Platform::Windows, &runner, "1.1.1.1"),
        PingStatus::Replied(None)
    );

    assert_eq!(
        runner.calls.borrow().as_slice(),
        &[(
            "ping".to_string(),
            vec![
                "-n".to_string(),
                "1".to_string(),
                "-w".to_string(),
                "1000".to_string(),
                "1.1.1.1".to_string()
            ],
        )]
    );
}

#[test]
fn probe_ping_reports_reply_or_timeout() {
    let replied = |_: &str, _: &[&str]| Some("time=9.5 ms\n".to_string());
    assert_eq!(
        probe_ping(&replied, "1.1.1.1"),
        PingStatus::Replied(Some(9.5))
    );

    let timeout = |_: &str, _: &[&str]| None;
    assert_eq!(probe_ping(&timeout, "1.1.1.1"), PingStatus::Timeout);
}

#[test]
fn ping_status_labels_round_to_milliseconds() {
    assert_eq!(
        PingStatus::Replied(Some(12.3)).label(Language::English),
        "12 ms"
    );
    assert_eq!(
        PingStatus::Replied(Some(0.4)).label(Language::English),
        "0.4 ms"
    );
    assert_eq!(PingStatus::Replied(None).label(Language::English), "reply");
    assert_eq!(PingStatus::Timeout.label(Language::English), "timeout");
    assert_eq!(PingStatus::Replied(None).label(Language::Russian), "ответ");
    assert_eq!(PingStatus::Timeout.label(Language::Russian), "таймаут");
}

#[test]
fn check_timeout_is_five_seconds() {
    assert_eq!(CHECK_TIMEOUT_SECS, 5);
}
