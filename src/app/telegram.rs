use crate::app::prelude::*;
use crate::app::*;

#[cfg(windows)]
use zapret_hub_core::tg_proxy_stop_command;

impl ZapretHub {
    pub(crate) fn refresh_tg_status(&mut self) {
        if let Some(pid) = self.tg_external_pid {
            if !tg_pid_alive(pid, &self.tg_config) {
                self.tg_external_pid = None;
                self.watchdog.connection(
                    "telegram proxy connection lost",
                    &format!("external proxy pid {pid} is no longer running"),
                );
                self.tg_notice = Some(Notice {
                    ok: true,
                    text: self
                        .t("Telegram proxy exited", "Telegram-прокси завершился")
                        .to_string(),
                });
            }
            return;
        }

        if let Some(child) = &mut self.tg_child {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.tg_child = None;
                    self.watchdog.connection(
                        "telegram proxy exited unexpectedly",
                        &format!("proxy process exited with {status}"),
                    );
                    let language = self.language;
                    self.tg_notice = Some(Notice {
                        ok: status.success(),
                        text: match language {
                            Language::English => format!("Telegram proxy exited ({status})"),
                            Language::Russian => {
                                format!("Telegram-прокси завершился ({status})")
                            }
                        },
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    self.tg_child = None;
                    self.watchdog
                        .connection("telegram proxy status check failed", &err.to_string());
                    self.tg_notice = Some(Notice {
                        ok: false,
                        text: err.to_string(),
                    });
                }
            }
            return;
        }

        if self.active_tab == Tab::Telegram
            && tg_proxy_adoptable(self.engine.platform)
            && let Some(pid) = find_tg_proxy(&self.tg_config)
        {
            self.tg_external_pid = Some(pid);
            let language = self.language;
            self.tg_notice = Some(Notice {
                ok: true,
                text: match language {
                    Language::English => format!("Attached to the running proxy (pid {pid})"),
                    Language::Russian => {
                        format!("Подключено к запущенному прокси (pid {pid})")
                    }
                },
            });
        }
    }

    pub(crate) fn start_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if self.tg_child.is_some() || self.tg_external_pid.is_some() {
            return;
        }
        if let Err(err) = self.tg_config.validate_in(self.language) {
            self.tg_notice = Some(Notice {
                ok: false,
                text: err,
            });
            cx.notify();
            return;
        }
        let Some((program, args)) = tg_proxy_launch(
            self.engine.platform,
            &self.tg_bundle,
            self.tg_venv.as_deref(),
            &self.tg_config,
        ) else {
            self.watchdog.connection(
                "telegram proxy cannot start",
                "the proxy binary or Python environment is unavailable",
            );
            self.tg_notice = Some(Notice {
                ok: false,
                text: self
                    .t(
                        "Install the proxy dependencies first",
                        "Сначала установите зависимости прокси",
                    )
                    .to_string(),
            });
            cx.notify();
            return;
        };

        let mut command = quiet_command(&program);
        command
            .args(&args)
            .current_dir(&self.tg_bundle)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        match command.spawn() {
            Ok(mut child) => {
                #[cfg(windows)]
                {
                    if self.tg_job.is_none() {
                        self.tg_job = create_child_job();
                    }
                    if let Some(job) = &self.tg_job {
                        assign_child_to_job(job, &child);
                    }
                }
                if let Ok(mut log) = self.tg_log.lock() {
                    log.clear();
                }
                if let Some(stdout) = child.stdout.take() {
                    spawn_log_reader(stdout, self.tg_log.clone());
                }
                if let Some(stderr) = child.stderr.take() {
                    spawn_log_reader(stderr, self.tg_log.clone());
                }
                self.tg_child = Some(child);
                let language = self.language;
                self.tg_notice = Some(Notice {
                    ok: true,
                    text: match language {
                        Language::English => format!(
                            "Telegram proxy started on {}:{}",
                            self.tg_config.host, self.tg_config.port
                        ),
                        Language::Russian => format!(
                            "Telegram-прокси запущен на {}:{}",
                            self.tg_config.host, self.tg_config.port
                        ),
                    },
                });
            }
            Err(err) => {
                self.watchdog
                    .connection("telegram proxy failed to start", &err.to_string());
                let language = self.language;
                self.tg_notice = Some(Notice {
                    ok: false,
                    text: match language {
                        Language::English => format!("Cannot start the proxy: {err}"),
                        Language::Russian => {
                            format!("Не удалось запустить прокси: {err}")
                        }
                    },
                });
            }
        }
        cx.notify();
    }

    pub(crate) fn stop_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if let Some(pid) = self.tg_external_pid.take() {
            let stopped = terminate_tg_pid(pid, &self.tg_config);
            if !stopped {
                self.watchdog.connection(
                    "telegram proxy failed to stop",
                    &format!("cannot stop proxy pid {pid}"),
                );
            }
            let language = self.language;
            self.tg_notice = Some(Notice {
                ok: stopped,
                text: if stopped {
                    language
                        .pick("Telegram proxy stopped", "Telegram-прокси остановлен")
                        .to_string()
                } else {
                    match language {
                        Language::English => format!("Cannot stop the proxy (pid {pid})"),
                        Language::Russian => {
                            format!("Не удалось остановить прокси (pid {pid})")
                        }
                    }
                },
            });
            cx.notify();
            return;
        }

        if let Some(mut child) = self.tg_child.take() {
            kill_tg_child(&mut child);
            self.tg_notice = Some(Notice {
                ok: true,
                text: self
                    .t("Telegram proxy stopped", "Telegram-прокси остановлен")
                    .to_string(),
            });
        }
        cx.notify();
    }

    pub(crate) fn restart_tg_proxy(&mut self, cx: &mut Context<Self>) {
        self.stop_tg_proxy(cx);
        self.start_tg_proxy(cx);
    }

    pub(crate) fn save_tg_config(&mut self, cx: &mut Context<Self>) {
        let config = TgProxyConfig {
            host: self.tg_host.read(cx).value().trim().to_string(),
            port: self
                .tg_port
                .read(cx)
                .value()
                .trim()
                .parse::<u16>()
                .unwrap_or(0),
            secret: self.tg_secret.read(cx).value().trim().to_string(),
            fake_tls_domain: self.tg_tls.read(cx).value().trim().to_string(),
        };
        if let Err(err) = config.validate_in(self.language) {
            self.tg_notice = Some(Notice {
                ok: false,
                text: err,
            });
            cx.notify();
            return;
        }

        let running = self.tg_child.is_some() || self.tg_external_pid.is_some();
        if let Some(path) = &self.tg_config_path
            && let Err(err) = write_tg_proxy_config(path, &config)
        {
            self.tg_notice = Some(Notice {
                ok: false,
                text: err,
            });
            cx.notify();
            return;
        }

        if running {
            // Stop the old instance while `self.tg_config` still describes it,
            // so liveness checks match the running port and secret.
            self.stop_tg_proxy(cx);
        }
        self.tg_config = config;
        if running {
            self.start_tg_proxy(cx);
        } else {
            self.tg_notice = Some(Notice {
                ok: true,
                text: self
                    .t(
                        "Telegram proxy settings saved",
                        "Настройки Telegram-прокси сохранены",
                    )
                    .to_string(),
            });
            cx.notify();
        }
    }

    pub(crate) fn regenerate_tg_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let secret = random_secret();
        self.tg_secret
            .update(cx, |state, cx| state.set_value(secret.clone(), window, cx));
        self.save_tg_config(cx);
    }

    pub(crate) fn copy_tg_link(&mut self, cx: &mut Context<Self>) {
        let link = tg_proxy_link(&self.tg_config);
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.tg_notice = Some(Notice {
            ok: true,
            text: self
                .t("Proxy link copied", "Ссылка на прокси скопирована")
                .to_string(),
        });
        cx.notify();
    }

    pub(crate) fn open_tg_link(&mut self, cx: &mut Context<Self>) {
        let link = tg_proxy_link(&self.tg_config);
        let (program, args) = Platform::current().open_url_command(&link);
        match quiet_command(program).args(args).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                self.tg_notice = Some(Notice {
                    ok: true,
                    text: self
                        .t(
                            "Opening the link in Telegram…",
                            "Открытие ссылки в Telegram…",
                        )
                        .to_string(),
                });
            }
            Err(err) => {
                let language = self.language;
                self.tg_notice = Some(Notice {
                    ok: false,
                    text: match language {
                        Language::English => format!("Cannot open Telegram: {err}"),
                        Language::Russian => {
                            format!("Не удалось открыть Telegram: {err}")
                        }
                    },
                });
            }
        }
        cx.notify();
    }

    pub(crate) fn setup_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if self.tg_setup_busy {
            return;
        }
        let Some(venv) = self.tg_venv.clone() else {
            self.tg_notice = Some(Notice {
                ok: false,
                text: self
                    .t(
                        "No data directory for the Python environment",
                        "Нет папки данных для окружения Python",
                    )
                    .to_string(),
            });
            cx.notify();
            return;
        };
        let bundle = self.tg_bundle.clone();
        self.tg_setup_busy = true;
        if let Ok(mut log) = self.tg_log.lock() {
            log.clear();
        }
        self.tg_notice = Some(Notice {
            ok: true,
            text: self
                .t(
                    "Installing Telegram proxy dependencies…",
                    "Установка зависимостей Telegram-прокси…",
                )
                .to_string(),
        });
        cx.notify();

        let log = self.tg_log.clone();
        let language = self.language;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { run_tg_setup(&venv, &bundle, &log, language) })
                .await;
            this.update(cx, |view, cx| {
                view.tg_setup_busy = false;
                view.tg_notice = Some(match result {
                    Ok(()) => {
                        let language = view.language;
                        Notice {
                            ok: true,
                            text: language
                                .pick(
                                    "Proxy dependencies installed",
                                    "Зависимости прокси установлены",
                                )
                                .to_string(),
                        }
                    }
                    Err(err) => {
                        view.watchdog
                            .connection("telegram proxy setup failed", &err);
                        Notice {
                            ok: false,
                            text: err,
                        }
                    }
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(crate) fn render_telegram(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mono = self.mono(cx);
        let pid = self
            .tg_external_pid
            .or_else(|| self.tg_child.as_ref().map(Child::id));
        let running = pid.is_some();
        let binary = tg_proxy_binary(self.engine.platform, &self.tg_bundle);
        let ready = binary.is_some()
            || self
                .tg_venv
                .as_deref()
                .is_some_and(|venv| tg_proxy_ready(&self.tg_bundle, venv));
        let link = tg_proxy_link(&self.tg_config);
        let bundle_label = self.tg_bundle.display().to_string();
        let binary_label = binary
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let venv_label = self
            .tg_venv
            .as_ref()
            .map(|venv| venv.display().to_string())
            .unwrap_or_else(|| self.t("unavailable", "недоступно").to_string());
        let log_lines: Vec<String> = self
            .tg_log
            .lock()
            .map(|log| log.lines().map(str::to_string).collect())
            .unwrap_or_default();

        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(
                div()
                    .id("tg-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .gap_4()
                            .child(
                                div()
                                    .v_flex()
                                    .w_full()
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
                                                    .child(
                                                        div()
                                                            .size(px(8.))
                                                            .rounded_sm()
                                                            .bg(if running {
                                                                cx.theme().success
                                                            } else {
                                                                cx.theme().danger
                                                            }),
                                                    )
                                                    .child(
                                                        Label::new(self.t(
                                                            "Telegram proxy",
                                                            "Telegram-прокси",
                                                        ))
                                                        .text_sm()
                                                        .font_medium(),
                                                    )
                                                    .child(
                                                        Label::new(if running {
                                                            match self.language {
                                                                Language::English => format!(
                                                                    "running on {}:{} · pid {}",
                                                                    self.tg_config.host,
                                                                    self.tg_config.port,
                                                                    pid.unwrap_or_default()
                                                                ),
                                                                Language::Russian => format!(
                                                                    "работает на {}:{} · pid {}",
                                                                    self.tg_config.host,
                                                                    self.tg_config.port,
                                                                    pid.unwrap_or_default()
                                                                ),
                                                            }
                                                        } else {
                                                            self.t("stopped", "остановлен")
                                                                .to_string()
                                                        })
                                                        .text_xs()
                                                        .text_color(muted)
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
                                                    .child(
                                                        Button::new("tg-start")
                                                            .label(self.t("Start", "Запустить"))
                                                            .primary()
                                                            .disabled(running || !ready)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.start_tg_proxy(cx)
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("tg-stop")
                                                            .label(self.t("Stop", "Остановить"))
                                                            .danger()
                                                            .disabled(!running)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.stop_tg_proxy(cx)
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("tg-restart")
                                                            .label(self.t("Restart", "Перезапустить"))
                                                            .secondary()
                                                            .disabled(!running || !ready)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.restart_tg_proxy(cx)
                                                            })),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                Label::new(self.t(
                                                    "MTProto WebSocket proxy by Flowseal; works with or without zapret2",
                                                    "MTProto WebSocket-прокси от Flowseal; работает с zapret2 и без него",
                                                ))
                                                .text_xs()
                                                .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .flex_shrink_0()
                                                    .items_center()
                                                    .gap_2()
                                                    .children(
                                                        (self.tg_setup_busy
                                                            || self.engine_download_busy)
                                                            .then(|| Spinner::new().small()),
                                                    )
                                                    .children(binary.is_none().then(|| {
                                                        div()
                                                            .h_flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                Button::new("tg-download")
                                                                    .label(
                                                                        if self.engine_download_busy {
                                                                            self.t(
                                                                                "Downloading…",
                                                                                "Загрузка…",
                                                                            )
                                                                        } else {
                                                                            self.t(
                                                                                "Download proxy",
                                                                                "Загрузить прокси",
                                                                            )
                                                                        },
                                                                    )
                                                                    .secondary()
                                                                    .disabled(self.engine_download_busy)
                                                                    .on_click(cx.listener(
                                                                        |this, _, _, cx| {
                                                                            this.download_runtime(cx)
                                                                        },
                                                                    )),
                                                            )
                                                            .children(
                                                                self.tg_bundle
                                                                    .join("proxy")
                                                                    .join("tg_ws_proxy.py")
                                                                    .is_file()
                                                                    .then(|| {
                                                                        Button::new("tg-install")
                                                                            .label(if self.tg_setup_busy {
                                                                                self.t(
                                                                                    "Installing…",
                                                                                    "Установка…",
                                                                                )
                                                                            } else if ready {
                                                                                self.t(
                                                                                    "Reinstall dependencies",
                                                                                    "Переустановить зависимости",
                                                                                )
                                                                            } else {
                                                                                self.t(
                                                                                    "Install dependencies",
                                                                                    "Установить зависимости",
                                                                                )
                                                                            })
                                                                            .ghost()
                                                                            .disabled(self.tg_setup_busy)
                                                                            .on_click(cx.listener(
                                                                                |this, _, _, cx| {
                                                                                    this.setup_tg_proxy(cx)
                                                                                },
                                                                            ))
                                                                    }),
                                                            )
                                                    })),
                                            ),
                                    )
                                    .children(self.tg_notice.iter().map(|notice| {
                                        Label::new(notice.text.clone()).text_xs().text_color(
                                            if notice.ok {
                                                cx.theme().muted_foreground
                                            } else {
                                                cx.theme().danger
                                            },
                                        )
                                    })),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .w_full()
                                    .gap_3()
                                    .p_5()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().muted)
                                    .child(
                                        Label::new(self.t("Connection", "Подключение"))
                                            .text_sm()
                                            .font_medium(),
                                    )
                                    .child(
                                        Label::new(self.t(
                                            "Import the link below or add a proxy in Telegram → Settings → Advanced → Connection type → Proxy",
                                            "Импортируйте ссылку ниже или добавьте прокси в Telegram → Настройки → Продвинутые настройки → Тип соединения → Прокси",
                                        ))
                                        .text_xs()
                                        .text_color(muted),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .w_full()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_1()
                                                    .child(
                                                        Label::new(self.t("Host", "Хост"))
                                                            .text_xs()
                                                            .text_color(muted),
                                                    )
                                                    .child(Input::new(&self.tg_host)),
                                            )
                                            .child(
                                                div()
                                                    .v_flex()
                                                    .w(px(110.))
                                                    .flex_shrink_0()
                                                    .gap_1()
                                                    .child(
                                                        Label::new(self.t("Port", "Порт"))
                                                            .text_xs()
                                                            .text_color(muted),
                                                    )
                                                    .child(Input::new(&self.tg_port)),
                                            )
                                            .child(
                                                div()
                                                    .v_flex()
                                                    .w(px(220.))
                                                    .flex_shrink_0()
                                                    .gap_1()
                                                    .child(
                                                        Label::new(self.t(
                                                            "Fake TLS domain (optional)",
                                                            "Домен Fake TLS (необязательно)",
                                                        ))
                                                        .text_xs()
                                                        .text_color(muted),
                                                    )
                                                    .child(Input::new(&self.tg_tls)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .v_flex()
                                            .w_full()
                                            .gap_1()
                                            .child(
                                                Label::new(self.t("Secret", "Секрет"))
                                                    .text_xs()
                                                    .text_color(muted),
                                            )
                                            .child(Input::new(&self.tg_secret)),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .w_full()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Button::new("tg-save")
                                                    .label(self.t("Save", "Сохранить"))
                                                    .secondary()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.save_tg_config(cx)
                                                    })),
                                            )
                                            .child(
                                                Button::new("tg-secret")
                                                    .label(self.t(
                                                        "Regenerate secret",
                                                        "Сгенерировать секрет заново",
                                                    ))
                                                    .ghost()
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.regenerate_tg_secret(window, cx)
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("tg-copy")
                                                    .label(self.t(
                                                        "Copy link",
                                                        "Копировать ссылку",
                                                    ))
                                                    .ghost()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.copy_tg_link(cx)
                                                    })),
                                            )
                                            .child(
                                                Button::new("tg-open")
                                                    .label(self.t(
                                                        "Open in Telegram",
                                                        "Открыть в Telegram",
                                                    ))
                                                    .ghost()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.open_tg_link(cx)
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .p_3()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(cx.theme().background)
                                            .child(
                                                Label::new(link)
                                                    .text_xs()
                                                    .font_family(mono.clone())
                                                    .whitespace_nowrap()
                                                    .text_ellipsis(),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .w_full()
                                    .gap_2()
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
                                                    .gap_1()
                                                    .child(
                                                        Label::new(self.t(
                                                            "Runtime",
                                                            "Среда выполнения",
                                                        ))
                                                        .text_sm()
                                                        .font_medium(),
                                                    )
                                                    .child(
                                                        Label::new(if binary.is_some() {
                                                            self.t(
                                                                "Bundled binary",
                                                                "Встроенный бинарник",
                                                            )
                                                            .to_string()
                                                        } else if ready {
                                                            self.t(
                                                                "Dependencies installed",
                                                                "Зависимости установлены",
                                                            )
                                                            .to_string()
                                                        } else {
                                                            self.t(
                                                                "Dependencies missing",
                                                                "Зависимости отсутствуют",
                                                            )
                                                            .to_string()
                                                        })
                                                        .text_xs()
                                                        .text_color(if ready {
                                                            cx.theme().success
                                                        } else {
                                                            cx.theme().danger
                                                        }),
                                                    ),
                                            )
                                            .child(self.dot(cx)),
                                    )
                                    .child(self.field(
                                        "bundle",
                                        self.t("Bundle", "Пакет"),
                                        &bundle_label,
                                        cx,
                                    ))
                                    .children(binary.is_some().then(|| {
                                        self.field(
                                            "proxy-binary",
                                            self.t("Proxy binary", "Бинарник прокси"),
                                            &binary_label,
                                            cx,
                                        )
                                    }))
                                    .children(binary.is_none().then(|| {
                                        self.field(
                                            "python-environment",
                                            self.t(
                                                "Python environment",
                                                "Окружение Python",
                                            ),
                                            &venv_label,
                                            cx,
                                        )
                                    }))
                                    .child(
                                        Label::new(if binary.is_some() {
                                            self.t(
                                                "The bundled executable runs without a Python installation",
                                                "Встроенный исполняемый файл работает без установки Python",
                                            )
                                        } else {
                                            self.t(
                                                "Setup uses uv when available, otherwise python3 -m venv",
                                                "Установка использует uv, если он доступен, иначе python3 -m venv",
                                            )
                                        })
                                        .text_xs()
                                        .text_color(muted),
                                    ),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .w_full()
                                    .gap_2()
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
                                                Label::new(self.t(
                                                    "Proxy log",
                                                    "Журнал прокси",
                                                ))
                                                .text_sm()
                                                .font_medium(),
                                            )
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .gap_2()
                                                    .child(
                                                        Button::new("tg-log-refresh")
                                                            .label(self.t("Refresh", "Обновить"))
                                                            .small()
                                                            .ghost()
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.refresh_tg_status();
                                                                cx.notify();
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("tg-log-clear")
                                                            .label(self.t("Clear", "Очистить"))
                                                            .small()
                                                            .ghost()
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                if let Ok(mut log) = this.tg_log.lock()
                                                                {
                                                                    log.clear();
                                                                }
                                                                cx.notify();
                                                            })),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tg-log")
                                            .w_full()
                                            .h(px(200.))
                                            .p_3()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(cx.theme().background)
                                            .overflow_y_scrollbar()
                                            .child(if log_lines.is_empty() {
                                                Label::new(self.t(
                                                    "No output yet",
                                                    "Вывода пока нет",
                                                ))
                                                .text_xs()
                                                .text_color(muted)
                                                .into_any_element()
                                            } else {
                                                div()
                                                    .v_flex()
                                                    .w_full()
                                                    .children(
                                                        log_lines.into_iter().enumerate().map(
                                                            |(index, line)| {
                                                                Label::new(line)
                                                                    .id(format!("tg-log-{index}"))
                                                                    .text_xs()
                                                                    .font_family(mono.clone())
                                                                    .whitespace_nowrap()
                                                                    .text_ellipsis()
                                                            },
                                                        ),
                                                    )
                                                    .into_any_element()
                                            }),
                                    ),
                            ),
                    )
                    .overflow_y_scrollbar(),
            )
            .into_any_element()
    }
}

/// Whether `pid` still runs the bundled proxy for `config`.
fn tg_pid_alive(pid: u32, config: &TgProxyConfig) -> bool {
    #[cfg(unix)]
    let alive = tg_proxy_pid_matches(Path::new("/proc"), pid, config);
    #[cfg(windows)]
    let alive = {
        let _ = config;
        quiet_command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|out| {
                let stdout = String::from_utf8_lossy(&out.stdout);
                out.status.success() && stdout.contains(&pid.to_string())
            })
            .unwrap_or(false)
    };
    alive
}

/// Stops a spawned proxy together with any child processes it created.
///
/// On Windows the venv launcher may own descendants, so `taskkill /T /F` takes
/// the whole tree down. The child is then reaped so the handle does not leak.
pub(crate) fn kill_tg_child(child: &mut Child) {
    #[cfg(windows)]
    {
        let (program, args) = tg_proxy_stop_command(Platform::Windows, child.id());
        let _ = quiet_command(program).args(&args).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Terminates an adopted proxy, escalating to a hard kill after a short grace.
fn terminate_tg_pid(pid: u32, config: &TgProxyConfig) -> bool {
    #[cfg(unix)]
    {
        let target = pid.to_string();
        let _ = quiet_command("kill")
            .args(["-TERM", target.as_str()])
            .status();
        for _ in 0..30 {
            if !tg_pid_alive(pid, config) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = quiet_command("kill")
            .args(["-KILL", target.as_str()])
            .status();
        for _ in 0..10 {
            if !tg_pid_alive(pid, config) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }
    #[cfg(windows)]
    {
        let (program, args) = tg_proxy_stop_command(Platform::Windows, pid);
        let _ = quiet_command(program).args(&args).status();
        for _ in 0..40 {
            if !tg_pid_alive(pid, config) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }
}
