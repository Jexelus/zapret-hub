//! GPUI-free core of zapret-hub.
//!
//! Everything that can be reasoned about without opening a window lives here:
//! parsing `systemctl` / `pgrep` output on Linux and `tasklist` output on
//! Windows, assembling [`ZapretStatus`] and formatting the labels shown in the
//! UI. Keeping this crate free of GPUI dependencies makes the logic
//! unit-testable with a plain `cargo test` on either platform.
//!
//! Command execution goes through the [`CommandRunner`] trait, so tests can
//! substitute canned output instead of touching the real system.
//!
//! The crate is split by concern:
//!
//! - `platform` / `paths` — host platform selection and per-platform app
//!   directories;
//! - `engine` / `manifest` / `runtime` — engine manifests, discovery and the
//!   installed runtime layout;
//! - `command` / `status` / `traffic` — external commands, status probing and
//!   traffic telemetry;
//! - `strategy` / `catalog` / `sandbox` — strategy presets, the git cache and
//!   isolated checks;
//! - `checks` / `hosts` — target probes and host list files;
//! - `settings` / `instance` / `tray` / `theme` — preferences, the single-instance
//!   socket, the tray menu model and UI tabs;
//! - `telegram` — the bundled MTProto proxy configuration;
//! - `watchdog` — the timestamped diagnostic log with full backtraces and a
//!   one-week retention limit.

mod autostart;
mod catalog;
mod checks;
mod command;
mod engine;
mod engine_bundle;
mod hosts;
mod i18n;
mod install;
mod instance;
mod manifest;
mod paths;
mod platform;
mod prelude;
mod runtime;
mod sandbox;
mod settings;
mod status;
mod strategy;
mod telegram;
mod theme;
mod traffic;
mod tray;
mod watchdog;

#[cfg(test)]
mod tests;

use std::time::Duration;

pub use autostart::*;
pub use catalog::*;
pub use checks::*;
pub use command::*;
pub use engine::*;
pub use engine_bundle::*;
pub use hosts::*;
pub use i18n::*;
pub use install::*;
pub use instance::*;
pub use paths::*;
pub use platform::*;
pub use runtime::*;
pub use sandbox::*;
pub use settings::*;
pub use status::*;
pub use strategy::*;
pub use telegram::*;
pub use theme::*;
pub use traffic::*;
pub use tray::*;
pub use watchdog::*;

pub(crate) use manifest::*;

/// How often the UI re-probes the system status.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

/// Timeout for one strategy-check request, in seconds.
pub const CHECK_TIMEOUT_SECS: u64 = 5;

/// Path to the `nfqws2` binary used by the fallback engine.
pub const SYSTEM_VERSION_BIN: &str = "/opt/zapret2/nfq2/nfqws2";

/// Fallback path to the system zapret2 config.
pub const SYSTEM_CONFIG_PATH: &str = "/opt/zapret2/config";

/// Shown when the version command produced no usable output.
pub const VERSION_UNKNOWN: &str = "unknown";
