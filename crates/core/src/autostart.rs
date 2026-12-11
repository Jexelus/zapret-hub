use crate::prelude::*;
use crate::*;

/// Name of the Windows `Run` value and the Linux desktop entry.
pub const AUTOSTART_NAME: &str = "zapret-hub";

/// Windows registry key that starts programs when the user signs in.
pub const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Whether zapret-hub is registered to start when the user signs in.
pub fn autostart_enabled() -> bool {
    match Platform::current() {
        Platform::Linux => {
            crate::paths::config_dir().is_some_and(|dir| linux_autostart_enabled(&dir))
        }
        Platform::Windows => windows_autostart_enabled(&SystemCommands),
    }
}

/// Enables or disables starting zapret-hub when the user signs in.
///
/// On Windows the executable is written to the per-user `Run` registry key;
/// on Linux an XDG autostart desktop entry is created or removed.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    match Platform::current() {
        Platform::Linux => {
            let dir = crate::paths::config_dir().ok_or("no config directory")?;
            set_linux_autostart(&dir, &exe, enabled)
        }
        Platform::Windows => set_windows_autostart(&SystemCommands, &exe, enabled),
    }
}

/// Path of the XDG autostart desktop entry.
pub fn linux_autostart_path(config_dir: &Path) -> PathBuf {
    config_dir
        .join("autostart")
        .join(format!("{AUTOSTART_NAME}.desktop"))
}

/// Whether the XDG autostart entry exists.
pub fn linux_autostart_enabled(config_dir: &Path) -> bool {
    linux_autostart_path(config_dir).is_file()
}

/// Desktop entry that launches `exe` at login.
pub fn linux_autostart_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={AUTOSTART_NAME}\n\
         Comment=DPI bypass monitor\n\
         Exec={}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        desktop_exec(exe)
    )
}

/// Quotes an `Exec` path according to the desktop entry specification.
fn desktop_exec(exe: &Path) -> String {
    let path = exe.to_string_lossy();
    if path
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '"' | '\\' | '$' | '`' | '%'))
    {
        let escaped = path
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
            .replace('%', "%%");
        format!("\"{escaped}\"")
    } else {
        path.into_owned()
    }
}

/// Creates or removes the XDG autostart entry.
pub fn set_linux_autostart(config_dir: &Path, exe: &Path, enabled: bool) -> Result<(), String> {
    let path = linux_autostart_path(config_dir);
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::write(&path, linux_autostart_entry(exe)).map_err(|err| err.to_string())
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

/// Value stored in the Windows `Run` key for `exe`.
pub fn windows_run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether the per-user `Run` value exists.
pub fn windows_autostart_enabled<R: CommandRunner>(runner: &R) -> bool {
    runner
        .run("reg.exe", &["query", WINDOWS_RUN_KEY, "/v", AUTOSTART_NAME])
        .success
}

/// Creates or removes the per-user `Run` value.
pub fn set_windows_autostart<R: CommandRunner>(
    runner: &R,
    exe: &Path,
    enabled: bool,
) -> Result<(), String> {
    let outcome = if enabled {
        let value = windows_run_value(exe);
        runner.run(
            "reg.exe",
            &[
                "add",
                WINDOWS_RUN_KEY,
                "/v",
                AUTOSTART_NAME,
                "/t",
                "REG_SZ",
                "/d",
                value.as_str(),
                "/f",
            ],
        )
    } else {
        runner.run(
            "reg.exe",
            &["delete", WINDOWS_RUN_KEY, "/v", AUTOSTART_NAME, "/f"],
        )
    };
    if outcome.success {
        Ok(())
    } else {
        Err(explain_failure(&outcome.stderr))
    }
}
