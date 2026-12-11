use crate::app::prelude::*;
use crate::app::*;

#[cfg(windows)]
use zapret_hub_core::tg_proxy_stop_command;

impl ZapretHub {
    pub(crate) fn refresh_tg_status(&mut self) {
        if let Some(pid) = self.tg_external_pid {
            if !tg_pid_alive(pid) {
                self.tg_external_pid = None;
                self.tg_notice = Some(Notice {
                    ok: true,
                    text: "Telegram proxy exited".to_string(),
                });
            }
            return;
        }

        if let Some(child) = &mut self.tg_child {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.tg_child = None;
                    self.tg_notice = Some(Notice {
                        ok: status.success(),
                        text: format!("Telegram proxy exited ({status})"),
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    self.tg_child = None;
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
            self.tg_notice = Some(Notice {
                ok: true,
                text: format!("Attached to the running proxy (pid {pid})"),
            });
        }
    }

    pub(crate) fn start_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if self.tg_child.is_some() || self.tg_external_pid.is_some() {
            return;
        }
        if let Err(err) = self.tg_config.validate() {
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
            self.tg_notice = Some(Notice {
                ok: false,
                text: "Install the proxy dependencies first".to_string(),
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
                self.tg_notice = Some(Notice {
                    ok: true,
                    text: format!(
                        "Telegram proxy started on {}:{}",
                        self.tg_config.host, self.tg_config.port
                    ),
                });
            }
            Err(err) => {
                self.tg_notice = Some(Notice {
                    ok: false,
                    text: format!("Cannot start the proxy: {err}"),
                });
            }
        }
        cx.notify();
    }

    pub(crate) fn stop_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if let Some(pid) = self.tg_external_pid.take() {
            let stopped = terminate_tg_pid(pid);
            self.tg_notice = Some(Notice {
                ok: stopped,
                text: if stopped {
                    "Telegram proxy stopped".to_string()
                } else {
                    format!("Cannot stop the proxy (pid {pid})")
                },
            });
            cx.notify();
            return;
        }

        if let Some(mut child) = self.tg_child.take() {
            kill_tg_child(&mut child);
            self.tg_notice = Some(Notice {
                ok: true,
                text: "Telegram proxy stopped".to_string(),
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
        if let Err(err) = config.validate() {
            self.tg_notice = Some(Notice {
                ok: false,
                text: err,
            });
            cx.notify();
            return;
        }

        let running = self.tg_child.is_some() || self.tg_external_pid.is_some();
        self.tg_config = config.clone();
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
            self.stop_tg_proxy(cx);
            self.start_tg_proxy(cx);
        } else {
            self.tg_notice = Some(Notice {
                ok: true,
                text: "Telegram proxy settings saved".to_string(),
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
            text: "Proxy link copied".to_string(),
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
                    text: "Opening the link in Telegram…".to_string(),
                });
            }
            Err(err) => {
                self.tg_notice = Some(Notice {
                    ok: false,
                    text: format!("Cannot open Telegram: {err}"),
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
                text: "No data directory for the Python environment".to_string(),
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
            text: "Installing Telegram proxy dependencies…".to_string(),
        });
        cx.notify();

        let log = self.tg_log.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { run_tg_setup(&venv, &bundle, &log) })
                .await;
            this.update(cx, |view, cx| {
                view.tg_setup_busy = false;
                view.tg_notice = Some(match result {
                    Ok(()) => Notice {
                        ok: true,
                        text: "Proxy dependencies installed".to_string(),
                    },
                    Err(err) => Notice {
                        ok: false,
                        text: err,
                    },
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
            .unwrap_or_else(|| "unavailable".to_string());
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
                                                        Label::new("Telegram proxy")
                                                            .text_sm()
                                                            .font_medium(),
                                                    )
                                                    .child(
                                                        Label::new(if running {
                                                            format!(
                                                                "running on {}:{} · pid {}",
                                                                self.tg_config.host,
                                                                self.tg_config.port,
                                                                pid.unwrap_or_default()
                                                            )
                                                        } else {
                                                            "stopped".to_string()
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
                                                            .label("Start")
                                                            .primary()
                                                            .disabled(running || !ready)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.start_tg_proxy(cx)
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("tg-stop")
                                                            .label("Stop")
                                                            .danger()
                                                            .disabled(!running)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.stop_tg_proxy(cx)
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("tg-restart")
                                                            .label("Restart")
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
                                                Label::new(
                                                    "MTProto WebSocket proxy by Flowseal; works with or without zapret2",
                                                )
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
                                                                            "Downloading…"
                                                                        } else {
                                                                            "Download proxy"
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
                                                                                "Installing…"
                                                                            } else if ready {
                                                                                "Reinstall dependencies"
                                                                            } else {
                                                                                "Install dependencies"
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
                                    .child(Label::new("Connection").text_sm().font_medium())
                                    .child(
                                        Label::new(
                                            "Import the link below or add a proxy in Telegram → Settings → Advanced → Connection type → Proxy",
                                        )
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
                                                        Label::new("Host")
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
                                                        Label::new("Port")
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
                                                        Label::new("Fake TLS domain (optional)")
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
                                                Label::new("Secret")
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
                                                    .label("Save")
                                                    .secondary()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.save_tg_config(cx)
                                                    })),
                                            )
                                            .child(
                                                Button::new("tg-secret")
                                                    .label("Regenerate secret")
                                                    .ghost()
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.regenerate_tg_secret(window, cx)
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("tg-copy")
                                                    .label("Copy link")
                                                    .ghost()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.copy_tg_link(cx)
                                                    })),
                                            )
                                            .child(
                                                Button::new("tg-open")
                                                    .label("Open in Telegram")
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
                                                        Label::new("Runtime").text_sm().font_medium(),
                                                    )
                                                    .child(
                                                        Label::new(if binary.is_some() {
                                                            "Bundled binary".to_string()
                                                        } else if ready {
                                                            "Dependencies installed".to_string()
                                                        } else {
                                                            "Dependencies missing".to_string()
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
                                    .child(self.field("Bundle", &bundle_label, cx))
                                    .children(binary.is_some().then(|| {
                                        self.field("Proxy binary", &binary_label, cx)
                                    }))
                                    .children(binary.is_none().then(|| {
                                        self.field("Python environment", &venv_label, cx)
                                    }))
                                    .child(
                                        Label::new(if binary.is_some() {
                                            "The bundled executable runs without a Python installation"
                                        } else {
                                            "Setup uses uv when available, otherwise python3 -m venv"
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
                                                Label::new("Proxy log").text_sm().font_medium(),
                                            )
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .gap_2()
                                                    .child(
                                                        Button::new("tg-log-refresh")
                                                            .label("Refresh")
                                                            .small()
                                                            .ghost()
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.refresh_tg_status();
                                                                cx.notify();
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("tg-log-clear")
                                                            .label("Clear")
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
                                                Label::new("No output yet")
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

/// Whether `pid` still runs the bundled proxy module.
fn tg_pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    let alive = {
        const MODULE: &[u8] = b"proxy.tg_ws_proxy";
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .map(|raw| raw.windows(MODULE.len()).any(|window| window == MODULE))
            .unwrap_or(false)
    };
    #[cfg(windows)]
    let alive = quiet_command("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .map(|out| {
            let stdout = String::from_utf8_lossy(&out.stdout);
            out.status.success() && stdout.contains(&pid.to_string())
        })
        .unwrap_or(false);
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
fn terminate_tg_pid(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let target = pid.to_string();
        let _ = quiet_command("kill")
            .args(["-TERM", target.as_str()])
            .status();
        for _ in 0..30 {
            if !tg_pid_alive(pid) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = quiet_command("kill")
            .args(["-KILL", target.as_str()])
            .status();
        for _ in 0..10 {
            if !tg_pid_alive(pid) {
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
            if !tg_pid_alive(pid) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }
}
