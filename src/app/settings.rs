use crate::app::prelude::*;
use crate::app::*;

pub(crate) fn theme_mode(preference: ThemePreference, window: &Window) -> ThemeMode {
    let system_is_dark = ThemeMode::from(window.appearance()).is_dark();
    if preference.resolve(system_is_dark) {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    }
}

impl ZapretHub {
    pub(crate) fn set_theme(
        &mut self,
        preference: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme = preference;
        Theme::change(theme_mode(preference, window), Some(window), cx);
        cx.notify();
    }

    /// Persists the close-to-tray preference and updates the close handler.
    pub(crate) fn set_close_to_tray(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.close_to_tray = checked;
        self.close_to_tray_flag.store(checked, Ordering::Relaxed);
        if let Some(path) = &self.settings_path {
            let _ = write_settings(
                path,
                &AppSettings {
                    close_to_tray: checked,
                },
            );
        }
        cx.notify();
    }

    /// Registers or unregisters the app in the platform's login startup list.
    pub(crate) fn set_autostart(&mut self, checked: bool, cx: &mut Context<Self>) {
        match set_autostart_enabled(checked) {
            Ok(()) => {
                self.autostart = checked;
                self.autostart_notice = Some(Notice {
                    ok: true,
                    text: if checked {
                        "zapret-hub will start when you sign in".to_string()
                    } else {
                        "Autostart disabled".to_string()
                    },
                });
            }
            Err(err) => {
                self.autostart_notice = Some(Notice {
                    ok: false,
                    text: err,
                });
            }
        }
        cx.notify();
    }
    pub(crate) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .w_full()
            .max_w(px(560.))
            .gap_4()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(Label::new("Theme").text_sm().font_medium())
            .child(
                Label::new("Choose how zapret-hub looks")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                ButtonGroup::new("theme")
                    .outline()
                    .children(ThemePreference::ALL.into_iter().map(|preference| {
                        Button::new(preference.id())
                            .label(preference.label())
                            .selected(self.theme == preference)
                    }))
                    .on_click(cx.listener(|this, clicks: &Vec<usize>, window, cx| {
                        if let Some(preference) = clicks
                            .first()
                            .and_then(|index| ThemePreference::ALL.get(*index))
                        {
                            this.set_theme(*preference, window, cx);
                        }
                    })),
            )
            .child(
                Label::new("System follows the desktop light or dark mode")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(Label::new("Window").text_sm().font_medium())
                    .child(
                        Label::new(
                            "Closing the window keeps zapret-hub running in the system tray",
                        )
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        Switch::new("close-to-tray")
                            .checked(self.close_to_tray)
                            .label("Close to tray")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_close_to_tray(*checked, cx)
                            })),
                    )
                    .children(self.tray_available.load(Ordering::Relaxed).then(|| {
                        Label::new("System tray is available")
                            .text_xs()
                            .text_color(cx.theme().success)
                    }))
                    .children((!self.tray_available.load(Ordering::Relaxed)).then(|| {
                        Label::new("System tray is not available; the window will close normally")
                            .text_xs()
                            .text_color(cx.theme().danger)
                    })),
            )
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(Label::new("Startup").text_sm().font_medium())
                    .child(
                        Label::new("Launch zapret-hub automatically when you sign in")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        Switch::new("autostart")
                            .checked(self.autostart)
                            .label("Start with the system")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_autostart(*checked, cx)
                            })),
                    )
                    .children(self.autostart_notice.iter().map(|notice| {
                        Label::new(notice.text.clone())
                            .text_xs()
                            .text_color(if notice.ok {
                                cx.theme().muted_foreground
                            } else {
                                cx.theme().danger
                            })
                    })),
            )
            .into_any_element()
    }
}
