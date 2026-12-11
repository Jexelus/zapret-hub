use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    pub(crate) fn run_service_action(&mut self, action: ServiceAction, cx: &mut Context<Self>) {
        if !self.install_state.is_complete() {
            self.service_notice = Some(Notice {
                ok: false,
                text: "Install zapret2 first".to_string(),
            });
            cx.notify();
            return;
        }
        if self.service_busy {
            return;
        }
        self.service_busy = true;
        self.service_notice = Some(Notice {
            ok: true,
            text: format!("{} {}…", action.label(), self.engine.service),
        });
        cx.notify();

        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let (outcome, status) = cx
                .background_spawn(async move {
                    let outcome = control_service_privileged(&SystemCommands, &engine, action);
                    (outcome, ZapretStatus::read(&engine))
                })
                .await;
            this.update(cx, |view, cx| {
                view.service_busy = false;
                view.status = status;
                view.service_notice = Some(Notice {
                    ok: outcome.success,
                    text: outcome.summary(),
                });
                view.sync_tray();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(crate) fn run_check(&mut self, cx: &mut Context<Self>) {
        if self.check_busy {
            return;
        }
        self.check_busy = true;
        // Drop stale results so a re-run never shows the previous greens as current.
        for row in &mut self.check_rows {
            row.http = None;
            row.tls12 = None;
            row.tls13 = None;
            row.ping = None;
        }
        self.check_notice = Some(Notice {
            ok: true,
            text: "Running target checks…".to_string(),
        });
        cx.notify();

        let targets = self.check_targets.clone();
        cx.spawn(async move |this, cx| {
            let mut tasks = Vec::with_capacity(targets.len());
            for target in targets {
                tasks.push(cx.background_spawn(async move { run_target(&target) }));
            }

            let mut rows = Vec::with_capacity(tasks.len());
            for task in tasks {
                rows.push(task.await);
            }

            this.update(cx, |view, cx| {
                view.check_busy = false;
                view.check_rows = rows;
                view.check_notice = Some(Notice {
                    ok: true,
                    text: "Target checks complete".to_string(),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(crate) fn render_traffic(&self, cx: &mut Context<Self>) -> AnyElement {
        let latest = self.traffic.latest().copied().unwrap_or_default();
        let window_secs = REFRESH_INTERVAL.as_secs() * TRAFFIC_HISTORY_LEN as u64;

        let bar_color = cx.theme().primary;
        let values: Vec<f64> = self
            .traffic
            .points()
            .map(TrafficPoint::total_per_sec)
            .collect();
        let max = values.iter().copied().fold(0.0_f64, f64::max).max(1.0);
        let bar_area = 200.0_f32;

        let chart = div()
            .h(px(bar_area))
            .w_full()
            .h_flex()
            .items_end()
            .gap(px(1.))
            .children(values.iter().map(|value| {
                let ratio = (value / max).clamp(0.0, 1.0) as f32;
                div()
                    .flex_1()
                    .h(px(ratio * bar_area))
                    .rounded_sm()
                    .bg(bar_color.opacity(0.75))
            }));

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_4()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(
                                Label::new("Kernel traffic")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_baseline()
                                    .gap_3()
                                    .child(
                                        Label::new(format_rate(latest.total_per_sec()))
                                            .text_3xl()
                                            .font_medium()
                                            .font_family(self.mono(cx)),
                                    )
                                    .child(
                                        Label::new("all interfaces")
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .items_end()
                            .gap_1()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(self.dot(cx))
                                    .child(Label::new(self.engine.name.clone()).text_sm())
                                    .child(
                                        Label::new(self.status.state_label())
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                Label::new(self.status.pid_label(&self.engine.process))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .child(
                div()
                    .h(px(224.))
                    .w_full()
                    .rounded_lg()
                    .bg(cx.theme().background)
                    .overflow_hidden()
                    .p_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(chart),
            )
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_4()
                            .child(
                                Label::new(format!("Down {}", format_rate(latest.rx_per_sec)))
                                    .text_xs()
                                    .font_family(self.mono(cx)),
                            )
                            .child(
                                Label::new(format!("Up {}", format_rate(latest.tx_per_sec)))
                                    .text_xs()
                                    .font_family(self.mono(cx)),
                            ),
                    )
                    .child(
                        Label::new(format!("last {} min", window_secs / 60))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .into_any_element()
    }

    /// Installs the bundled zapret2 runtime and its systemd unit.
    pub(crate) fn run_install(&mut self, cx: &mut Context<Self>) {
        let retry = self
            .install_notice
            .as_ref()
            .is_some_and(|notice| !notice.ok);
        if self.install_busy || (self.install_state.is_complete() && !retry) {
            return;
        }
        let engine = self.engine.clone();
        self.install_busy = true;
        self.install_notice = Some(Notice {
            ok: true,
            text: if engine.platform == Platform::Windows {
                "Installing the zapret service…".to_string()
            } else {
                "Installing zapret2…".to_string()
            },
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if engine.platform == Platform::Windows {
                        return install_windows_zapret2(&SystemCommands, &engine);
                    }
                    let dir = install_temp_dir();
                    let result = write_default_strategy_args(&engine, &dir)
                        .and_then(|args| install_zapret2(&SystemCommands, &engine, &args));
                    let _ = std::fs::remove_dir_all(&dir);
                    result
                })
                .await;

            this.update(cx, |view, cx| {
                view.install_busy = false;
                view.install_state = system_install_state(&view.engine);
                match result {
                    Ok(_) => {
                        view.status = ZapretStatus::read(&view.engine);
                        view.install_notice = Some(Notice {
                            ok: true,
                            text: if view.engine.platform == Platform::Windows {
                                "zapret service installed and started".to_string()
                            } else {
                                "zapret2 installed and started".to_string()
                            },
                        });
                    }
                    Err(err) => {
                        view.install_notice = Some(Notice {
                            ok: false,
                            text: err,
                        });
                    }
                }
                view.sync_tray();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Prominent call to action shown while the system installation is missing.
    pub(crate) fn render_install_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let windows = self.engine.platform == Platform::Windows;
        let base = system_base_dir(&self.engine).display().to_string();
        let install_text = if windows {
            format!(
                "The {} service will be created with the default preset and started. Engine files are read from {}.",
                self.engine.service,
                self.engine.root.display()
            )
        } else {
            format!(
                "The bundled engine will be copied to {base}, and {} will be enabled and started.",
                self.engine.service
            )
        };
        let privilege_hint = if windows {
            "Service control asks for administrator rights through UAC."
        } else {
            "Requires root access via sudo -n or pkexec."
        };
        let title = if self.install_state.is_complete() {
            "zapret2 installation failed"
        } else if windows {
            "zapret service is not installed"
        } else {
            "zapret2 is not installed"
        };
        let (binary_label, config_label, unit_label) = if windows {
            ("winws2.exe", "strategy record", "WinDivert")
        } else {
            ("nfqws2", "config", "systemd unit")
        };
        let chip = |id: &'static str, label: &'static str, present: bool| {
            div()
                .id(format!("install-chip-{id}"))
                .h_flex()
                .items_center()
                .gap_1()
                .child(
                    Label::new(if present { "✓" } else { "✗" })
                        .text_sm()
                        .text_color(if present { cx.theme().success } else { danger }),
                )
                .child(Label::new(label).text_xs().text_color(muted))
        };

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(danger)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(Label::new(title).text_lg().font_medium())
                            .child(Label::new(install_text).text_sm().text_color(muted))
                            .child(Label::new(privilege_hint).text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .children(self.install_busy.then(|| Spinner::new().small()))
                            .child(
                                Button::new("install-zapret2")
                                    .label(if self.install_busy {
                                        "Installing…"
                                    } else if self.install_state.is_complete() {
                                        "Retry installation"
                                    } else if windows {
                                        "Install service"
                                    } else {
                                        "Install zapret2"
                                    })
                                    .primary()
                                    .disabled(self.install_busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.run_install(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap_4()
                    .child(chip("binary", binary_label, self.install_state.binary))
                    .child(chip("config", config_label, self.install_state.config))
                    .child(chip("unit", unit_label, self.install_state.unit)),
            )
            .children(self.install_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { danger })
            }))
            .into_any_element()
    }

    /// Engine settings: traffic, systemd controls and the loaded engine card.
    pub(crate) fn render_engine(&self, cx: &mut Context<Self>) -> AnyElement {
        let installed = self.install_state.is_complete();
        let install_failed = self
            .install_notice
            .as_ref()
            .is_some_and(|notice| !notice.ok);
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(
                div()
                    .id("engine-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .gap_4()
                            .children(
                                (!installed || install_failed)
                                    .then(|| self.render_install_card(cx)),
                            )
                            .child(self.render_traffic(cx))
                            .children(installed.then(|| self.render_service_card(cx)))
                            .children(installed.then(|| self.render_check_card(cx))),
                    )
                    .overflow_y_scrollbar(),
            )
            .child(self.render_version_card(cx))
            .into_any_element()
    }
    pub(crate) fn render_service_card(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .h_flex()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(self.dot(cx))
                            .child(
                                Label::new(format!("{} service", self.engine.name))
                                    .text_sm()
                                    .font_medium(),
                            )
                            .child(
                                Label::new(self.status.pid_label(&self.engine.process))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .whitespace_nowrap()
                                    .text_ellipsis(),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .children(ServiceAction::ALL.into_iter().map(|action| {
                                let button = Button::new(action.id())
                                    .label(action.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.run_service_action(action, cx)
                                    }));
                                match action {
                                    ServiceAction::Start => button.primary(),
                                    ServiceAction::Stop => button.danger(),
                                    ServiceAction::Restart => button.secondary(),
                                }
                            })),
                    ),
            )
            .children(self.service_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok {
                        cx.theme().muted_foreground
                    } else {
                        cx.theme().danger
                    })
            }))
            .into_any_element()
    }

    /// Target checks against the currently running engine.
    pub(crate) fn render_check_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let count = self.check_rows.len();

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(Label::new("Target checks").text_sm().font_medium())
                            .child(
                                Label::new("HTTP, TLS and ping probes against the active engine")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(
                                Label::new(format!(
                                    "Active strategy: {}",
                                    self.active_strategy_label()
                                ))
                                .text_xs()
                                .text_color(muted),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .children(self.check_busy.then(|| Spinner::new().small()))
                            .child(
                                Button::new("run-target-check")
                                    .label(if self.check_busy {
                                        "Checking…"
                                    } else {
                                        "Run check"
                                    })
                                    .loading(self.check_busy)
                                    .disabled(self.check_busy)
                                    .secondary()
                                    .on_click(cx.listener(|this, _, _, cx| this.run_check(cx))),
                            ),
                    ),
            )
            .children(self.check_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .child(
                Label::new(format!(
                    "{count} targets · checks the strategy that the service is running now"
                ))
                .text_xs()
                .text_color(muted),
            )
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .pb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Label::new("Target").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .child(Label::new("HTTP").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .child(Label::new("TLS1.2").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .child(Label::new("TLS1.3").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(70.))
                            .child(Label::new("Ping").text_xs().text_color(muted)),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .children(self.check_rows.iter().enumerate().map(|(index, row)| {
                        div()
                            .id(format!("check-row-{index}"))
                            .h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .h(px(21.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Label::new(row.name.clone()).text_xs()),
                            )
                            .child(self.check_cell("http", row.http, cx))
                            .child(self.check_cell("tls12", row.tls12, cx))
                            .child(self.check_cell("tls13", row.tls13, cx))
                            .child(self.ping_cell(row.ping, cx))
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn check_cell(
        &self,
        key: &'static str,
        status: Option<CheckStatus>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (text, color) = match status {
            Some(CheckStatus::Ok) => ("OK", cx.theme().success),
            Some(CheckStatus::Ssl) => ("SSL", cx.theme().danger),
            Some(CheckStatus::Unsupported) => ("UNSUP", cx.theme().muted_foreground),
            Some(CheckStatus::Error) => ("ERROR", cx.theme().danger),
            None => ("—", cx.theme().muted_foreground),
        };

        div()
            .id(format!("check-cell-{key}"))
            .w(px(58.))
            .child(Label::new(text).text_xs().text_color(color))
    }

    pub(crate) fn ping_cell(&self, ping: Option<PingStatus>, cx: &Context<Self>) -> Div {
        let (text, color) = match ping {
            Some(status @ PingStatus::Replied(_)) => (status.label(), cx.theme().muted_foreground),
            Some(PingStatus::Timeout) => ("timeout".to_string(), cx.theme().danger),
            None => ("—".to_string(), cx.theme().muted_foreground),
        };

        div()
            .w(px(70.))
            .child(Label::new(text).text_xs().text_color(color))
    }

    /// Strategy, version and config card docked at the bottom of the Engine settings tab.
    pub(crate) fn render_version_card(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_end()
                    .justify_between()
                    .gap_6()
                    .child(
                        self.field("Strategy", &self.active_strategy_label(), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(self.field("Last check", &self.status.checked_at_label(), cx)),
            )
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap_8()
                    .child(
                        self.field("Version", &short_version(&self.status.version), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        self.field("Config", &self.status.config, cx)
                            .flex_1()
                            .min_w_0(),
                    ),
            )
            .into_any_element()
    }
}

fn install_temp_dir() -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "zapret-hub-install-{}-{unique}",
        std::process::id()
    ))
}
