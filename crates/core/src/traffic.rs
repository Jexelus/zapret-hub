use crate::prelude::*;

/// Number of throughput samples kept for the traffic chart.
///
/// At the 2 s refresh interval this covers the last 3 minutes.
pub const TRAFFIC_HISTORY_LEN: usize = 90;
pub fn parse_net_dev(text: &str) -> TrafficCounters {
    let mut totals = TrafficCounters::default();

    for line in text.lines() {
        let Some((name, fields)) = line.split_once(':') else {
            continue;
        };
        if name.trim() == "lo" {
            continue;
        }

        let mut fields = fields.split_whitespace();
        let Some(rx_bytes) = fields.next().and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };
        // Receive columns 1-7 are packets, errors, drops, fifo, frame,
        // compressed and multicast; transmit bytes is the ninth column.
        let Some(tx_bytes) = fields.nth(7).and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };

        totals.rx_bytes = totals.rx_bytes.saturating_add(rx_bytes);
        totals.tx_bytes = totals.tx_bytes.saturating_add(tx_bytes);
    }

    totals
}

/// One interface row used to aggregate traffic counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InterfaceCounters {
    /// Bytes received since boot.
    pub rx_bytes: u64,
    /// Bytes transmitted since boot.
    pub tx_bytes: u64,
    /// Whether the interface is operationally up.
    pub up: bool,
    /// Whether this is the loopback interface.
    pub loopback: bool,
}

/// Sums the counters of all up, non-loopback interfaces.
pub fn sum_interface_counters(rows: &[InterfaceCounters]) -> TrafficCounters {
    let mut totals = TrafficCounters::default();
    for row in rows {
        if !row.up || row.loopback {
            continue;
        }
        totals.rx_bytes = totals.rx_bytes.saturating_add(row.rx_bytes);
        totals.tx_bytes = totals.tx_bytes.saturating_add(row.tx_bytes);
    }
    totals
}

/// Reads the current kernel interface counters.
///
/// Linux parses `/proc/net/dev`; Windows uses the IP Helper `GetIfTable2`
/// table and skips loopback/down interfaces.
pub fn read_traffic_counters() -> Option<TrafficCounters> {
    #[cfg(unix)]
    {
        std::fs::read_to_string("/proc/net/dev")
            .ok()
            .map(|text| parse_net_dev(&text))
    }
    #[cfg(windows)]
    {
        read_windows_traffic()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

#[cfg(windows)]
fn read_windows_traffic() -> Option<TrafficCounters> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: GetIfTable2 fills a table allocated by the IP Helper API; the
    // pointer is freed with FreeMibTable before returning.
    let status = unsafe { GetIfTable2(&mut table) };
    if status != 0 || table.is_null() {
        return None;
    }

    // SAFETY: a successful GetIfTable2 call guarantees `NumEntries` valid rows
    // starting at `Table`.
    let rows = unsafe {
        std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
    };
    let counters: Vec<InterfaceCounters> = rows
        .iter()
        .map(|row| InterfaceCounters {
            rx_bytes: row.InOctets,
            tx_bytes: row.OutOctets,
            up: row.OperStatus == IfOperStatusUp,
            loopback: row.Type == IF_TYPE_SOFTWARE_LOOPBACK,
        })
        .collect();

    // SAFETY: `table` is the allocation returned by GetIfTable2.
    unsafe { FreeMibTable(table.cast()) };
    Some(sum_interface_counters(&counters))
}

/// Formats a byte-per-second rate in decimal units.
pub fn format_rate(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    if bytes_per_sec < 1_000.0 {
        format!("{bytes_per_sec:.0} B/s")
    } else if bytes_per_sec < 1_000_000.0 {
        format!("{:.1} KB/s", bytes_per_sec / 1_000.0)
    } else if bytes_per_sec < 1_000_000_000.0 {
        format!("{:.1} MB/s", bytes_per_sec / 1_000_000.0)
    } else {
        format!("{:.1} GB/s", bytes_per_sec / 1_000_000_000.0)
    }
}
/// Network byte counters read from the kernel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrafficCounters {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Throughput for one sample, in bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrafficPoint {
    pub rx_per_sec: f64,
    pub tx_per_sec: f64,
}

impl TrafficPoint {
    /// Converts two counter snapshots into a throughput sample.
    ///
    /// A counter that went backwards (an interface reset) yields zero for that
    /// direction, and a zero or negative interval yields a zero sample.
    pub fn between(previous: TrafficCounters, current: TrafficCounters, elapsed: Duration) -> Self {
        let seconds = elapsed.as_secs_f64();
        if seconds <= 0.0 {
            return Self::default();
        }

        Self {
            rx_per_sec: current.rx_bytes.saturating_sub(previous.rx_bytes) as f64 / seconds,
            tx_per_sec: current.tx_bytes.saturating_sub(previous.tx_bytes) as f64 / seconds,
        }
    }

    /// Combined receive and transmit rate.
    pub fn total_per_sec(&self) -> f64 {
        self.rx_per_sec + self.tx_per_sec
    }
}

/// Fixed-size rolling history of throughput samples.
#[derive(Debug)]
pub struct TrafficTelemetry {
    history: VecDeque<TrafficPoint>,
    capacity: usize,
}

impl TrafficTelemetry {
    /// Creates an empty history holding at most `capacity` samples.
    pub fn new(capacity: usize) -> Self {
        Self {
            history: VecDeque::with_capacity(capacity),
            capacity: capacity.max(1),
        }
    }

    /// Appends a sample, dropping the oldest one when the history is full.
    pub fn push(&mut self, point: TrafficPoint) {
        if self.history.len() == self.capacity {
            self.history.pop_front();
        }
        self.history.push_back(point);
    }

    /// Samples from oldest to newest.
    pub fn points(&self) -> impl Iterator<Item = &TrafficPoint> + '_ {
        self.history.iter()
    }

    /// Most recent sample.
    pub fn latest(&self) -> Option<&TrafficPoint> {
        self.history.back()
    }

    /// Number of stored samples.
    pub fn len(&self) -> usize {
        self.history.len()
    }

    /// Whether no samples have been recorded.
    pub fn is_empty(&self) -> bool {
        self.history.is_empty()
    }

    /// Maximum number of samples kept.
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}
