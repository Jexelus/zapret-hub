use std::time::Instant;

use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    ActiveTheme, Selectable, Theme, ThemeMode,
    button::{Button, ButtonGroup, ButtonVariants},
    input::{Input, InputEvent, InputState},
    label::Label,
    scroll::ScrollableElement,
};
use gpui_kit::*;
use zapret_hub_core::{
    CHECK_TIMEOUT_SECS, CheckProtocol, CheckStatus, CheckTarget, Engine, PingStatus,
    REFRESH_INTERVAL, ServiceAction, Strategy, SystemCommands, TRAFFIC_HISTORY_LEN, Tab,
    ThemePreference, TrafficPoint, TrafficTelemetry, ZapretStatus, control_service,
    fetch_strategy_repo, format_rate, load_strategies, merge_strategies, parse_check_targets,
    probe_ping, probe_target, read_traffic_counters, short_version, strategy_cache_root,
    strategy_repo_dir, strategy_repo_search_dir,
};

/// A one-line success or failure message shown under a control group.
struct Notice {
    ok: bool,
    text: String,
}

/// One row of the target-check table.
struct TargetRow {
    name: String,
    http: Option<CheckStatus>,
    tls12: Option<CheckStatus>,
    tls13: Option<CheckStatus>,
    ping: Option<PingStatus>,
}

/// Used when the engine bundle has no `check/targets.txt`.
const FALLBACK_TARGETS: &str = "\
Discord = \"https://discord.com\"\n\
YouTube = \"https://www.youtube.com\"\n\
Google = \"https://www.google.com\"\n\
CloudflareDNS = \"PING:1.1.1.1\"\n";

fn load_check_targets(engine: &Engine) -> Vec<CheckTarget> {
    std::fs::read_to_string(engine.check_dir().join("targets.txt"))
        .ok()
        .map(|text| parse_check_targets(&text))
        .filter(|targets| !targets.is_empty())
        .unwrap_or_else(|| parse_check_targets(FALLBACK_TARGETS))
}

fn run_target(target: &CheckTarget) -> TargetRow {
    let runner = SystemCommands;
    let status = |protocol| {
        probe_target(&runner, target, protocol, CHECK_TIMEOUT_SECS).map(|probe| probe.status)
    };

    TargetRow {
        name: target.name.clone(),
        http: status(CheckProtocol::Http11),
        tls12: status(CheckProtocol::Tls12),
        tls13: status(CheckProtocol::Tls13),
        ping: target.ping.as_deref().map(|host| probe_ping(&runner, host)),
    }
}

struct ZapretHub {
    status: ZapretStatus,
    traffic: TrafficTelemetry,
    engine: Engine,
    active_tab: Tab,
    theme: ThemePreference,
    strategies: Vec<Strategy>,
    bundled_strategies: Vec<Strategy>,
    selected_strategy: Option<String>,
    repo_url: Entity<InputState>,
    service_busy: bool,
    service_notice: Option<Notice>,
    strategy_busy: bool,
    strategy_notice: Option<Notice>,
    check_targets: Vec<CheckTarget>,
    check_rows: Vec<TargetRow>,
    check_busy: bool,
    check_notice: Option<Notice>,
    _repo_events: Subscription,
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
        let bundled_strategies = load_strategies(&engine.strategy_dir());
        let strategies = bundled_strategies.clone();
        let check_targets = load_check_targets(&engine);
        let check_rows = check_targets
            .iter()
            .map(|target| TargetRow {
                name: target.name.clone(),
                http: None,
                tls12: None,
                tls13: None,
                ping: None,
            })
            .collect();
        let probe_engine = engine.clone();

        let repo_url = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://github.com/user/zapret-strategies.git")
        });
        let repo_events = cx.subscribe(&repo_url, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.load_strategies_from_repo(cx);
            }
        });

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
            strategies,
            bundled_strategies,
            selected_strategy: None,
            repo_url,
            service_busy: false,
            service_notice: None,
            strategy_busy: false,
            strategy_notice: None,
            check_targets,
            check_rows,
            check_busy: false,
            check_notice: None,
            _repo_events: repo_events,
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

    /// Runs `systemctl <action>` on the engine unit without blocking the UI.
    fn run_service_action(&mut self, action: ServiceAction, cx: &mut Context<Self>) {
        if self.service_busy {
            return;
        }
        self.service_busy = true;
        self.service_notice = Some(Notice {
            ok: true,
            text: format!("{} {}…", action.label(), self.engine.service),
        });
        cx.notify();

        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { control_service(&SystemCommands, &engine, action) })
                .await;
            this.update(cx, |view, cx| {
                view.service_busy = false;
                view.service_notice = Some(Notice {
                    ok: outcome.success,
                    text: outcome.summary(),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Clones or updates a strategy repository and merges its presets in.
    fn load_strategies_from_repo(&mut self, cx: &mut Context<Self>) {
        if self.strategy_busy {
            return;
        }

        let url = self.repo_url.read(cx).value().to_string();
        if url.trim().is_empty() {
            self.strategy_notice = Some(Notice {
                ok: false,
                text: "Enter a git repository URL".to_string(),
            });
            cx.notify();
            return;
        }

        self.strategy_busy = true;
        self.strategy_notice = Some(Notice {
            ok: true,
            text: "Fetching strategies…".to_string(),
        });
        cx.notify();

        let dest = strategy_repo_dir(&strategy_cache_root(), &url);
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
                        view.strategies = merge_strategies(remote, view.bundled_strategies.clone());
                        view.strategy_notice = Some(Notice {
                            ok: true,
                            text: format!("Loaded {count} strategies from the repository"),
                        });
                    }
                    Err(err) => {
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

    fn select_strategy(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected_strategy = Some(id.to_string());
        cx.notify();
    }

    /// Runs HTTP, TLS and ping probes against the currently active engine.
    fn run_check(&mut self, cx: &mut Context<Self>) {
        if self.check_busy {
            return;
        }
        self.check_busy = true;
        self.check_notice = Some(Notice {
            ok: true,
            text: "Running target checks…".to_string(),
        });
        cx.notify();

        let targets = self.check_targets.clone();
        cx.spawn(async move |this, cx| {
            let mut tasks = Vec::with_capacity(targets.len());
            for target in targets {
                tasks.push(cx.background_spawn(async move { run_target(&target) }));
            }

            let mut rows = Vec::with_capacity(tasks.len());
            for task in tasks {
                rows.push(task.await);
            }

            this.update(cx, |view, cx| {
                view.check_busy = false;
                view.check_rows = rows;
                view.check_notice = Some(Notice {
                    ok: true,
                    text: "Target checks complete".to_string(),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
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
            .w_full()
            .flex_shrink_0()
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

    /// Engine settings: traffic, systemd controls and the loaded engine card.
    fn render_engine(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .v_flex()
                        .size_full()
                        .gap_4()
                        .child(self.render_traffic(cx))
                        .child(self.render_service_card(cx))
                        .overflow_y_scrollbar(),
                ),
            )
            .child(self.render_version_card(cx))
            .into_any_element()
    }

    /// Strategy presets, the git loader and the active-engine target checks.
    fn render_strategies(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .gap_4()
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_strategies_card(cx)),
            )
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_check_card(cx)),
            )
            .into_any_element()
    }

    /// Turns the engine's systemd unit on, off or around.
    fn render_service_card(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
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
                            .child(self.dot(cx))
                            .child(
                                Label::new(format!("{} service", self.engine.name))
                                    .text_sm()
                                    .font_medium(),
                            )
                            .child(
                                Label::new(self.status.pid_label(&self.engine.process))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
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
                            .children(ServiceAction::ALL.into_iter().map(|action| {
                                let button = Button::new(action.id())
                                    .label(action.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.run_service_action(action, cx)
                                    }));
                                match action {
                                    ServiceAction::Start => button.primary(),
                                    ServiceAction::Stop => button.danger(),
                                    ServiceAction::Restart => button.secondary(),
                                }
                            })),
                    ),
            )
            .children(self.service_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok {
                        cx.theme().muted_foreground
                    } else {
                        cx.theme().danger
                    })
            }))
            .into_any_element()
    }

    /// Bundled strategy presets plus a git repository loader.
    fn render_strategies_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.mono(cx);
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let count = self.strategies.len();

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(Label::new("Strategies").text_sm().font_medium())
                    .child(
                        Label::new(format!("{count} available"))
                            .text_xs()
                            .text_color(muted),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        Label::new("Load a set from a git repository")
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
                                    .label("Load")
                                    .secondary()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.load_strategies_from_repo(cx)
                                    })),
                            ),
                    ),
            )
            .children(self.strategy_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .children(self.strategies.iter().map(|strategy| {
                        let selected =
                            self.selected_strategy.as_deref() == Some(strategy.id.as_str());
                        let id = strategy.id.clone();
                        let button = Button::new(format!("strategy-{}", strategy.id))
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
                                    .child(Label::new(strategy.name.clone()).text_sm())
                                    .child(
                                        Label::new(strategy.args_preview(140))
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(muted)
                                            .whitespace_nowrap()
                                            .text_ellipsis(),
                                    ),
                            )
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.select_strategy(&id, cx)),
                            );
                        if selected {
                            button.bg(cx.theme().primary.opacity(0.12))
                        } else {
                            button
                        }
                    })),
            )
            .child(
                div().v_flex().children(
                    self.selected_strategy
                        .as_ref()
                        .and_then(|id| self.strategies.iter().find(|strategy| &strategy.id == id))
                        .map(|strategy| {
                            div()
                                .v_flex()
                                .gap_1()
                                .p_3()
                                .rounded_lg()
                                .border_1()
                                .border_color(border)
                                .bg(cx.theme().background)
                                .child(
                                    Label::new(strategy.name.clone())
                                        .text_xs()
                                        .font_medium()
                                        .text_color(muted),
                                )
                                .child(
                                    Label::new(strategy.expand_args(&self.engine))
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(cx.theme().foreground),
                                )
                                .into_any_element()
                        }),
                ),
            )
            .into_any_element()
    }

    /// Target checks against the currently running engine.
    fn render_check_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let count = self.check_rows.len();

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_4()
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
                            .child(Label::new("Target checks").text_sm().font_medium())
                            .child(
                                Label::new("HTTP, TLS and ping probes against the active engine")
                                    .text_xs()
                                    .text_color(muted),
                            ),
                    )
                    .child(
                        Button::new("run-target-check")
                            .label("Run check")
                            .secondary()
                            .on_click(cx.listener(|this, _, _, cx| this.run_check(cx))),
                    ),
            )
            .children(self.check_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .child(
                Label::new(format!(
                    "{count} targets · checks the strategy that the service is running now"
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
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .pb_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Label::new("Target").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .child(Label::new("HTTP").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .child(Label::new("TLS1.2").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .child(Label::new("TLS1.3").text_xs().text_color(muted)),
                    )
                    .child(
                        div()
                            .w(px(70.))
                            .child(Label::new("Ping").text_xs().text_color(muted)),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .children(self.check_rows.iter().map(|row| {
                        div()
                            .h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .h(px(21.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Label::new(row.name.clone()).text_xs()),
                            )
                            .child(self.check_cell(row.http, cx))
                            .child(self.check_cell(row.tls12, cx))
                            .child(self.check_cell(row.tls13, cx))
                            .child(self.ping_cell(row.ping, cx))
                    })),
            )
            .into_any_element()
    }

    fn check_cell(&self, status: Option<CheckStatus>, cx: &Context<Self>) -> Div {
        let (text, color) = match status {
            Some(CheckStatus::Ok) => ("OK", cx.theme().success),
            Some(CheckStatus::Ssl) => ("SSL", cx.theme().danger),
            Some(CheckStatus::Unsupported) => ("UNSUP", cx.theme().muted_foreground),
            Some(CheckStatus::Error) => ("ERROR", cx.theme().danger),
            None => ("—", cx.theme().muted_foreground),
        };

        div()
            .w(px(58.))
            .child(Label::new(text).text_xs().text_color(color))
    }

    fn ping_cell(&self, ping: Option<PingStatus>, cx: &Context<Self>) -> Div {
        let (text, color) = match ping {
            Some(status @ PingStatus::Replied(_)) => (status.label(), cx.theme().muted_foreground),
            Some(PingStatus::Timeout) => ("timeout".to_string(), cx.theme().danger),
            None => ("—".to_string(), cx.theme().muted_foreground),
        };

        div()
            .w(px(70.))
            .child(Label::new(text).text_xs().text_color(color))
    }

    /// Version and config card docked at the bottom of the Engine settings tab.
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
                    .child(Label::new(self.active_tab.label()).text_3xl().font_medium())
                    .child(
                        Label::new(self.active_tab.description())
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(match self.active_tab {
                Tab::Engine => self.render_engine(cx),
                Tab::Strategies => self.render_strategies(cx),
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
