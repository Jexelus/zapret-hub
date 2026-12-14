use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    pub(crate) fn sync_tray(&self) {
        let changed = self
            .tray_state
            .lock()
            .map(|mut state| {
                let strategies = self
                    .strategies
                    .iter()
                    .map(|strategy| TrayStrategy {
                        id: strategy.id.clone(),
                        name: strategy.name.clone(),
                    })
                    .collect();
                let active = self
                    .active_strategy
                    .as_ref()
                    .and_then(|active| active.matched.clone());
                state.update(self.status.active, active, strategies, self.language)
            })
            .unwrap_or(false);
        if changed {
            let _ = self.tray_updates.send_blocking(());
        }
    }

    pub(crate) fn handle_tray_action(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        match action {
            TrayAction::Open => {
                let _ = cx.update_window(self.window_handle, |_, window, _| {
                    window.activate_window();
                    #[cfg(windows)]
                    show_window(window);
                });
                show_window_from_hyprland_tray(self.hidden_workspace.clone());
            }
            TrayAction::ToggleService => {
                let action = if self.status.active {
                    ServiceAction::Stop
                } else {
                    ServiceAction::Start
                };
                self.run_service_action(action, cx);
            }
            TrayAction::RestartService => self.run_service_action(ServiceAction::Restart, cx),
            TrayAction::ApplyStrategy(id) => self.apply_strategy(&id, cx),
            TrayAction::Quit => cx.quit(),
        }
    }
}
