use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    /// Modal with the per-probe result of a single strategy check.
    pub(crate) fn render_check_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = self.check_modal.clone() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let name = self
            .strategies
            .iter()
            .find(|strategy| strategy.id == id)
            .map(|strategy| strategy.name.clone())
            .unwrap_or_else(|| id.clone());
        let probes = self.sandbox_probes.get(&id).cloned().unwrap_or_default();
        let ok = probes.iter().filter(|probe| probe.status.is_ok()).count();
        let total = probes.len();
        let state = self.sandbox_checks.get(&id);
        let running = self.sandbox_busy && matches!(state, Some(CheckUi::Running));
        let cancelled = matches!(state, Some(CheckUi::Cancelled));
        let failure = match state {
            Some(CheckUi::Failed(message)) => Some(message.clone()),
            _ => None,
        };
        let can_apply =
            !running && !cancelled && total > 0 && failure.is_none() && !self.apply_busy;
        let apply_id = id.clone();
        let cancel_running = running;
        let (status_text, status_color) = if running {
            (self.t("checking…", "проверка…").to_string(), muted)
        } else if cancelled {
            (self.t("cancelled", "отменено").to_string(), muted)
        } else if total == 0 {
            (self.no_probes_text(), cx.theme().danger)
        } else {
            (
                match self.language {
                    Language::English => format!("{ok}/{total} probes OK"),
                    Language::Russian => format!("успешно {ok}/{total}"),
                },
                if ok == total {
                    cx.theme().success
                } else {
                    cx.theme().danger
                },
            )
        };

        div()
            .id("strategy-check-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., 0.45))
            .on_click(cx.listener(|this, _, _, cx| this.close_check_modal(cx)))
            .child(
                div()
                    .id("strategy-check-modal")
                    .v_flex()
                    .w(px(560.))
                    .max_h(px(560.))
                    .gap_3()
                    .p_5()
                    .rounded_xl()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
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
                                        Label::new(match self.language {
                                            Language::English => format!("Check: {name}"),
                                            Language::Russian => format!("Проверка: {name}"),
                                        })
                                        .text_sm()
                                        .font_medium()
                                        .whitespace_nowrap()
                                        .text_ellipsis(),
                                    )
                                    .child(
                                        Label::new(status_text).text_xs().text_color(status_color),
                                    ),
                            ),
                    )
                    .children(failure.map(|message| {
                        Label::new(shorten(&message, 200))
                            .text_xs()
                            .text_color(cx.theme().danger)
                    }))
                    .child(
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .pb_1()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Label::new(self.t("Target", "Цель"))
                                        .text_xs()
                                        .text_color(muted),
                                ),
                            )
                            .child(
                                div().w(px(80.)).child(
                                    Label::new(self.t("Probe", "Проверка"))
                                        .text_xs()
                                        .text_color(muted),
                                ),
                            )
                            .child(
                                div().w(px(58.)).child(
                                    Label::new(self.t("Result", "Результат"))
                                        .text_xs()
                                        .text_color(muted),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .id("check-modal-probes")
                            .flex_1()
                            .min_h_0()
                            .max_h(px(320.))
                            .w_full()
                            .overflow_y_scrollbar()
                            .child(div().v_flex().w_full().gap_1().children(
                                probes.iter().enumerate().map(|(index, probe)| {
                                    div()
                                        .id(format!("check-probe-{index}"))
                                        .h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .h(px(21.))
                                        .child(
                                            div().flex_1().min_w_0().child(
                                                Label::new(probe.target.clone())
                                                    .text_xs()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis(),
                                            ),
                                        )
                                        .child(
                                            div().w(px(80.)).child(
                                                Label::new(probe.protocol.label())
                                                    .text_xs()
                                                    .text_color(muted),
                                            ),
                                        )
                                        .child(self.check_cell("result", Some(probe.status), cx))
                                }),
                            )),
                    )
                    .child(
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .children(self.apply_notice.iter().map(|notice| {
                                        Label::new(notice.text.clone())
                                            .text_xs()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_color(if notice.ok {
                                                muted
                                            } else {
                                                cx.theme().danger
                                            })
                                    })),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2()
                                    .children(
                                        (self.apply_busy || running)
                                            .then(|| Spinner::new().small()),
                                    )
                                    .child(
                                        Button::new("check-modal-cancel")
                                            .label(if cancel_running {
                                                self.t("Cancel check", "Отменить проверку")
                                            } else {
                                                self.t("Cancel", "Отмена")
                                            })
                                            .small()
                                            .ghost()
                                            .disabled(self.apply_busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if cancel_running {
                                                    this.cancel_sandbox(cx);
                                                }
                                                this.close_check_modal(cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("check-modal-apply")
                                            .label(if self.apply_busy {
                                                self.t("Applying…", "Применение…")
                                            } else {
                                                self.t(
                                                    "Switch to strategy",
                                                    "Переключиться на стратегию",
                                                )
                                            })
                                            .small()
                                            .primary()
                                            .loading(self.apply_busy)
                                            .disabled(!can_apply)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.apply_strategy(&apply_id, cx)
                                            })),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
