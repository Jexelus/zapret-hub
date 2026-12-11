use super::*;

#[test]
fn parse_net_dev_sums_non_loopback_interfaces() {
    let text = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 0 0 0 0 0 0 0 2000 0 0 0 0 0 0 0
  eth0: 5000 0 0 0 0 0 0 0 3000 0 0 0 0 0 0 0
 wlan0: 7000 0 0 0 0 0 0 0 9000 0 0 0 0 0 0 0
";

    assert_eq!(
        parse_net_dev(text),
        TrafficCounters {
            rx_bytes: 12_000,
            tx_bytes: 12_000,
        }
    );
}

#[test]
fn parse_net_dev_skips_malformed_lines() {
    let text = "no colon here\neth0: notanumber 0 0 0 0 0 0 0 0 0 0 0 0 0 0\nlo: 1 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0\n";
    assert_eq!(parse_net_dev(text), TrafficCounters::default());
}

#[test]
fn parse_net_dev_of_empty_output_is_zero() {
    assert_eq!(parse_net_dev(""), TrafficCounters::default());
}

#[test]
fn sum_interface_counters_skips_loopback_and_down_interfaces() {
    let rows = [
        InterfaceCounters {
            rx_bytes: 100,
            tx_bytes: 200,
            up: true,
            loopback: false,
        },
        InterfaceCounters {
            rx_bytes: 1_000,
            tx_bytes: 2_000,
            up: true,
            loopback: true,
        },
        InterfaceCounters {
            rx_bytes: 300,
            tx_bytes: 400,
            up: false,
            loopback: false,
        },
        InterfaceCounters {
            rx_bytes: 500,
            tx_bytes: 600,
            up: true,
            loopback: false,
        },
    ];

    assert_eq!(
        sum_interface_counters(&rows),
        TrafficCounters {
            rx_bytes: 600,
            tx_bytes: 800,
        }
    );
    assert_eq!(sum_interface_counters(&[]), TrafficCounters::default());
}

#[test]
fn traffic_point_between_computes_rates() {
    let point = TrafficPoint::between(
        TrafficCounters {
            rx_bytes: 1_000,
            tx_bytes: 500,
        },
        TrafficCounters {
            rx_bytes: 3_000,
            tx_bytes: 1_500,
        },
        Duration::from_secs(2),
    );

    assert_eq!(
        point,
        TrafficPoint {
            rx_per_sec: 1_000.0,
            tx_per_sec: 500.0,
        }
    );
    assert_eq!(point.total_per_sec(), 1_500.0);
}

#[test]
fn traffic_point_handles_counter_reset_and_zero_interval() {
    let reset = TrafficPoint::between(
        TrafficCounters {
            rx_bytes: 10_000,
            tx_bytes: 10_000,
        },
        TrafficCounters {
            rx_bytes: 1_000,
            tx_bytes: 500,
        },
        Duration::from_secs(1),
    );
    assert_eq!(reset, TrafficPoint::default());

    let instant = TrafficPoint::between(
        TrafficCounters::default(),
        TrafficCounters {
            rx_bytes: 1_000,
            tx_bytes: 1_000,
        },
        Duration::ZERO,
    );
    assert_eq!(instant, TrafficPoint::default());
}

#[test]
fn traffic_telemetry_keeps_only_latest_samples() {
    let mut telemetry = TrafficTelemetry::new(2);
    telemetry.push(TrafficPoint {
        rx_per_sec: 1.0,
        tx_per_sec: 0.0,
    });
    telemetry.push(TrafficPoint {
        rx_per_sec: 2.0,
        tx_per_sec: 0.0,
    });
    telemetry.push(TrafficPoint {
        rx_per_sec: 3.0,
        tx_per_sec: 0.0,
    });

    assert_eq!(telemetry.len(), 2);
    assert_eq!(telemetry.capacity(), 2);
    assert_eq!(telemetry.latest().unwrap().rx_per_sec, 3.0);
    let rx: Vec<f64> = telemetry.points().map(|point| point.rx_per_sec).collect();
    assert_eq!(rx, vec![2.0, 3.0]);
}

#[test]
fn traffic_telemetry_starts_empty_and_capacity_is_at_least_one() {
    let telemetry = TrafficTelemetry::new(0);
    assert!(telemetry.is_empty());
    assert_eq!(telemetry.latest(), None);
    assert_eq!(telemetry.capacity(), 1);
}

#[test]
fn format_rate_uses_decimal_units() {
    assert_eq!(format_rate(0.0), "0 B/s");
    assert_eq!(format_rate(-1.0), "0 B/s");
    assert_eq!(format_rate(f64::NAN), "0 B/s");
    assert_eq!(format_rate(512.0), "512 B/s");
    assert_eq!(format_rate(1_500.0), "1.5 KB/s");
    assert_eq!(format_rate(2_500_000.0), "2.5 MB/s");
    assert_eq!(format_rate(1_500_000_000.0), "1.5 GB/s");
}

#[test]
fn short_version_extracts_the_version_token() {
    assert_eq!(
        short_version("github version v1.0.8 (93fbe9af) lua_compat_ver 6"),
        "v1.0.8"
    );
    assert_eq!(short_version("version v2.0"), "v2.0");
    assert_eq!(short_version("nfqws2 v1.2.3"), "nfqws2 v1.2.3");
    assert_eq!(short_version("nfqws2 not found"), "nfqws2 not found");
    assert_eq!(short_version(""), "");
}
