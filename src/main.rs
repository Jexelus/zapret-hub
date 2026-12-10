use gpui_kit::base::StyledExt;
use gpui_kit::component::{ActiveTheme, button::Button, label::Label};
use gpui_kit::*;
use zapret_hub_core::{REFRESH_INTERVAL, ZapretStatus};

struct ZapretHub {
    status: ZapretStatus,
    _ticker: Task<()>,
}

impl ZapretHub {
    fn new(cx: &mut Context<Self>) -> Self {
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_INTERVAL).await;
                let status = cx.background_spawn(async { ZapretStatus::read() }).await;
                if this
                    .update(cx, |view, cx| {
                        view.status = status;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        Self {
            status: ZapretStatus::read(),
            _ticker: ticker,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.status = ZapretStatus::read();
        cx.notify();
    }

    fn dot(&self) -> Div {
        div()
            .size(px(10.))
            .rounded_full()
            .bg(if self.status.active {
                rgb(0x23a55a)
            } else {
                rgb(0xda3b3b)
            })
    }
}

impl Render for ZapretHub {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.status.active;
        let state_label = self.status.state_label();
        let state_color = if active { rgb(0x23a55a) } else { rgb(0xda3b3b) };

        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .p_6()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(Label::new("zapret-hub").text_xl().font_bold())
                    .child(
                        Label::new("DPI bypass control · nfqws2 + nftables")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_4()
                    .p_6()
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .p_4()
                            .rounded_lg()
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().muted)
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_3()
                                    .child(self.dot())
                                    .child(Label::new("zapret2").font_semibold())
                                    .child(
                                        Label::new(state_label).text_sm().text_color(state_color),
                                    ),
                            )
                            .child(
                                Label::new(self.status.pid_label())
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                Label::new(self.status.version.clone())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(
                                Label::new("Config")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                Label::new(self.status.config.clone())
                                    .text_sm()
                                    .font_family("monospace"),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                Label::new(format!("checked {}", self.status.checked_at))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                Button::new("refresh")
                                    .label("Refresh")
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    ),
            )
    }
}

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(200.), px(160.)),
                size(px(520.), px(470.)),
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("zapret-hub".into()),
                ..Default::default()
            }),
            app_id: Some("zapret-hub".into()),
            ..Default::default()
        };
        open_window(options, cx, |_, cx| cx.new(ZapretHub::new)).detach_and_log_err(cx);
    });
}
