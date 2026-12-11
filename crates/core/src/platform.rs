//! Host platform selection and platform-specific defaults.
//!
//! The app targets two very different zapret deployments: a Linux systemd
//! service that runs `nfqws2`, and a Windows service that runs `winws2` on top
//! of WinDivert. The [`Platform`] value stored in [`crate::Engine`] chooses the
//! command shapes used for probing and control, so both paths stay testable on
//! either build host.

use crate::prelude::*;

/// Desktop platform the app is running on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// Linux: systemd units, `nfqws2` and NFQUEUE.
    Linux,
    /// Windows: services, `winws2` and WinDivert.
    Windows,
}

impl Platform {
    /// Platform of the current build target.
    pub const fn current() -> Self {
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(not(windows))]
        {
            Self::Linux
        }
    }

    /// Parses a manifest value (`linux` / `windows`).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "linux" => Some(Self::Linux),
            "windows" | "win" => Some(Self::Windows),
            _ => None,
        }
    }

    /// Stable identifier used in manifests and element ids.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }

    /// Engine directory selected when `ZAPRET_HUB_ENGINE` is not set.
    pub const fn default_engine_id(self) -> &'static str {
        match self {
            Self::Linux => "zapret2",
            Self::Windows => "zapret2-windows",
        }
    }

    /// Command that opens an external URL without blocking the UI.
    ///
    /// Windows goes through PowerShell's `Start-Process`, which uses the shell
    /// association for custom schemes such as `tg://` and does not split the
    /// URL on `&` like a raw `cmd /C start` would.
    pub fn open_url_command(self, url: &str) -> (String, Vec<String>) {
        match self {
            Self::Linux => ("xdg-open".to_string(), vec![url.to_string()]),
            Self::Windows => (
                "powershell.exe".to_string(),
                vec![
                    "-NoProfile".to_string(),
                    "-NonInteractive".to_string(),
                    "-Command".to_string(),
                    format!("Start-Process '{}'", url.replace('\'', "''")),
                ],
            ),
        }
    }

    /// Command that opens a directory in the platform file manager.
    ///
    /// Windows uses `Invoke-Item`, which delegates to the shell association
    /// and handles paths with spaces or quotes better than `explorer.exe`'s
    /// command-line parser.
    pub fn open_path_command(self, path: &Path) -> (String, Vec<String>) {
        let path = path.to_string_lossy();
        match self {
            Self::Linux => ("xdg-open".to_string(), vec![path.into_owned()]),
            Self::Windows => (
                "powershell.exe".to_string(),
                vec![
                    "-NoProfile".to_string(),
                    "-NonInteractive".to_string(),
                    "-Command".to_string(),
                    format!("Invoke-Item '{}'", path.replace('\'', "''")),
                ],
            ),
        }
    }
}

impl Default for Platform {
    fn default() -> Self {
        Self::current()
    }
}
