use crate::app::prelude::*;

/// Whether the app is running under Hyprland.
pub(crate) fn hyprland_session() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

pub(crate) fn hyprctl_dispatch(expression: &str) {
    let _ = std::process::Command::new("hyprctl")
        .args(["dispatch", expression])
        .output();
}

/// Hides the window in a dedicated special workspace.
///
/// `xdg_toplevel.set_minimized` is ignored for tiled windows on Hyprland, so
/// the close-to-tray path moves the window away instead.
#[cfg(not(windows))]
pub(crate) fn hide_window_to_hyprland_tray(hidden: Arc<Mutex<Option<String>>>) {
    if !hyprland_session() {
        return;
    }
    std::thread::spawn(move || {
        let workspace = std::process::Command::new("hyprctl")
            .args(["-j", "activeworkspace"])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| parse_hypr_workspace_name(&text));
        if let Some(workspace) = workspace
            && !workspace.starts_with("special:")
            && let Ok(mut hidden) = hidden.lock()
        {
            *hidden = Some(workspace);
        }
        hyprctl_dispatch(
            "hl.dsp.window.move({ workspace = \"special:zapret-hub\", silent = true, window = \"class:zapret-hub\" })",
        );
        hyprctl_dispatch("hl.dsp.focus({ last = true })");
    });
}

/// Brings the window back to its workspace and focuses it.
pub(crate) fn show_window_from_hyprland_tray(hidden: Arc<Mutex<Option<String>>>) {
    if !hyprland_session() {
        return;
    }
    std::thread::spawn(move || {
        let stored = hidden.lock().ok().and_then(|mut hidden| hidden.take());
        let workspace = stored.or_else(|| {
            std::process::Command::new("hyprctl")
                .args(["-j", "activeworkspace"])
                .output()
                .ok()
                .and_then(|out| String::from_utf8(out.stdout).ok())
                .and_then(|text| parse_hypr_workspace_name(&text))
                .filter(|workspace| !workspace.starts_with("special:"))
        });
        if let Some(workspace) = workspace {
            let expression = format!(
                "hl.dsp.window.move({{ workspace = \"{}\", window = \"class:zapret-hub\" }})",
                workspace.replace('"', "")
            );
            hyprctl_dispatch(&expression);
        }
        hyprctl_dispatch("hl.dsp.focus({ window = \"class:zapret-hub\" })");
    });
}
