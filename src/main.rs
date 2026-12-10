use std::time::Instant;

use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    ActiveTheme, Selectable, Theme, ThemeMode,
    button::{Button, ButtonGroup, ButtonVariants},
    label::Label,
};
use gpui_kit::*;
use zapret_hub_core::{
    Engine, REFRESH_INTERVAL, TRAFFIC_HISTORY_LEN, Tab, ThemePreference, TrafficPoint,
    TrafficTelemetry, ZapretStatus, format_rate, read_traffic_counters, short_version,
};

struct ZapretHub {
    status: ZapretStatus,
    traffic: TrafficTelemetry,
    engine: Engine,
    active_tab: Tab,
    theme: ThemePreference,
    _appearance: Subscription,
    _ticker: Task<()>,
}

/// Maps the user preference plus the current system appearance to a theme mode.
fn theme_mode(preference: ThemePreference, window: &Window) -> ThemeMode {
    let system_is_dark = ThemeMode::from(window.appearance()).is_dark();
    if preference.resolve(system_is_dark) {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    }
}

impl ZapretHub {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = ThemePreference::initial();
        Theme::change(theme_mode(theme, window), Some(window), cx);

        // While the preference is `System`, follow appearance changes reported
        // by the platform (on Linux they arrive asynchronously from the portal).
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            if this.theme == ThemePreference::System {
                Theme::change(theme_mode(this.theme, window), Some(window), cx);
                cx.notify();
            }
        });

        let mut traffic = TrafficTelemetry::new(TRAFFIC_HISTORY_LEN);
        for _ in 0..TRAFFIC_HISTORY_LEN {
            traffic.push(TrafficPoint::default());
        }

        let engine = Engine::discover();
        let probe_engine = engine.clone();

        // Counters at startup are the baseline for the first throughput sample.
        let mut previous = read_traffic_counters().map(|counters| (counters, Instant::now()));

        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_INTERVAL).await;
                let (status, counters) = cx
                    .background_spawn({
                        let engine = probe_engine.clone();
                        async move { (ZapretStatus::read(&engine), read_traffic_counters()) }
                    })
                    .await;
                let now = Instant::now();
                let point = match (counters, previous) {
                    (Some(current), Some((before, at))) => {
                        previous = Some((current, now));
                        Some(TrafficPoint::between(
                            before,
                            current,
                            now.duration_since(at),
                        ))
                    }
                    (Some(current), None) => {
                        previous = Some((current, now));
                        Some(TrafficPoint::default())
                    }
                    (None, _) => None,
                };

                if this
                    .update(cx, |view, cx| {
                        view.status = status;
                        if let Some(point) = point {
                            view.traffic.push(point);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        Self {
            status: ZapretStatus::read(&engine),
            traffic,
            engine,
            active_tab: Tab::default(),
            theme,
            _appearance: appearance,
            _ticker: ticker,
        }
    }

    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        cx.notify();
    }

    fn set_theme(
        &mut self,
        preference: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme = preference;
        Theme::change(theme_mode(preference, window), Some(window), cx);
        cx.notify();
    }

    /// Square status LED. The only saturated color in the chrome.
    fn dot(&self, cx: &Context<Self>) -> Div {
        div().size(px(8.)).rounded_sm().bg(if self.status.active {
            cx.theme().success
        } else {
            cx.theme().danger
        })
    }

    fn mono(&self, cx: &Context<Self>) -> SharedString {
        cx.theme().mono_font_family.clone()
    }

    fn field(&self, label: &'static str, value: &str, cx: &Context<Self>) -> Div {
        div()
            .v_flex()
            .min_w_0()
            .gap_1()
            .child(
                Label::new(label)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                Label::new(value.to_string())
                    .text_sm()
                    .font_family(self.mono(cx))
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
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
                        Label::new("DPI bypass monitor")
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
                                    .child(Label::new(tab.label()).text_sm()),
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

    fn render_traffic(&self, cx: &mut Context<Self>) -> AnyElement {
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
                                Label::new("Kernel traffic")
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
                                        Label::new("all interfaces")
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
                                        Label::new(self.status.state_label())
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                Label::new(self.status.pid_label(&self.engine.process))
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
                                Label::new(format!("Down {}", format_rate(latest.rx_per_sec)))
                                    .text_xs()
                                    .font_family(self.mono(cx)),
                            )
                            .child(
                                Label::new(format!("Up {}", format_rate(latest.tx_per_sec)))
                                    .text_xs()
                                    .font_family(self.mono(cx)),
                            ),
                    )
                    .child(
                        Label::new(format!("last {} min", window_secs / 60))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .into_any_element()
    }

    fn render_status(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .justify_between()
            .gap_4()
            .child(self.render_traffic(cx))
            .child(self.render_version_card(cx))
            .into_any_element()
    }

    /// Version and config card docked at the bottom of the Status tab.
    ///
    /// It is deliberately a separate, full-width card so strategy selection can
    /// be added here later.
    fn render_version_card(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_6()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_8()
                    .child(
                        self.field("Version", &short_version(&self.status.version), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        self.field("Config", &self.status.config, cx)
                            .flex_1()
                            .min_w_0(),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_4()
                    .child(self.field("Last check", &self.status.checked_at_label(), cx)),
            )
            .into_any_element()
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .w_full()
            .max_w(px(560.))
            .gap_4()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
            .child(Label::new("Theme").text_sm().font_medium())
            .child(
                Label::new("Choose how zapret-hub looks")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                ButtonGroup::new("theme")
                    .outline()
                    .children(ThemePreference::ALL.into_iter().map(|preference| {
                        Button::new(preference.id())
                            .label(preference.label())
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
                Label::new("System follows the desktop light or dark mode")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .into_any_element()
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap_6()
            .p_6()
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(Label::new(self.active_tab.label()).text_3xl().font_medium())
                    .child(
                        Label::new(self.active_tab.description())
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(match self.active_tab {
                Tab::Status => self.render_status(cx),
                Tab::Settings => self.render_settings(cx),
            })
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
    }
}

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(200.), px(160.)),
                size(px(1040.), px(680.)),
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("zapret-hub".into()),
                ..Default::default()
            }),
            app_id: Some("zapret-hub".into()),
            ..Default::default()
        };
        open_window(options, cx, |window, cx| {
            cx.new(|cx| ZapretHub::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}
