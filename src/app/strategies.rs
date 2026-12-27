use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    pub(crate) fn load_strategies_from_repo(&mut self, cx: &mut Context<Self>) {
        if self.strategy_busy {
            return;
        }

        let url = self.repo_url.read(cx).value().to_string();
        if url.trim().is_empty() {
            self.strategy_notice = Some(Notice {
                ok: false,
                text: self
                    .t("Enter a git repository URL", "Введите URL git-репозитория")
                    .to_string(),
            });
            cx.notify();
            return;
        }

        self.strategy_busy = true;
        self.strategy_notice = Some(Notice {
            ok: true,
            text: self
                .t("Fetching strategies…", "Загрузка стратегий…")
                .to_string(),
        });
        cx.notify();

        let dest = strategy_repo_dir(&strategy_cache_root(), &url);
        let log_url = url.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let checkout = fetch_strategy_repo(&SystemCommands, &url, &dest)?;
                    Ok::<_, String>(load_strategies(&strategy_repo_search_dir(&checkout)))
                })
                .await;
            this.update(cx, |view, cx| {
                view.strategy_busy = false;
                match result {
                    Ok(remote) => {
                        let count = remote.len();
                        let custom_strategies = view
                            .strategies_path
                            .as_deref()
                            .map(load_custom_strategies)
                            .unwrap_or_default();
                        let base = merge_strategies(remote, view.bundled_strategies.clone());
                        view.strategies = merge_strategies(custom_strategies, base);
                        let ids: Vec<String> =
                            view.strategies.iter().map(|s| s.id.clone()).collect();
                        view.sandbox_checks.retain(|id, _| ids.contains(id));
                        view.active_strategy = read_active_strategy(&view.engine, &view.strategies);
                        view.sync_tray();
                        let language = view.language;
                        view.strategy_notice = Some(Notice {
                            ok: true,
                            text: match language {
                                Language::English => {
                                    format!("Loaded {count} strategies from the repository")
                                }
                                Language::Russian => {
                                    format!("Загружено стратегий из репозитория: {count}")
                                }
                            },
                        });
                    }
                    Err(err) => {
                        view.watchdog.connection(
                            "strategy repository fetch failed",
                            &format!("url={log_url} error={err}"),
                        );
                        view.strategy_notice = Some(Notice {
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

    pub(crate) fn select_strategy(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected_strategy = Some(id.to_string());
        cx.notify();
    }
    pub(crate) fn check_strategy(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.sandbox_busy || self.apply_busy {
            return;
        }
        let strategies: Vec<Strategy> = self
            .strategies
            .iter()
            .filter(|strategy| strategy.id == id)
            .cloned()
            .collect();
        self.run_sandbox(strategies, true, cx);
    }

    /// Runs the isolated reachability check for every preset, one after another.
    pub(crate) fn check_all_strategies(&mut self, cx: &mut Context<Self>) {
        if self.sandbox_busy || self.apply_busy || self.strategies.is_empty() {
            return;
        }
        self.run_sandbox(self.strategies.clone(), false, cx);
    }

    /// Requests cancellation of the running strategy check, either a single
    /// preset or the whole batch.
    pub(crate) fn cancel_sandbox(&mut self, cx: &mut Context<Self>) {
        if !self.sandbox_busy {
            return;
        }
        self.sandbox_cancel.cancel();
        // Ignore events still in flight from the cancelled run.
        self.sandbox_generation = self.sandbox_generation.wrapping_add(1);
        for state in self.sandbox_checks.values_mut() {
            if matches!(state, CheckUi::Running) {
                *state = CheckUi::Cancelled;
            }
        }
        self.sandbox_busy = false;
        self.sandbox_notice = Some(Notice {
            ok: true,
            text: self.t("Check cancelled", "Проверка отменена").to_string(),
        });
        cx.notify();
    }

    pub(crate) fn run_sandbox(
        &mut self,
        strategies: Vec<Strategy>,
        open_modal: bool,
        cx: &mut Context<Self>,
    ) {
        if strategies.is_empty() {
            return;
        }

        let cancel = CancelToken::new();
        self.sandbox_cancel = cancel.clone();
        self.sandbox_generation = self.sandbox_generation.wrapping_add(1);
        let generation = self.sandbox_generation;
        self.apply_notice = None;
        self.sandbox_busy = true;
        for strategy in &strategies {
            self.sandbox_checks
                .insert(strategy.id.clone(), CheckUi::Running);
            self.sandbox_probes.remove(&strategy.id);
        }
        let ids: Vec<String> = strategies.iter().map(|s| s.id.clone()).collect();
        let total = strategies.len();
        let modal_id = if open_modal && ids.len() == 1 {
            Some(ids[0].clone())
        } else {
            None
        };
        // Single checks open the modal immediately so the live probe list has
        // its own cancel button while the script is running.
        self.check_modal = modal_id.clone();
        self.sandbox_notice = Some(Notice {
            ok: true,
            text: match self.language {
                Language::English => {
                    if self.engine.platform == Platform::Windows {
                        format!(
                            "Checking {total} preset(s); the zapret service is stopped temporarily…"
                        )
                    } else {
                        format!(
                            "Running isolated checks for {total} preset(s) in a temporary network namespace…"
                        )
                    }
                }
                Language::Russian => {
                    if self.engine.platform == Platform::Windows {
                        format!("Проверка пресетов ({total}); служба zapret временно остановлена…")
                    } else {
                        format!(
                            "Изолированная проверка пресетов ({total}) во временном сетевом пространстве имён…"
                        )
                    }
                }
            },
        });
        cx.notify();

        let engine = self.engine.clone();
        let targets = self.check_targets.clone();
        let requested = ids.clone();
        let modal_id = modal_id.clone();
        let language = self.language;
        let (events, receiver) = async_channel::unbounded::<SandboxEvent>();
        std::thread::spawn(move || {
            run_sandbox_streaming(engine, strategies, targets, events, language, cancel)
        });

        cx.spawn(async move |this, cx| {
            let mut probes_per_strategy = 0usize;
            let mut finished = false;
            while let Ok(event) = receiver.recv().await {
                if let SandboxEvent::Started {
                    probes_per_strategy: expected,
                } = &event
                {
                    probes_per_strategy = *expected;
                }
                let done = this
                    .update(cx, |view, cx| {
                        if view.sandbox_generation != generation {
                            return true;
                        }
                        let done = view.apply_sandbox_event(
                            event,
                            probes_per_strategy,
                            &requested,
                            modal_id.as_deref(),
                        );
                        cx.notify();
                        done
                    })
                    .unwrap_or(true);
                if done {
                    finished = true;
                    break;
                }
            }
            if !finished {
                this.update(cx, |view, cx| {
                    if view.sandbox_generation != generation {
                        return;
                    }
                    view.sandbox_busy = false;
                    view.watchdog.check(
                        "strategy check stopped unexpectedly",
                        "the check event stream closed without a final event",
                    );
                    view.sandbox_notice = Some(Notice {
                        ok: false,
                        text: view
                            .t(
                                "strategy check stopped unexpectedly",
                                "проверка стратегий неожиданно прервалась",
                            )
                            .to_string(),
                    });
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Applies one streamed check event and returns `true` after the final one.
    fn apply_sandbox_event(
        &mut self,
        event: SandboxEvent,
        expected: usize,
        requested: &[String],
        modal_id: Option<&str>,
    ) -> bool {
        match event {
            SandboxEvent::Started { .. } => {}
            SandboxEvent::Line(SandboxLine::Probe(probe)) => {
                let id = probe.strategy_id.clone();
                if matches!(
                    self.sandbox_checks.get(&id),
                    Some(CheckUi::Done { .. } | CheckUi::Failed(_) | CheckUi::Cancelled)
                ) {
                    return false;
                }

                let (ok, total) = {
                    let probes = self.sandbox_probes.entry(id.clone()).or_default();
                    probes.push(probe);
                    (
                        probes.iter().filter(|probe| probe.status.is_ok()).count(),
                        probes.len(),
                    )
                };
                if expected > 0 && total >= expected {
                    self.sandbox_checks.insert(id, CheckUi::Done { ok, total });
                    self.refresh_sandbox_progress(requested);
                }
            }
            SandboxEvent::Line(SandboxLine::StrategyFailed {
                strategy_id,
                message,
            }) => {
                if strategy_id == "*" {
                    for id in requested {
                        if !matches!(
                            self.sandbox_checks.get(id),
                            Some(CheckUi::Done { .. } | CheckUi::Cancelled)
                        ) {
                            self.sandbox_checks
                                .insert(id.clone(), CheckUi::Failed(shorten(&message, 140)));
                        }
                    }
                    self.sandbox_notice = Some(Notice {
                        ok: false,
                        text: shorten(&message, 240),
                    });
                } else {
                    self.sandbox_checks
                        .insert(strategy_id, CheckUi::Failed(shorten(&message, 140)));
                    self.refresh_sandbox_progress(requested);
                }
            }
            SandboxEvent::Failed(message) => {
                for id in requested {
                    if !matches!(
                        self.sandbox_checks.get(id),
                        Some(CheckUi::Done { .. } | CheckUi::Cancelled)
                    ) {
                        self.sandbox_checks
                            .insert(id.clone(), CheckUi::Failed(shorten(&message, 140)));
                    }
                }
                self.sandbox_notice = Some(Notice {
                    ok: false,
                    text: shorten(&message, 240),
                });
            }
            SandboxEvent::Cancelled => {
                for id in requested {
                    if matches!(self.sandbox_checks.get(id), Some(CheckUi::Running)) {
                        self.sandbox_checks.insert(id.clone(), CheckUi::Cancelled);
                    }
                }
                self.sandbox_busy = false;
                self.sandbox_notice = Some(Notice {
                    ok: true,
                    text: self.t("Check cancelled", "Проверка отменена").to_string(),
                });
                return true;
            }
            SandboxEvent::Finished => {
                for id in requested {
                    if matches!(
                        self.sandbox_checks.get(id),
                        Some(CheckUi::Done { .. } | CheckUi::Failed(_) | CheckUi::Cancelled)
                    ) {
                        continue;
                    }
                    let probes = self.sandbox_probes.get(id).cloned().unwrap_or_default();
                    if probes.is_empty() {
                        self.sandbox_checks
                            .insert(id.clone(), CheckUi::Failed(self.no_probes_text()));
                    } else {
                        let ok = probes.iter().filter(|probe| probe.status.is_ok()).count();
                        self.sandbox_checks.insert(
                            id.clone(),
                            CheckUi::Done {
                                ok,
                                total: probes.len(),
                            },
                        );
                    }
                }

                let mut ok_total = 0;
                let mut total = 0;
                for id in requested {
                    if let Some(probes) = self.sandbox_probes.get(id) {
                        ok_total += probes.iter().filter(|probe| probe.status.is_ok()).count();
                        total += probes.len();
                    }
                }
                let failures: Vec<String> = requested
                    .iter()
                    .filter_map(|id| match self.sandbox_checks.get(id) {
                        Some(CheckUi::Failed(message)) => Some(format!("{id}: {message}")),
                        _ => None,
                    })
                    .collect();
                if !failures.is_empty() {
                    self.watchdog
                        .check("strategy check failed", &failures.join("\n"));
                }
                if !self
                    .sandbox_notice
                    .as_ref()
                    .is_some_and(|notice| !notice.ok)
                {
                    let any_failed = requested
                        .iter()
                        .any(|id| matches!(self.sandbox_checks.get(id), Some(CheckUi::Failed(_))));
                    self.sandbox_notice = Some(Notice {
                        ok: total > 0 && ok_total == total && !any_failed,
                        text: if total == 0 {
                            self.t(
                                "no probe results returned",
                                "проверки не вернули результатов",
                            )
                            .to_string()
                        } else {
                            match self.language {
                                Language::English => format!("{ok_total}/{total} probes OK"),
                                Language::Russian => format!("успешно {ok_total}/{total}"),
                            }
                        },
                    });
                }

                if let Some(id) = modal_id {
                    self.check_modal = Some(id.to_string());
                }
                self.sandbox_busy = false;
                return true;
            }
        }
        false
    }

    fn refresh_sandbox_progress(&mut self, requested: &[String]) {
        let finished = requested
            .iter()
            .filter(|id| {
                matches!(
                    self.sandbox_checks.get(*id),
                    Some(CheckUi::Done { .. } | CheckUi::Failed(_) | CheckUi::Cancelled)
                )
            })
            .count();
        if finished < requested.len() {
            self.sandbox_notice = Some(Notice {
                ok: true,
                text: match self.language {
                    Language::English => format!(
                        "Checked {finished}/{} presets…{}",
                        requested.len(),
                        if self.engine.platform == Platform::Windows {
                            " (zapret service paused)"
                        } else {
                            ""
                        }
                    ),
                    Language::Russian => format!(
                        "Проверено {finished}/{} пресетов…{}",
                        requested.len(),
                        if self.engine.platform == Platform::Windows {
                            " (служба zapret приостановлена)"
                        } else {
                            ""
                        }
                    ),
                },
            });
        }
    }

    pub(crate) fn no_probes_text(&self) -> String {
        self.t("no probes ran", "проверки не выполнялись")
            .to_string()
    }

    pub(crate) fn close_check_modal(&mut self, cx: &mut Context<Self>) {
        self.check_modal = None;
        self.apply_notice = None;
        cx.notify();
    }

    /// Installs the checked preset and restarts the engine service.
    pub(crate) fn apply_strategy(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.install_state.is_complete() {
            let text = self
                .t("Install zapret2 first", "Сначала установите zapret2")
                .to_string();
            if self.check_modal.is_none() {
                self.sandbox_notice = Some(Notice {
                    ok: false,
                    text: text.clone(),
                });
            }
            self.apply_notice = Some(Notice { ok: false, text });
            cx.notify();
            return;
        }
        if self.apply_busy || self.sandbox_busy {
            return;
        }
        let Some(strategy) = self
            .strategies
            .iter()
            .find(|strategy| strategy.id == id)
            .cloned()
        else {
            return;
        };

        self.connection_watch.expect_change();
        self.apply_busy = true;
        self.apply_target = Some(id.to_string());
        let progress = Notice {
            ok: true,
            text: self
                .t(
                    "Installing the strategy and restarting the service…",
                    "Установка стратегии и перезапуск службы…",
                )
                .to_string(),
        };
        if self.check_modal.is_none() {
            self.sandbox_notice = Some(Notice {
                ok: true,
                text: progress.text.clone(),
            });
        }
        self.apply_notice = Some(progress);
        cx.notify();

        let engine = self.engine.clone();
        let language = self.language;
        let log_id = id.to_string();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(
                    async move { apply_strategy_blocking(engine, strategy, language) },
                )
                .await;
            this.update(cx, |view, cx| {
                view.apply_busy = false;
                view.apply_target = None;
                match result {
                    Ok(name) => {
                        view.check_modal = None;
                        let language = view.language;
                        view.sandbox_notice = Some(Notice {
                            ok: true,
                            text: match language {
                                Language::English => {
                                    format!("Applied {name}; service restarted")
                                }
                                Language::Russian => {
                                    format!("Применено: {name}; служба перезапущена")
                                }
                            },
                        });
                        view.active_strategy = read_active_strategy(&view.engine, &view.strategies);
                        view.sync_tray();
                    }
                    Err(err) => {
                        view.watchdog
                            .check(&format!("apply strategy failed: {log_id}"), &err);
                        let message = shorten(&err, 240);
                        if view.check_modal.is_none() {
                            view.sandbox_notice = Some(Notice {
                                ok: false,
                                text: message.clone(),
                            });
                        }
                        view.apply_notice = Some(Notice {
                            ok: false,
                            text: message,
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(crate) fn render_strategies(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(self.render_strategy_header(cx))
            .child(self.render_git_card(cx))
            .child(self.render_strategy_details(cx))
            .child(
                div()
                    .id("strategy-grid-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .gap_3()
                            .children(self.strategies.chunks(2).map(|pair| {
                                let mut row = div().h_flex().w_full().items_stretch().gap_3();
                                for strategy in pair {
                                    row = row.child(self.render_strategy_card(strategy, cx));
                                }
                                if pair.len() == 1 {
                                    row = row.child(div().flex_1());
                                }
                                row
                            })),
                    )
                    .overflow_y_scrollbar(),
            )
            .into_any_element()
    }

    pub(crate) fn render_strategy_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let total = self.strategies.len();
        let checked = self.sandbox_checks.len();
        let passing = self
            .sandbox_checks
            .values()
            .filter(
                |state| matches!(state, CheckUi::Done { ok, total } if *total > 0 && ok == total),
            )
            .count();
        let muted = cx.theme().muted_foreground;

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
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
                                Label::new(self.t("Strategies", "Стратегии"))
                                    .text_sm()
                                    .font_medium(),
                            )
                            .child(
                                Label::new(match self.language {
                                    Language::English => format!(
                                        "{total} presets · {passing} passing · {checked} checked"
                                    ),
                                    Language::Russian => format!(
                                        "Пресетов: {total} · прошло: {passing} · проверено: {checked}"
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
                            .child(
                                Button::new("check-all")
                                    .label(if self.sandbox_busy {
                                        self.t("Checking…", "Проверка…")
                                    } else {
                                        self.t("Check all", "Проверить все")
                                    })
                                    .secondary()
                                    .disabled(self.sandbox_busy || self.apply_busy)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.check_all_strategies(cx)),
                                    ),
                            )
                            .children(self.sandbox_busy.then(|| {
                                Button::new("cancel-all-checks")
                                    .label(self.t("Cancel", "Отмена"))
                                    .secondary()
                                    .on_click(cx.listener(|this, _, _, cx| this.cancel_sandbox(cx)))
                            })),
                    ),
            )
            .children(self.sandbox_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .children((!self.install_state.is_complete()).then(|| {
                Label::new(self.t(
                    "Install the zapret service on the Engine tab to switch presets",
                    "Установите службу zapret на вкладке «Настройки движка», чтобы переключать пресеты",
                ))
                .text_xs()
                .text_color(cx.theme().danger)
            }))
            .child(
                Label::new(if self.engine.platform == Platform::Windows {
                    self.t(
                        "Windows checks stop the zapret service temporarily and ask for administrator rights",
                        "В Windows проверки временно останавливают службу zapret и запрашивают права администратора",
                    )
                } else {
                    self.t(
                        "Isolated checks use a temporary network namespace; the running service is untouched",
                        "Изолированные проверки используют временное сетевое пространство имён; запущенная служба не затрагивается",
                    )
                })
                .text_xs()
                .text_color(muted),
            )
            .into_any_element()
    }

    /// Repository loader kept compact above the preset grid.
    pub(crate) fn render_git_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                Label::new(self.t(
                    "Load a set from a git repository",
                    "Загрузить набор из git-репозитория",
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
                    .child(div().flex_1().min_w_0().child(Input::new(&self.repo_url)))
                    .child(
                        Button::new("strategy-fetch")
                            .label(self.t("Load", "Загрузить"))
                            .secondary()
                            .on_click(
                                cx.listener(|this, _, _, cx| this.load_strategies_from_repo(cx)),
                            ),
                    ),
            )
            .children(self.strategy_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .into_any_element()
    }

    /// Full expanded options for the selected preset.
    pub(crate) fn render_strategy_details(&self, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.mono(cx);
        let muted = cx.theme().muted_foreground;

        let Some(strategy) = self
            .selected_strategy
            .as_ref()
            .and_then(|id| self.strategies.iter().find(|strategy| &strategy.id == id))
        else {
            return div()
                .w_full()
                .flex_shrink_0()
                .child(
                    Label::new(match (self.engine.platform, self.language) {
                        (Platform::Windows, Language::English) => {
                            "Select a preset to inspect its winws2 options"
                        }
                        (Platform::Windows, Language::Russian) => {
                            "Выберите пресет, чтобы посмотреть его параметры winws2"
                        }
                        (_, Language::English) => "Select a preset to inspect its nfqws2 options",
                        (_, Language::Russian) => {
                            "Выберите пресет, чтобы посмотреть его параметры nfqws2"
                        }
                    })
                    .text_xs()
                    .text_color(muted),
                )
                .into_any_element();
        };

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        Label::new(strategy.name.clone())
                            .text_xs()
                            .font_medium()
                            .text_color(muted),
                    )
                    .child(
                        Label::new(match (self.engine.platform, self.language) {
                            (Platform::Windows, Language::English) => "expanded winws2 options",
                            (Platform::Windows, Language::Russian) => {
                                "развёрнутые параметры winws2"
                            }
                            (_, Language::English) => "expanded nfqws2 options",
                            (_, Language::Russian) => "развёрнутые параметры nfqws2",
                        })
                        .text_xs()
                        .text_color(muted),
                    ),
            )
            .child(
                div()
                    .id("strategy-args")
                    .h(px(96.))
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        Label::new(strategy.expand_args(&self.engine))
                            .text_xs()
                            .font_family(mono)
                            .text_color(cx.theme().foreground),
                    ),
            )
            .into_any_element()
    }

    /// One preset card with its own isolated check button and status.
    pub(crate) fn render_strategy_card(
        &self,
        strategy: &Strategy,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.selected_strategy.as_deref() == Some(strategy.id.as_str());
        let mono = self.mono(cx);
        let muted = cx.theme().muted_foreground;
        let (status_text, status_color) = match self.sandbox_checks.get(&strategy.id) {
            Some(CheckUi::Running) => (self.t("checking…", "проверка…").to_string(), muted),
            Some(CheckUi::Done { ok, total }) if ok == total => {
                (format!("{ok}/{total} OK"), cx.theme().success)
            }
            Some(CheckUi::Done { ok, total }) => (format!("{ok}/{total} OK"), cx.theme().danger),
            Some(CheckUi::Failed(_)) => (self.t("failed", "ошибка").to_string(), cx.theme().danger),
            Some(CheckUi::Cancelled) => (self.t("cancelled", "отменено").to_string(), muted),
            None => ("—".to_string(), muted),
        };
        let running = matches!(
            self.sandbox_checks.get(&strategy.id),
            Some(CheckUi::Running)
        ) && self.sandbox_busy;
        let failure = match self.sandbox_checks.get(&strategy.id) {
            Some(CheckUi::Failed(message)) => Some(shorten(message, 110)),
            _ => None,
        };
        let select_id = strategy.id.clone();
        let check_id = strategy.id.clone();
        let switch_id = strategy.id.clone();
        let applying = self.apply_target.as_deref() == Some(strategy.id.as_str());

        div()
            .id(format!("strategy-card-{}", strategy.id))
            .v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(if selected {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .bg(cx.theme().muted)
            .on_click(cx.listener(move |this, _, _, cx| this.select_strategy(&select_id, cx)))
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new(strategy.name.clone())
                            .text_sm()
                            .font_medium()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                    )
                    .child(
                        Label::new(status_text)
                            .text_xs()
                            .text_color(status_color)
                            .whitespace_nowrap(),
                    ),
            )
            .child(
                Label::new(strategy.description.clone())
                    .text_xs()
                    .text_color(muted)
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
            .child(
                Label::new(strategy.args_preview(74))
                    .text_xs()
                    .font_family(mono)
                    .text_color(muted)
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
            .children(failure.map(|message| {
                Label::new(message)
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .whitespace_nowrap()
                    .text_ellipsis()
            }))
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(if running {
                        Button::new(format!("cancel-check-{}", strategy.id))
                            .label(self.t("Cancel", "Отмена"))
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_sandbox(cx)))
                    } else {
                        Button::new(format!("check-{}", strategy.id))
                            .label(self.t("Check", "Проверить"))
                            .small()
                            .ghost()
                            .disabled(self.sandbox_busy || self.apply_busy)
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.check_strategy(&check_id, cx)
                                }),
                            )
                    })
                    .child(
                        Button::new(format!("switch-{}", strategy.id))
                            .label(if applying {
                                self.t("Switching…", "Переключение…")
                            } else {
                                self.t("Switch", "Переключить")
                            })
                            .small()
                            .secondary()
                            .loading(applying)
                            .disabled(self.apply_busy || self.sandbox_busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_strategy(&switch_id, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}
