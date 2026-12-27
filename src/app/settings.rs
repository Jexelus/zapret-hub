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
                    engine_path: self.engine_path.clone(),
                    strategies_path: self.strategies_path.clone(),
                    log_dir: self.log_dir.clone(),
                },
            );
        }
    }

    /// Applies a custom engine directory and reloads everything derived from it.
    pub(crate) fn save_engine_path(&mut self, cx: &mut Context<Self>) {
        let raw = self.engine_path_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.clear_engine_path(cx);
            return;
        }
        let path = expand_user_path(Path::new(&raw));
        if !path.is_dir() {
            let text = match self.language {
                Language::English => format!("Engine folder not found: {}", path.display()),
                Language::Russian => {
                    format!("Папка движка не найдена: {}", path.display())
                }
            };
            self.settings_notice = Some(Notice { ok: false, text });
            cx.notify();
            return;
        }
        let Some(engine) = Engine::discover_from_path(&path) else {
            let text = match self.language {
                Language::English => format!("No engine.conf found in {}", path.display()),
                Language::Russian => {
                    format!("Файл engine.conf не найден в {}", path.display())
                }
            };
            self.settings_notice = Some(Notice { ok: false, text });
            cx.notify();
            return;
        };
        self.engine_path = Some(path);
        self.apply_engine(engine);
        self.persist_settings();
        let text = match self.language {
            Language::English => format!("Engine path: {}", self.engine.root.display()),
            Language::Russian => format!("Путь движка: {}", self.engine.root.display()),
        };
        self.settings_notice = Some(Notice { ok: true, text });
        cx.notify();
    }

    fn clear_engine_path(&mut self, cx: &mut Context<Self>) {
        self.engine_path = None;
        self.apply_engine(Engine::discover_with(None));
        self.persist_settings();
        self.settings_notice = Some(Notice {
            ok: true,
            text: self
                .t(
                    "Engine path reset to automatic",
                    "Путь движка сброшен на автоматический",
                )
                .to_string(),
        });
        cx.notify();
    }

    /// Clears the custom engine path and restores automatic discovery.
    pub(crate) fn reset_engine_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.engine_path_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_engine_path(cx);
    }

    /// Applies a custom strategies directory and reloads the preset catalog.
    pub(crate) fn save_strategies_path(&mut self, cx: &mut Context<Self>) {
        let raw = self
            .strategies_path_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if raw.is_empty() {
            self.clear_strategies_path(cx);
            return;
        }
        let path = expand_user_path(Path::new(&raw));
        if !path.is_dir() {
            let text = match self.language {
                Language::English => format!("Strategies folder not found: {}", path.display()),
                Language::Russian => {
                    format!("Папка стратегий не найдена: {}", path.display())
                }
            };
            self.settings_notice = Some(Notice { ok: false, text });
            cx.notify();
            return;
        }
        let count = load_custom_strategies(&path).len();
        self.strategies_path = Some(path.clone());
        self.apply_engine(self.engine.clone());
        self.persist_settings();
        let text = match self.language {
            Language::English if count > 0 => {
                format!("Loaded {count} strategies from {}", path.display())
            }
            Language::English => format!("No strategy files found in {}", path.display()),
            Language::Russian if count > 0 => {
                format!("Загружено стратегий: {count} из {}", path.display())
            }
            Language::Russian => {
                format!("В папке {} нет файлов стратегий", path.display())
            }
        };
        self.settings_notice = Some(Notice {
            ok: count > 0,
            text,
        });
        cx.notify();
    }

    fn clear_strategies_path(&mut self, cx: &mut Context<Self>) {
        self.strategies_path = None;
        self.apply_engine(self.engine.clone());
        self.persist_settings();
        self.settings_notice = Some(Notice {
            ok: true,
            text: self
                .t(
                    "Strategies path reset to automatic",
                    "Путь стратегий сброшен на автоматический",
                )
                .to_string(),
        });
        cx.notify();
    }

    /// Clears the custom strategies path and restores the default catalog.
    pub(crate) fn reset_strategies_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.strategies_path_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_strategies_path(cx);
    }

    /// Applies a custom log directory and retargets the watchdog log there.
    pub(crate) fn save_log_dir(&mut self, cx: &mut Context<Self>) {
        let raw = self.log_dir_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.clear_log_dir(cx);
            return;
        }
        let path = expand_user_path(Path::new(&raw));
        if let Err(err) = std::fs::create_dir_all(&path) {
            let text = match self.language {
                Language::English => {
                    format!("Cannot create the logs folder {}: {err}", path.display())
                }
                Language::Russian => {
                    format!("Не удалось создать папку логов {}: {err}", path.display())
                }
            };
            self.settings_notice = Some(Notice { ok: false, text });
            cx.notify();
            return;
        }
        if !path.is_dir() {
            let text = match self.language {
                Language::English => format!("Logs path is not a folder: {}", path.display()),
                Language::Russian => {
                    format!("Путь логов не является папкой: {}", path.display())
                }
            };
            self.settings_notice = Some(Notice { ok: false, text });
            cx.notify();
            return;
        }
        self.log_dir = Some(path.clone());
        let log_path = watchdog_log_path_for(Some(&path));
        self.watchdog.set_path(log_path.clone());
        self.watchdog.lifecycle(
            "log directory changed",
            &format!("watchdog log: {}", log_path.display()),
        );
        self.persist_settings();
        let text = match self.language {
            Language::English => format!("Watchdog log: {}", log_path.display()),
            Language::Russian => format!("Watchdog-лог: {}", log_path.display()),
        };
        self.settings_notice = Some(Notice { ok: true, text });
        cx.notify();
    }

    fn clear_log_dir(&mut self, cx: &mut Context<Self>) {
        self.log_dir = None;
        let log_path = watchdog_log_path_for(None);
        self.watchdog.set_path(log_path.clone());
        self.watchdog.lifecycle(
            "log directory reset",
            &format!("watchdog log: {}", log_path.display()),
        );
        self.persist_settings();
        let text = match self.language {
            Language::English => format!("Watchdog log: {}", log_path.display()),
            Language::Russian => format!("Watchdog-лог: {}", log_path.display()),
        };
        self.settings_notice = Some(Notice { ok: true, text });
        cx.notify();
    }

    /// Clears the custom log directory and restores the default watchdog path.
    pub(crate) fn reset_log_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.log_dir_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_log_dir(cx);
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

    /// A file path row whose Open button opens the containing folder.
    fn file_row(
        &self,
        id: &'static str,
        label: &'static str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Div {
        let display = path.display().to_string();
        let open_dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let available = open_dir.is_dir();
        let folder_label = self.t("logs", "логи");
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_folder(open_dir.clone(), folder_label, cx)
                    })),
            )
    }

    /// An editable custom-path row with Apply and Auto buttons.
    fn path_editor_row(
        &self,
        id: &'static str,
        label: &'static str,
        input: &Entity<InputState>,
        has_custom: bool,
        setting: PathSetting,
        cx: &mut Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        div()
            .v_flex()
            .w_full()
            .gap_1()
            .child(Label::new(label).text_xs().text_color(muted))
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                    .child(
                        Button::new(format!("{id}-save"))
                            .label(self.t("Apply", "Применить"))
                            .small()
                            .secondary()
                            .on_click(cx.listener(move |this, _, _, cx| match setting {
                                PathSetting::Engine => this.save_engine_path(cx),
                                PathSetting::Strategies => this.save_strategies_path(cx),
                                PathSetting::Logs => this.save_log_dir(cx),
                            })),
                    )
                    .child(
                        Button::new(format!("{id}-reset"))
                            .label(self.t("Auto", "Авто"))
                            .small()
                            .ghost()
                            .disabled(!has_custom)
                            .on_click(cx.listener(move |this, _, window, cx| match setting {
                                PathSetting::Engine => this.reset_engine_path(window, cx),
                                PathSetting::Strategies => this.reset_strategies_path(window, cx),
                                PathSetting::Logs => this.reset_log_dir(window, cx),
                            })),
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
        let strategy_dir = self
            .strategies_path
            .clone()
            .unwrap_or_else(|| strategy_folder(&self.engine, installed));
        let muted = cx.theme().muted_foreground;
        div()
            .v_flex()
            .w_full()
            .gap_4()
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
                .text_color(muted),
            )
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .child(self.folder_row(
                        "open-engine-folder",
                        self.t("Engine", "Движок"),
                        engine_dir,
                        cx,
                    ))
                    .child(self.path_editor_row(
                        "engine-path",
                        self.t(
                            "Custom engine folder (empty — automatic)",
                            "Своя папка движка (пусто — автоматически)",
                        ),
                        &self.engine_path_input,
                        self.engine_path.is_some(),
                        PathSetting::Engine,
                        cx,
                    )),
            )
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .child(self.folder_row(
                        "open-strategies-folder",
                        self.t("Strategies", "Стратегии"),
                        strategy_dir,
                        cx,
                    ))
                    .child(self.path_editor_row(
                        "strategies-path",
                        self.t(
                            "Custom strategies folder (empty — automatic)",
                            "Своя папка стратегий (пусто — автоматически)",
                        ),
                        &self.strategies_path_input,
                        self.strategies_path.is_some(),
                        PathSetting::Strategies,
                        cx,
                    )),
            )
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .child(self.file_row(
                        "watchdog-log",
                        self.t("Watchdog log", "Watchdog-лог"),
                        self.watchdog.path(),
                        cx,
                    ))
                    .child(self.path_editor_row(
                        "log-dir",
                        self.t(
                            "Logs folder (empty — default)",
                            "Папка логов (пусто — по умолчанию)",
                        ),
                        &self.log_dir_input,
                        self.log_dir.is_some(),
                        PathSetting::Logs,
                        cx,
                    )),
            )
    }
}

#[derive(Clone, Copy)]
enum PathSetting {
    Engine,
    Strategies,
    Logs,
}
