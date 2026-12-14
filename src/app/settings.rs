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

    /// Switches the interface language, persisting it and updating the tray.
    pub(crate) fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.language == language {
            return;
        }
        self.language = language;
        self.persist_settings();
        self.sync_tray();
        self.settings_notice = Some(Notice {
            ok: true,
            text: match language {
                Language::English => "Interface language: English".to_string(),
                Language::Russian => "Язык интерфейса: русский".to_string(),
            },
        });
        cx.notify();
    }

    /// Persists the close-to-tray preference and updates the close handler.
    pub(crate) fn set_close_to_tray(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.close_to_tray = checked;
        self.close_to_tray_flag.store(checked, Ordering::Relaxed);
        self.persist_settings();
        cx.notify();
    }

    /// Registers or unregisters the app in the platform's login startup list.
    pub(crate) fn set_autostart(&mut self, checked: bool, cx: &mut Context<Self>) {
        match set_autostart_enabled(checked) {
            Ok(()) => {
                self.autostart = checked;
                self.settings_notice = Some(Notice {
                    ok: true,
                    text: if checked {
                        self.t(
                            "zapret-hub will start when you sign in",
                            "zapret-hub будет запускаться при входе в систему",
                        )
                        .to_string()
                    } else {
                        self.t("Autostart disabled", "Автозапуск отключён")
                            .to_string()
                    },
                });
            }
            Err(err) => {
                self.settings_notice = Some(Notice {
                    ok: false,
                    text: err,
                });
            }
        }
        cx.notify();
    }

    /// Stores whether the Telegram proxy should start with the app.
    pub(crate) fn set_tg_autostart(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.tg_autostart = checked;
        self.persist_settings();
        self.settings_notice = Some(Notice {
            ok: true,
            text: if checked {
                self.t(
                    "Telegram proxy will start with zapret-hub",
                    "Telegram-прокси будет запускаться вместе с zapret-hub",
                )
                .to_string()
            } else {
                self.t(
                    "Telegram proxy autostart disabled",
                    "Автозапуск Telegram-прокси отключён",
                )
                .to_string()
            },
        });
        cx.notify();
    }

    fn persist_settings(&self) {
        if let Some(path) = &self.settings_path {
            let _ = write_settings(
                path,
                &AppSettings {
                    close_to_tray: self.close_to_tray,
                    tg_autostart: self.tg_autostart,
                    language: self.language,
                },
            );
        }
    }

    /// Opens a directory in the platform file manager.
    pub(crate) fn open_folder(
        &mut self,
        path: PathBuf,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        let name = label.to_lowercase();
        if !path.is_dir() {
            self.settings_notice = Some(Notice {
                ok: false,
                text: match self.language {
                    Language::English => {
                        format!("The {name} folder is not available: {}", path.display())
                    }
                    Language::Russian => {
                        format!("Папка «{name}» недоступна: {}", path.display())
                    }
                },
            });
            cx.notify();
            return;
        }

        let (program, args) = self.engine.platform.open_path_command(&path);
        match quiet_command(program).args(args).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                self.settings_notice = Some(Notice {
                    ok: true,
                    text: match self.language {
                        Language::English => format!("Opened the {name} folder"),
                        Language::Russian => format!("Папка «{name}» открыта"),
                    },
                });
            }
            Err(err) => {
                self.settings_notice = Some(Notice {
                    ok: false,
                    text: match self.language {
                        Language::English => format!("Cannot open the {name} folder: {err}"),
                        Language::Russian => format!("Не удалось открыть папку «{name}»: {err}"),
                    },
                });
            }
        }
        cx.notify();
    }

    /// A path field with a button that opens the folder.
    fn folder_row(
        &self,
        id: &'static str,
        label: &'static str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Div {
        let display = path.display().to_string();
        let available = path.is_dir();
        div()
            .h_flex()
            .w_full()
            .items_end()
            .gap_3()
            .child(self.field(id, label, &display, cx).flex_1().min_w_0())
            .child(
                Button::new(id)
                    .label(self.t("Open", "Открыть"))
                    .small()
                    .secondary()
                    .disabled(!available)
                    .on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.open_folder(path.clone(), label, cx)
                        }),
                    ),
            )
    }

    pub(crate) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let category = self.settings_category;
        let card = div()
            .v_flex()
            .w_full()
            .gap_4()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Label::new(category.label(self.language))
                            .text_lg()
                            .font_medium(),
                    )
                    .child(
                        Label::new(category.description(self.language))
                            .text_sm()
                            .text_color(muted),
                    ),
            )
            .child(match category {
                SettingsCategory::Appearance => self.render_setting_appearance(cx),
                SettingsCategory::Language => self.render_setting_language(cx),
                SettingsCategory::Window => self.render_setting_window(cx),
                SettingsCategory::Startup => self.render_setting_startup(cx),
                SettingsCategory::Paths => self.render_setting_paths(cx),
            })
            .children(self.settings_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }));

        div()
            .id("settings-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .max_w(px(560.))
                    .gap_4()
                    .child(
                        ButtonGroup::new("settings-categories")
                            .outline()
                            .children(SettingsCategory::ALL.into_iter().map(|category| {
                                Button::new(category.id())
                                    .label(category.label(self.language))
                                    .selected(self.settings_category == category)
                            }))
                            .on_click(cx.listener(|this, clicks: &Vec<usize>, _, cx| {
                                if let Some(category) = clicks
                                    .first()
                                    .and_then(|index| SettingsCategory::ALL.get(*index))
                                {
                                    this.settings_category = *category;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(card),
            )
            .overflow_y_scrollbar()
            .into_any_element()
    }

    fn render_setting_appearance(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        div()
            .v_flex()
            .w_full()
            .gap_2()
            .child(
                ButtonGroup::new("theme")
                    .outline()
                    .children(ThemePreference::ALL.into_iter().map(|preference| {
                        Button::new(preference.id())
                            .label(preference.label(self.language))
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
                Label::new(self.t(
                    "System follows the desktop light or dark mode",
                    "Системная тема следует светлому или тёмному режиму рабочего стола",
                ))
                .text_xs()
                .text_color(muted),
            )
    }

    fn render_setting_language(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        div()
            .v_flex()
            .w_full()
            .gap_2()
            .child(
                ButtonGroup::new("language")
                    .outline()
                    .children(Language::ALL.into_iter().map(|language| {
                        Button::new(language.id())
                            .label(language.label())
                            .selected(self.language == language)
                    }))
                    .on_click(cx.listener(|this, clicks: &Vec<usize>, _, cx| {
                        if let Some(language) =
                            clicks.first().and_then(|index| Language::ALL.get(*index))
                        {
                            this.set_language(*language, cx);
                        }
                    })),
            )
            .child(
                Label::new(self.t(
                    "The interface updates immediately and the choice is saved in settings",
                    "Интерфейс переключится сразу, выбор сохраняется в настройках",
                ))
                .text_xs()
                .text_color(muted),
            )
    }

    fn render_setting_window(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        div()
            .v_flex()
            .w_full()
            .gap_2()
            .child(
                Label::new(self.t(
                    "Closing the window keeps zapret-hub running in the system tray",
                    "При закрытии окна zapret-hub остаётся работать в системном трее",
                ))
                .text_sm()
                .text_color(muted),
            )
            .child(
                Switch::new("close-to-tray")
                    .checked(self.close_to_tray)
                    .label(self.t("Close to tray", "Сворачивать в трей"))
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_close_to_tray(*checked, cx)
                    })),
            )
            .children(self.tray_available.load(Ordering::Relaxed).then(|| {
                Label::new(self.t("System tray is available", "Системный трей доступен"))
                    .text_xs()
                    .text_color(cx.theme().success)
            }))
            .children((!self.tray_available.load(Ordering::Relaxed)).then(|| {
                Label::new(self.t(
                    "System tray is not available; the window will close normally",
                    "Системный трей недоступен; окно будет закрываться обычным образом",
                ))
                .text_xs()
                .text_color(cx.theme().danger)
            }))
    }

    fn render_setting_startup(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        div()
            .v_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .child(
                        Label::new(self.t("Application", "Приложение"))
                            .text_sm()
                            .font_medium(),
                    )
                    .child(
                        Label::new(self.t(
                            "Launch zapret-hub automatically when you sign in",
                            "Запускать zapret-hub автоматически при входе в систему",
                        ))
                        .text_sm()
                        .text_color(muted),
                    )
                    .child(
                        Switch::new("autostart")
                            .checked(self.autostart)
                            .label(self.t("Start with the system", "Запускать с системой"))
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_autostart(*checked, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        Label::new(self.t("Telegram proxy", "Telegram-прокси"))
                            .text_sm()
                            .font_medium(),
                    )
                    .child(
                        Label::new(self.t(
                            "Start the bundled Telegram proxy together with zapret-hub",
                            "Запускать встроенный Telegram-прокси вместе с zapret-hub",
                        ))
                        .text_sm()
                        .text_color(muted),
                    )
                    .child(
                        Switch::new("tg-autostart")
                            .checked(self.tg_autostart)
                            .label(self.t(
                                "Start Telegram proxy on launch",
                                "Запускать Telegram-прокси при старте",
                            ))
                            .disabled(!self.autostart)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_tg_autostart(*checked, cx)
                            })),
                    )
                    .child(
                        Label::new(if self.autostart {
                            self.t(
                                "The proxy starts together with zapret-hub at login",
                                "Прокси запускается вместе с zapret-hub при входе в систему",
                            )
                        } else {
                            self.t(
                                "Requires Start with the system: enable app autostart first",
                                "Требуется «Запускать с системой»: сначала включите автозапуск приложения",
                            )
                        })
                        .text_xs()
                        .text_color(if self.autostart {
                            muted
                        } else {
                            cx.theme().danger
                        }),
                    ),
            )
    }

    fn render_setting_paths(&self, cx: &mut Context<Self>) -> Div {
        let installed = self.install_state.is_complete();
        let engine_dir = engine_folder(&self.engine, installed);
        let strategy_dir = strategy_folder(&self.engine, installed);
        div()
            .v_flex()
            .w_full()
            .gap_2()
            .child(
                Label::new(if installed {
                    self.t(
                        "Installed layout; the service reads these folders",
                        "Установленная раскладка; служба читает эти папки",
                    )
                } else {
                    self.t(
                        "Loaded bundle; Install service copies it to the persistent location",
                        "Загруженный пакет; установка службы скопирует его в постоянную папку",
                    )
                })
                .text_xs()
                .text_color(cx.theme().muted_foreground),
            )
            .child(self.folder_row(
                "open-engine-folder",
                self.t("Engine", "Движок"),
                engine_dir,
                cx,
            ))
            .child(self.folder_row(
                "open-strategies-folder",
                self.t("Strategies", "Стратегии"),
                strategy_dir,
                cx,
            ))
    }
}
