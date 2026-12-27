use crate::app::prelude::*;

/// A one-line success or failure message shown under a control group.
pub(crate) struct Notice {
    pub(crate) ok: bool,
    pub(crate) text: String,
}

/// One row of the target-check table.
pub(crate) struct TargetRow {
    pub(crate) name: String,
    pub(crate) http: Option<CheckStatus>,
    pub(crate) tls12: Option<CheckStatus>,
    pub(crate) tls13: Option<CheckStatus>,
    pub(crate) ping: Option<PingStatus>,
}

/// Per-strategy isolated check state shown on the card.
#[derive(Clone)]
pub(crate) enum CheckUi {
    Running,
    Done { ok: usize, total: usize },
    Failed(String),
    Cancelled,
}

pub(crate) fn shorten(text: &str, max: usize) -> String {
    let mut result: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        result.push('…');
    }
    result
}

/// Used when the engine bundle has no `check/targets.txt`.
pub(crate) const FALLBACK_TARGETS: &str = "\
Discord = \"https://discord.com\"\n\
YouTube = \"https://www.youtube.com\"\n\
Google = \"https://www.google.com\"\n\
CloudflareDNS = \"PING:1.1.1.1\"\n";
