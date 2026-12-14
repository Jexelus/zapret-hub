use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    pub(crate) fn select_host_list(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.hosts_files.get(index).map(|file| file.path.clone()) else {
            return;
        };
        self.hosts_selected = Some(index);

        match read_host_list(&path) {
            Ok(content) => {
                self.hosts_editor
                    .update(cx, |state, cx| state.set_value(content, window, cx));
                self.hosts_notice = None;
            }
            Err(err) => {
                self.hosts_notice = Some(Notice {
                    ok: false,
                    text: err,
                });
            }
        }
        cx.notify();
    }

    pub(crate) fn save_host_list(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.hosts_selected else {
            return;
        };
        let Some(path) = self.hosts_files.get(index).map(|file| file.path.clone()) else {
            return;
        };
        let content = self.hosts_editor.read(cx).value().to_string();

        match write_host_list(&path, &content) {
            Ok(()) => {
                if let Some(meta) = host_list_meta(&path) {
                    self.hosts_files[index] = meta;
                }
                let path_label = shorten(&path.to_string_lossy(), 80);
                let mirrored = mirror_host_list(&self.engine, &path, &content);
                self.hosts_notice = Some(Notice {
                    ok: mirrored.is_ok(),
                    text: match (self.language, mirrored) {
                        (Language::English, Ok(Some(_))) => format!(
                            "Saved {path_label} · restart {} to apply",
                            self.engine.service
                        ),
                        (Language::Russian, Ok(Some(_))) => format!(
                            "Сохранено: {path_label} · перезапустите {}, чтобы применить",
                            self.engine.service
                        ),
                        (Language::English, Ok(None)) => format!("Saved {path_label}"),
                        (Language::Russian, Ok(None)) => format!("Сохранено: {path_label}"),
                        (Language::English, Err(err)) => {
                            format!("Saved {path_label} · installed copy not updated: {err}")
                        }
                        (Language::Russian, Err(err)) => format!(
                            "Сохранено: {path_label} · установленная копия не обновлена: {err}"
                        ),
                    },
                });
            }
            Err(err) => {
                self.hosts_notice = Some(Notice {
                    ok: false,
                    text: err,
                });
            }
        }
        cx.notify();
    }

    pub(crate) fn reload_host_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.hosts_selected {
            self.select_host_list(index, window, cx);
        }
    }

    pub(crate) fn refresh_host_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_name = self
            .hosts_selected
            .and_then(|index| self.hosts_files.get(index))
            .map(|file| file.name.clone());

        self.hosts_files = discover_host_lists(&self.engine);
        let index = selected_name
            .and_then(|name| self.hosts_files.iter().position(|file| file.name == name))
            .or_else(|| (!self.hosts_files.is_empty()).then_some(0));

        match index {
            Some(index) => self.select_host_list(index, window, cx),
            None => {
                self.hosts_selected = None;
                self.hosts_notice = Some(Notice {
                    ok: false,
                    text: self
                        .t(
                            "No host list files found",
                            "Файлы списков хостов не найдены",
                        )
                        .to_string(),
                });
                cx.notify();
            }
        }
    }
    pub(crate) fn render_hosts(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let selected_name = self
            .hosts_selected
            .and_then(|index| self.hosts_files.get(index))
            .map(|file| file.name.clone());

        div()
            .h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .gap_4()
            .child(
                div()
                    .v_flex()
                    .w(px(230.))
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(Label::new(self.t("Files", "Файлы")).text_sm().font_medium())
                            .child(
                                Button::new("hosts-refresh")
                                    .label(self.t("Refresh", "Обновить"))
                                    .small()
                                    .ghost()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh_host_lists(window, cx)
                                    })),
                            ),
                    )
                    .child(div().v_flex().gap_1().children(
                        self.hosts_files.iter().enumerate().map(|(index, file)| {
                            let selected = self.hosts_selected == Some(index);
                            let button = Button::new(format!("host-file-{}", file.name))
                                .ghost()
                                .selected(selected)
                                .w_full()
                                .h(px(46.))
                                .px_3()
                                .child(
                                    div()
                                        .v_flex()
                                        .w_full()
                                        .items_start()
                                        .gap_1()
                                        .child(Label::new(file.name.clone()).text_sm())
                                        .child(
                                            Label::new(match self.language {
                                                Language::English => format!(
                                                    "{} lines · {} B",
                                                    file.lines, file.bytes
                                                ),
                                                Language::Russian => format!(
                                                    "строк: {} · {} Б",
                                                    file.lines, file.bytes
                                                ),
                                            })
                                            .text_xs()
                                            .text_color(muted),
                                        ),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_host_list(index, window, cx)
                                }));
                            if selected {
                                button.bg(cx.theme().primary.opacity(0.12))
                            } else {
                                button
                            }
                        }),
                    ))
                    .children(if self.hosts_files.is_empty() {
                        Some(
                            Label::new(self.t(
                                "No *.txt files in the engine list directory",
                                "В папке списков движка нет файлов *.txt",
                            ))
                            .text_xs()
                            .text_color(muted),
                        )
                    } else {
                        None
                    }),
            )
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap_3()
                    .child(
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                Label::new(selected_name.clone().unwrap_or_else(|| {
                                    self.t("No file selected", "Файл не выбран").to_string()
                                }))
                                .text_sm()
                                .font_medium(),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("hosts-reload")
                                            .label(self.t("Reload", "Перезагрузить"))
                                            .small()
                                            .ghost()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.reload_host_list(window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("hosts-save")
                                            .label(self.t("Save", "Сохранить"))
                                            .secondary()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_host_list(cx)
                                            })),
                                    ),
                            ),
                    )
                    .children(self.hosts_notice.iter().map(|notice| {
                        Label::new(notice.text.clone())
                            .text_xs()
                            .text_color(if notice.ok { muted } else { cx.theme().danger })
                    }))
                    .child(if self.hosts_selected.is_some() {
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(Textarea::new(&self.hosts_editor).h(px(430.)))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(
                                Label::new(self.t(
                                    "Select a list file on the left",
                                    "Выберите файл списка слева",
                                ))
                                .text_xs()
                                .text_color(muted),
                            )
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }
}
