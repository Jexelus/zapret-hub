use crate::app::prelude::*;
use crate::app::*;

impl ZapretHub {
    /// Picks the English or Russian variant of a static UI message.
    pub(crate) fn t(&self, english: &'static str, russian: &'static str) -> &'static str {
        self.language.pick(english, russian)
    }

    pub(crate) fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        if tab == Tab::Telegram {
            self.refresh_tg_status();
        }
        cx.notify();
    }

    pub(crate) fn dot(&self, cx: &Context<Self>) -> Div {
        div().size(px(8.)).rounded_sm().bg(if self.status.active {
            cx.theme().success
        } else {
            cx.theme().danger
        })
    }

    pub(crate) fn mono(&self, cx: &Context<Self>) -> SharedString {
        cx.theme().mono_font_family.clone()
    }

    pub(crate) fn active_strategy_label(&self) -> String {
        self.active_strategy
            .as_ref()
            .map(|active| active.label(self.language))
            .unwrap_or_else(|| self.t("unknown", "неизвестно").to_string())
    }

    pub(crate) fn field(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        value: &str,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .v_flex()
            .min_w_0()
            .gap_1()
            .child(
                Label::new(label)
                    .id(format!("field-{id}-label"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                Label::new(value.to_string())
                    .id(format!("field-{id}-value"))
                    .text_sm()
                    .font_family(self.mono(cx))
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
    }
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .h_full()
            .w(px(240.))
            .flex_shrink_0()
            .gap_6()
            .p_4()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .px_3()
                    .child(Label::new("zapret-hub").text_base().font_semibold())
                    .child(
                        Label::new(self.t("DPI bypass monitor", "Монитор обхода DPI"))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .children(Tab::ALL.into_iter().map(|tab| {
                        let selected = self.active_tab == tab;
                        let button = Button::new(tab.id())
                            .ghost()
                            .selected(selected)
                            .h(px(36.))
                            .w_full()
                            .px_3()
                            .child(
                                div()
                                    .h_flex()
                                    .w_full()
                                    .items_center()
                                    .child(Label::new(tab.label(self.language)).text_sm()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)));
                        if selected {
                            button
                                .bg(cx.theme().sidebar_accent)
                                .text_color(cx.theme().sidebar_accent_foreground)
                        } else {
                            button
                        }
                    })),
            )
            .into_any_element()
    }
    pub(crate) fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .h_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap_6()
            .p_6()
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Label::new(self.active_tab.label(self.language))
                            .text_3xl()
                            .font_medium(),
                    )
                    .child(
                        Label::new(self.active_tab.description(self.language))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(match self.active_tab {
                Tab::Engine => self.render_engine(cx),
                Tab::Strategies => self.render_strategies(cx),
                Tab::Hosts => self.render_hosts(cx),
                Tab::Telegram => self.render_telegram(cx),
                Tab::Settings => self.render_settings(cx),
            })
            .child(self.render_build_footer(cx))
            .into_any_element()
    }

    /// Application version and build hash in the bottom-right corner.
    pub(crate) fn render_build_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let build = option_env!("ZAPRET_HUB_BUILD").unwrap_or("dev");
        div()
            .h_flex()
            .w_full()
            .flex_shrink_0()
            .justify_end()
            .child(
                Label::new(app_build_label(env!("CARGO_PKG_VERSION"), build))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .font_family(self.mono(cx)),
            )
            .into_any_element()
    }
}

impl Render for ZapretHub {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_sidebar(cx))
            .child(self.render_content(cx))
            .child(self.render_check_modal(cx))
    }
}

impl Drop for ZapretHub {
    fn drop(&mut self) {
        if let Some(mut child) = self.tg_child.take() {
            kill_tg_child(&mut child);
        }
    }
}
