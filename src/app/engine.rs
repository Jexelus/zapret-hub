use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    pub(crate) fn run_service_action(&mut self, action: ServiceAction, cx: &mut Context<Self>) {
        if !self.install_state.is_complete() {
            self.service_notice = Some(Notice {
                ok: false,
                text: self
                    .t("Install zapret2 first", "Сначала установите zapret2")
                    .to_string(),
            });
            cx.notify();
            return;
        }
        if self.service_busy {
            return;
        }
        self.connection_watch.expect_change();
        self.service_busy = true;
        self.service_notice = Some(Notice {
            ok: true,
            text: format!("{} {}…", action.label(self.language), self.engine.service),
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
                let language = view.language;
                let summary = outcome.summary(language);
                if !outcome.success {
                    view.watchdog.connection(
                        &format!("service {} failed: {}", action.verb(), outcome.service),
                        &format!("{} ({summary})", outcome.message),
                    );
                }
                view.service_notice = Some(Notice {
                    ok: outcome.success,
                    text: summary,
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
            text: self
                .t("Running target checks…", "Выполняется проверка целей…")
                .to_string(),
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
                view.log_target_check_failures(&rows);
                view.check_rows = rows;
                let language = view.language;
                view.check_notice = Some(Notice {
                    ok: true,
                    text: language
                        .pick("Target checks complete", "Проверка целей завершена")
                        .to_string(),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// Logs failed target probes so connection problems keep a full traceback.
    fn log_target_check_failures(&self, rows: &[TargetRow]) {
        for row in rows {
            let mut failures = Vec::new();
            for (protocol, status) in [
                (CheckProtocol::Http11, row.http),
                (CheckProtocol::Tls12, row.tls12),
                (CheckProtocol::Tls13, row.tls13),
            ] {
                if let Some(status) = status
                    && !status.is_ok()
                {
                    failures.push(format!("{}={}", protocol.label(), status.label()));
                }
            }
            if matches!(row.ping, Some(PingStatus::Timeout)) {
                failures.push("PING=timeout".to_string());
            }
            if !failures.is_empty() {
                self.watchdog.connection(
                    &format!("target check failed: {}", row.name),
                    &failures.join(", "),
                );
            }
        }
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
                                Label::new(self.t("Kernel traffic", "Трафик ядра"))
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
                                        Label::new(self.t("all interfaces", "все интерфейсы"))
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
                                        Label::new(self.status.state_label(self.language))
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                Label::new(
                                    self.status.pid_label(&self.engine.process, self.language),
                                )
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
                                Label::new(format!(
                                    "{} {}",
                                    self.t("Down", "Входящий"),
                                    format_rate(latest.rx_per_sec)
                                ))
                                .text_xs()
                                .font_family(self.mono(cx)),
                            )
                            .child(
                                Label::new(format!(
                                    "{} {}",
                                    self.t("Up", "Исходящий"),
                                    format_rate(latest.tx_per_sec)
                                ))
                                .text_xs()
                                .font_family(self.mono(cx)),
                            ),
                    )
                    .child(
                        Label::new(match self.language {
                            Language::English => format!("last {} min", window_secs / 60),
                            Language::Russian => format!("последние {} мин", window_secs / 60),
                        })
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                    ),
            )
            .into_any_element()
    }

    /// Installs the bundled zapret2 runtime and its systemd unit.
    /// Downloads the engine bundle into the temporary directory and reloads
    /// the engine-dependent state.
    ///
    /// The bundle contains the DPI engine, its strategies, host lists and the
    /// compiled Telegram proxy, so a standalone executable needs no folders.
    pub(crate) fn download_runtime(&mut self, cx: &mut Context<Self>) {
        if self.engine_download_busy {
            return;
        }
        self.engine_download_busy = true;
        self.engine_download_notice = Some(Notice {
            ok: true,
            text: self
                .t("Downloading the engine bundle…", "Загрузка пакета движка…")
                .to_string(),
        });
        cx.notify();

        let language = self.language;
        let engine_path = self.engine_path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    download_engine_bundle(
                        &SystemCommands,
                        Platform::current(),
                        env!("CARGO_PKG_VERSION"),
                        &engine_download_root(),
                    )?;
                    let engine = Engine::discover_with(engine_path.as_deref());
                    if !engine.root.join("engine.conf").is_file() {
                        return Err(match language {
                            Language::English => {
                                "the downloaded bundle has no engine for this platform".to_string()
                            }
                            Language::Russian => {
                                "в загруженном пакете нет движка для этой платформы".to_string()
                            }
                        });
                    }
                    Ok::<Engine, String>(engine)
                })
                .await;
            this.update(cx, |view, cx| {
                view.engine_download_busy = false;
                match result {
                    Ok(engine) => {
                        view.apply_engine(engine);
                        let language = view.language;
                        view.engine_download_notice = Some(Notice {
                            ok: true,
                            text: language
                                .pick(
                                    "Engine, strategies and Telegram proxy downloaded",
                                    "Движок, стратегии и Telegram-прокси загружены",
                                )
                                .to_string(),
                        });
                    }
                    Err(err) => {
                        view.watchdog
                            .connection("engine bundle download failed", &err);
                        view.engine_download_notice = Some(Notice {
                            ok: false,
                            text: err,
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Replaces the selected engine and reloads everything derived from it.
    pub(crate) fn apply_engine(&mut self, engine: Engine) {
        self.engine = engine;
        self.bundled_strategies = load_strategies(&self.engine.strategy_dir());
        let cached_repo = strategy_repo_dir(&strategy_cache_root(), DEFAULT_STRATEGY_REPO);
        let repository_strategies = load_strategies(&strategy_repo_search_dir(&cached_repo));
        let custom_strategies = self
            .strategies_path
            .as_deref()
            .map(load_custom_strategies)
            .unwrap_or_default();
        self.strategies = merge_custom_strategies(
            self.engine.platform,
            custom_strategies,
            self.bundled_strategies.clone(),
            repository_strategies,
        );
        if self
            .selected_strategy
            .as_deref()
            .is_some_and(|id| !self.strategies.iter().any(|strategy| strategy.id == id))
        {
            self.selected_strategy = None;
        }
        self.active_strategy = read_active_strategy(&self.engine, &self.strategies);
        self.check_targets = load_check_targets(&self.engine);
        self.check_rows = self
            .check_targets
            .iter()
            .map(|target| TargetRow {
                name: target.name.clone(),
                http: None,
                tls12: None,
                tls13: None,
                ping: None,
            })
            .collect();
        self.sandbox_checks.clear();
        self.sandbox_probes.clear();
        self.check_modal = None;
        self.hosts_files = discover_host_lists(&self.engine);
        self.hosts_selected = None;
        self.tg_bundle = tg_proxy_bundle(&self.engine);
        self.install_state = system_install_state(&self.engine);
        self.status = ZapretStatus::read(&self.engine);
        if tg_proxy_binary(self.engine.platform, &self.tg_bundle).is_some() {
            self.tg_notice = Some(Notice {
                ok: true,
                text: self
                    .t(
                        "Bundled Telegram proxy is ready",
                        "Встроенный Telegram-прокси готов",
                    )
                    .to_string(),
            });
        }
        self.sync_tray();
    }

    /// Whether the selected engine was found as a bundle with `engine.conf`.
    pub(crate) fn engine_bundle_present(&self) -> bool {
        self.engine.root.join("engine.conf").is_file()
    }

    /// Card shown to a standalone executable that has no local engine yet.
    pub(crate) fn render_download_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let target = engine_download_root().display().to_string();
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
                            .v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(
                                Label::new(self.t(
                                    "Engine files are not downloaded",
                                    "Файлы движка не загружены",
                                ))
                                .text_lg()
                                .font_medium(),
                            )
                            .child(
                                Label::new(match self.language {
                                    Language::English => format!(
                                        "Download the DPI engine, strategies and Telegram proxy from GitHub. Files are unpacked into {target}; no folders are required next to the executable."
                                    ),
                                    Language::Russian => format!(
                                        "Загрузите движок обхода DPI, стратегии и Telegram-прокси с GitHub. Файлы распакуются в {target}; рядом с исполняемым файлом папки не нужны."
                                    ),
                                })
                                .text_sm()
                                .text_color(muted),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .children(
                                self.engine_download_busy
                                    .then(|| Spinner::new().small()),
                            )
                            .child(
                                Button::new("download-engine")
                                    .label(if self.engine_download_busy {
                                        self.t("Downloading…", "Загрузка…")
                                    } else {
                                        self.t("Download engine", "Загрузить движок")
                                    })
                                    .primary()
                                    .disabled(self.engine_download_busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.download_runtime(cx)
                                    })),
                            ),
                    ),
            )
            .children(self.engine_download_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .into_any_element()
    }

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
                self.t("Installing the zapret service…", "Установка службы zapret…")
                    .to_string()
            } else {
                self.t("Installing zapret2…", "Установка zapret2…")
                    .to_string()
            },
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if engine.platform == Platform::Windows {
                        let target = windows_installed_engine(&windows_install_root());
                        return install_windows_bundle(&SystemCommands, &engine, &target);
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
                        let language = view.language;
                        view.install_notice = Some(Notice {
                            ok: true,
                            text: if view.engine.platform == Platform::Windows {
                                language
                                    .pick(
                                        "zapret service installed and started",
                                        "Служба zapret установлена и запущена",
                                    )
                                    .to_string()
                            } else {
                                language
                                    .pick(
                                        "zapret2 installed and started",
                                        "zapret2 установлен и запущен",
                                    )
                                    .to_string()
                            },
                        });
                    }
                    Err(err) => {
                        view.watchdog.connection("zapret installation failed", &err);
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
        let install_text = match (windows, self.language) {
            (true, Language::English) => format!(
                "The {} service will be created with the default preset and started. Engine files are copied to {}.",
                self.engine.service,
                windows_install_root().display()
            ),
            (true, Language::Russian) => format!(
                "Служба {} будет создана со стратегией по умолчанию и запущена. Файлы движка копируются в {}.",
                self.engine.service,
                windows_install_root().display()
            ),
            (false, Language::English) => format!(
                "The bundled engine will be copied to {base}, and {} will be enabled and started.",
                self.engine.service
            ),
            (false, Language::Russian) => format!(
                "Встроенный движок будет скопирован в {base}, а служба {} включена и запущена.",
                self.engine.service
            ),
        };
        let privilege_hint = match (windows, self.language) {
            (true, Language::English) => {
                "Service control asks for administrator rights through UAC."
            }
            (true, Language::Russian) => {
                "Управление службой запросит права администратора через UAC."
            }
            (false, Language::English) => "Requires root access via sudo -n or pkexec.",
            (false, Language::Russian) => "Требуются права root через sudo -n или pkexec.",
        };
        let title = if self.install_state.is_complete() {
            self.t(
                "zapret2 installation failed",
                "Установка zapret2 не удалась",
            )
        } else if windows {
            self.t(
                "zapret service is not installed",
                "Служба zapret не установлена",
            )
        } else {
            self.t("zapret2 is not installed", "zapret2 не установлен")
        };
        let (binary_label, config_label, unit_label) = if windows {
            (
                "winws2.exe",
                self.t("strategy record", "запись стратегии"),
                "WinDivert",
            )
        } else {
            (
                "nfqws2",
                self.t("config", "конфиг"),
                self.t("systemd unit", "служба systemd"),
            )
        };
        let chip = |id: &'static str, label: &str, present: bool| {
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
                                        self.t("Installing…", "Установка…")
                                    } else if self.install_state.is_complete() {
                                        self.t("Retry installation", "Повторить установку")
                                    } else if windows {
                                        self.t("Install service", "Установить службу")
                                    } else {
                                        self.t("Install zapret2", "Установить zapret2")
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
        let needs_download = !self.engine_bundle_present() && !installed;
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
                            .children(needs_download.then(|| self.render_download_card(cx)))
                            .children(
                                (!needs_download && (!installed || install_failed))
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
                                Label::new(match self.language {
                                    Language::English => {
                                        format!("{} service", self.engine.name)
                                    }
                                    Language::Russian => {
                                        format!("Служба {}", self.engine.name)
                                    }
                                })
                                .text_sm()
                                .font_medium(),
                            )
                            .child(
                                Label::new(
                                    self.status.pid_label(&self.engine.process, self.language),
                                )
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
                                    .label(action.label(self.language))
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
                            .child(
                                Label::new(self.t("Target checks", "Проверка целей"))
                                    .text_sm()
                                    .font_medium(),
                            )
                            .child(
                                Label::new(self.t(
                                    "HTTP, TLS and ping probes against the active engine",
                                    "Проверки HTTP, TLS и ping через активный движок",
                                ))
                                .text_xs()
                                .text_color(muted),
                            )
                            .child(
                                Label::new(match self.language {
                                    Language::English => {
                                        format!("Active strategy: {}", self.active_strategy_label())
                                    }
                                    Language::Russian => format!(
                                        "Активная стратегия: {}",
                                        self.active_strategy_label()
                                    ),
                                })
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
                                        self.t("Checking…", "Проверка…")
                                    } else {
                                        self.t("Run check", "Запустить проверку")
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
                Label::new(match self.language {
                    Language::English => format!(
                        "{count} targets · checks the strategy that the service is running now"
                    ),
                    Language::Russian => format!(
                        "Целей: {count} · проверяется стратегия, которая сейчас запущена службой"
                    ),
                })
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
                        div().flex_1().min_w_0().child(
                            Label::new(self.t("Target", "Цель"))
                                .text_xs()
                                .text_color(muted),
                        ),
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
                        div().w(px(70.)).child(
                            Label::new(self.t("Ping", "Ping"))
                                .text_xs()
                                .text_color(muted),
                        ),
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
            Some(status @ PingStatus::Replied(_)) => {
                (status.label(self.language), cx.theme().muted_foreground)
            }
            Some(PingStatus::Timeout) => {
                (self.t("timeout", "таймаут").to_string(), cx.theme().danger)
            }
            None => ("—".to_string(), cx.theme().muted_foreground),
        };

        div()
            .w(px(70.))
            .child(Label::new(text).text_xs().text_color(color))
    }

    /// Strategy, version and config card docked at the bottom of the Engine settings tab.
    pub(crate) fn render_version_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let downloaded = self.engine.root.starts_with(engine_download_bundle_root());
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
                        self.field(
                            "strategy",
                            self.t("Strategy", "Стратегия"),
                            &self.active_strategy_label(),
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(self.field(
                        "last-check",
                        self.t("Last check", "Последняя проверка"),
                        &self.status.checked_at_label(),
                        cx,
                    )),
            )
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap_8()
                    .child(
                        self.field(
                            "version",
                            self.t("Version", "Версия"),
                            &short_version(&self.status.version_label(self.language)),
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(
                        self.field(
                            "config",
                            self.t("Config", "Конфиг"),
                            &self.status.config,
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    ),
            )
            .children(downloaded.then(|| {
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .children(self.engine_download_busy.then(|| Spinner::new().small()))
                    .child(
                        Button::new("redownload-engine")
                            .label(if self.engine_download_busy {
                                self.t("Downloading…", "Загрузка…")
                            } else {
                                self.t("Re-download engine", "Перекачать движок")
                            })
                            .small()
                            .ghost()
                            .disabled(self.engine_download_busy)
                            .on_click(cx.listener(|this, _, _, cx| this.download_runtime(cx))),
                    )
            }))
            .children(self.engine_download_notice.iter().map(|notice| {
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
