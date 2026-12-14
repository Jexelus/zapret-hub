use crate::*;

/// One endpoint checked by a strategy test.
///
/// Mirrors the `targets.txt` format used by Flowseal's test script: a URL entry
/// is checked over HTTP and TLS and pinged, while a `PING:` entry is pinged
/// only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckTarget {
    /// Display name from the left-hand side of the entry.
    pub name: String,
    /// URL to request, when the entry is an HTTP target.
    pub url: Option<String>,
    /// Host to ping, when one is available.
    pub ping: Option<String>,
}

/// Parses a `targets.txt` list.
///
/// Lines use `Name = "https://host/path"` or `Name = "PING:1.2.3.4"`.
/// Comments and malformed lines are skipped. URL targets also derive a ping
/// host from the URL authority.
pub fn parse_check_targets(text: &str) -> Vec<CheckTarget> {
    let mut targets = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }

        let value = strip_quotes(value.trim());
        if let Some(host) = value.strip_prefix("PING:") {
            let host = host.trim();
            if !host.is_empty() {
                targets.push(CheckTarget {
                    name: name.to_string(),
                    url: None,
                    ping: Some(host.to_string()),
                });
            }
            continue;
        }

        if value.starts_with("http://") || value.starts_with("https://") {
            let host = value
                .split_once("://")
                .and_then(|(_, rest)| rest.split('/').next())
                .filter(|host| !host.is_empty())
                .map(str::to_string);
            targets.push(CheckTarget {
                name: name.to_string(),
                url: Some(value.to_string()),
                ping: host,
            });
        }
    }

    targets
}

/// Protocol used by one target check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckProtocol {
    /// Plain HTTP/1.1.
    Http11,
    /// TLS 1.2.
    Tls12,
    /// TLS 1.3.
    Tls13,
}

impl CheckProtocol {
    /// All protocols, in display order.
    pub const ALL: [Self; 3] = [Self::Http11, Self::Tls12, Self::Tls13];

    /// Short label used in the results table.
    pub fn label(self) -> &'static str {
        match self {
            Self::Http11 => "HTTP",
            Self::Tls12 => "TLS1.2",
            Self::Tls13 => "TLS1.3",
        }
    }

    /// Extra `curl` arguments that pin the protocol.
    pub fn curl_args(self) -> &'static [&'static str] {
        match self {
            Self::Http11 => &["--http1.1"],
            Self::Tls12 => &["--tlsv1.2", "--tls-max", "1.2"],
            Self::Tls13 => &["--tlsv1.3", "--tls-max", "1.3"],
        }
    }
}

/// Outcome of one protocol probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    /// The request completed.
    Ok,
    /// A certificate or DNS-hijack error: the strategy is not working here.
    Ssl,
    /// The local curl does not support the protocol; retry with another one.
    Unsupported,
    /// Any other failure.
    Error,
}

impl CheckStatus {
    /// Short label used in the results table.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Ssl => "SSL",
            Self::Unsupported => "UNSUP",
            Self::Error => "ERROR",
        }
    }

    /// Whether the probe completed successfully.
    pub fn is_ok(self) -> bool {
        self == Self::Ok
    }
}

/// Classifies a `curl` run the same way Flowseal's test script does.
pub fn classify_curl(outcome: &CommandOutcome) -> CheckStatus {
    let stderr = outcome.stderr.to_lowercase();
    let hijack = stderr.contains("could not resolve host")
        || stderr.contains("certificate")
        || stderr.contains("self-signed")
        || stderr.contains("self signed");
    if hijack {
        return CheckStatus::Ssl;
    }

    let unsupported = outcome.code == Some(35)
        || stderr.contains("does not support")
        || stderr.contains("not supported")
        || stderr.contains("unsupported protocol")
        || stderr.contains("unrecognized option")
        || stderr.contains("unknown option")
        || stderr.contains("unsupported option")
        || stderr.contains("unsupported feature")
        || stderr.contains("schannel");
    if unsupported {
        return CheckStatus::Unsupported;
    }

    if outcome.success {
        CheckStatus::Ok
    } else {
        CheckStatus::Error
    }
}

/// Result of one target/protocol check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetProbe {
    /// Classification of the request.
    pub status: CheckStatus,
    /// HTTP status code reported by curl, when there is one.
    pub http_code: Option<u16>,
}

/// Runs one `curl` probe for a URL target and the selected protocol.
///
/// Returns `None` for ping-only targets. The command is built from the same
/// options Flowseal's standard tests use: HEAD request, no proxy, a short
/// connect timeout and the protocol pinned on the command line.
pub fn probe_target<R: CommandRunner>(
    runner: &R,
    target: &CheckTarget,
    protocol: CheckProtocol,
    timeout_secs: u64,
) -> Option<TargetProbe> {
    probe_target_on(Platform::current(), runner, target, protocol, timeout_secs)
}

/// [`probe_target`] for an explicit platform.
///
/// Windows curl writes to `NUL` instead of `/dev/null`.
pub fn probe_target_on<R: CommandRunner>(
    platform: Platform,
    runner: &R,
    target: &CheckTarget,
    protocol: CheckProtocol,
    timeout_secs: u64,
) -> Option<TargetProbe> {
    let url = target.url.as_deref()?;
    let timeout = timeout_secs.max(1);
    let timeout_arg = timeout.to_string();
    let connect_arg = timeout.min(3).to_string();
    let null_device = match platform {
        Platform::Linux => "/dev/null",
        Platform::Windows => "NUL",
    };

    let mut args = vec![
        "-q",
        "--noproxy",
        "*",
        "-I",
        "-s",
        "-m",
        timeout_arg.as_str(),
        "--connect-timeout",
        connect_arg.as_str(),
        "-o",
        null_device,
        "-w",
        "%{http_code}",
        "--show-error",
    ];
    args.extend_from_slice(protocol.curl_args());
    args.push(url);

    let outcome = runner.run("curl", &args);
    Some(TargetProbe {
        status: classify_curl(&outcome),
        http_code: parse_http_code(&outcome.stdout),
    })
}

/// Parses the `%{http_code}` value printed by curl. `000` means no response.
pub fn parse_http_code(stdout: &str) -> Option<u16> {
    stdout.trim().parse::<u16>().ok().filter(|code| *code != 0)
}

/// Whether a ping target answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PingStatus {
    /// The host answered; the round-trip time in milliseconds when reported.
    Replied(Option<f64>),
    /// No reply within the timeout.
    Timeout,
}

impl PingStatus {
    /// Short label used in the results table.
    pub fn label(self, language: Language) -> String {
        match self {
            Self::Replied(Some(ms)) if ms < 10.0 => format!("{ms:.1} ms"),
            Self::Replied(Some(ms)) => format!("{ms:.0} ms"),
            Self::Replied(None) => language.pick("reply", "ответ").to_string(),
            Self::Timeout => language.pick("timeout", "таймаут").to_string(),
        }
    }
}

/// Sends one ICMP echo request through `runner`.
pub fn probe_ping<R: CommandRunner>(runner: &R, host: &str) -> PingStatus {
    probe_ping_on(Platform::current(), runner, host)
}

/// [`probe_ping`] for an explicit platform.
///
/// Linux uses `-c/-W`, Windows uses `-n/-w` with millisecond timeouts.
pub fn probe_ping_on<R: CommandRunner>(platform: Platform, runner: &R, host: &str) -> PingStatus {
    let outcome = match platform {
        Platform::Linux => runner.run("ping", &["-c", "1", "-W", "1", host]),
        Platform::Windows => runner.run("ping", &["-n", "1", "-w", "1000", host]),
    };
    if outcome.success {
        PingStatus::Replied(parse_ping_time(&outcome.stdout))
    } else {
        PingStatus::Timeout
    }
}

/// Extracts the round-trip time from `ping` output, in milliseconds.
///
/// Handles `time=12.3ms` and Windows' `time<1ms` form; the latter is reported
/// as a half millisecond so the UI can still show a sub-millisecond reply.
pub fn parse_ping_time(stdout: &str) -> Option<f64> {
    stdout.split_whitespace().find_map(|token| {
        if let Some(value) = token.strip_prefix("time<") {
            return value
                .trim_end_matches("ms")
                .parse::<f64>()
                .ok()
                .map(|_| 0.5);
        }
        token
            .strip_prefix("time=")
            .map(|value| value.trim_end_matches("ms"))
            .and_then(|value| value.parse::<f64>().ok())
    })
}
