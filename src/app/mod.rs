//! The GPUI application shell: state, tab layout and event wiring.
//!
//! The old single-file UI is split by feature:
//!
//! - `engine` — engine dashboard, traffic, service controls and target checks;
//! - `strategies` — presets, isolated checks and the apply flow;
//! - `hosts` — the host list editor;
//! - `telegram` — the bundled MTProto proxy tab;
//! - `settings` — appearance and window preferences;
//! - `shell` — sidebar, page heading and the root `Render` implementation;
//! - `tray_actions` — applying tray menu actions;
//! - `tasks` — blocking work moved off the UI thread;
//! - `hypr` — Hyprland window show/hide helpers;
//! - `model` — small shared UI models.

mod check_modal;
mod engine;
mod hosts;
mod hypr;
mod model;
mod prelude;
mod settings;
mod shell;
mod strategies;
mod tasks;
mod telegram;
mod tray_actions;
#[cfg(windows)]
mod win;

use crate::app::prelude::*;

pub(crate) use hypr::*;
pub(crate) use model::*;
pub(crate) use settings::theme_mode;
pub(crate) use tasks::*;
pub(crate) use telegram::kill_tg_child;
#[cfg(windows)]
pub(crate) use win::{ChildJob, assign_child_to_job, create_child_job, hide_window, show_window};

/// The whole application state and the widgets that render it.
pub(crate) struct ZapretHub {
    pub(crate) status: ZapretStatus,
    pub(crate) traffic: TrafficTelemetry,
    pub(crate) engine: Engine,
    pub(crate) active_tab: Tab,
    pub(crate) theme: ThemePreference,
    pub(crate) language: Language,
    pub(crate) strategies: Vec<Strategy>,
    pub(crate) bundled_strategies: Vec<Strategy>,
    pub(crate) selected_strategy: Option<String>,
    pub(crate) repo_url: Entity<InputState>,
    pub(crate) engine_path: Option<PathBuf>,
    pub(crate) strategies_path: Option<PathBuf>,
    pub(crate) log_dir: Option<PathBuf>,
    pub(crate) engine_path_input: Entity<InputState>,
    pub(crate) strategies_path_input: Entity<InputState>,
    pub(crate) log_dir_input: Entity<InputState>,
    pub(crate) service_busy: bool,
    pub(crate) service_notice: Option<Notice>,
    pub(crate) install_state: SystemInstall,
    pub(crate) install_busy: bool,
    pub(crate) install_notice: Option<Notice>,
    pub(crate) engine_download_busy: bool,
    pub(crate) engine_download_notice: Option<Notice>,
    pub(crate) strategy_busy: bool,
    pub(crate) strategy_notice: Option<Notice>,
    pub(crate) check_targets: Vec<CheckTarget>,
    pub(crate) check_rows: Vec<TargetRow>,
    pub(crate) check_busy: bool,
    pub(crate) check_notice: Option<Notice>,
    pub(crate) sandbox_checks: HashMap<String, CheckUi>,
    pub(crate) sandbox_probes: HashMap<String, Vec<SandboxProbe>>,
    pub(crate) sandbox_busy: bool,
    pub(crate) sandbox_cancel: CancelToken,
    pub(crate) sandbox_generation: u64,
    pub(crate) sandbox_notice: Option<Notice>,
    pub(crate) check_modal: Option<String>,
    pub(crate) apply_busy: bool,
    pub(crate) apply_target: Option<String>,
    pub(crate) apply_notice: Option<Notice>,
    pub(crate) active_strategy: Option<ActiveStrategy>,
    pub(crate) hosts_files: Vec<HostList>,
    pub(crate) hosts_selected: Option<usize>,
    pub(crate) hosts_editor: Entity<TextareaState>,
    pub(crate) hosts_notice: Option<Notice>,
    pub(crate) tg_config: TgProxyConfig,
    pub(crate) tg_config_path: Option<PathBuf>,
    pub(crate) tg_bundle: PathBuf,
    pub(crate) tg_venv: Option<PathBuf>,
    pub(crate) tg_host: Entity<InputState>,
    pub(crate) tg_port: Entity<InputState>,
    pub(crate) tg_secret: Entity<InputState>,
    pub(crate) tg_tls: Entity<InputState>,
    pub(crate) tg_child: Option<Child>,
    /// Windows job object that kills the proxy when the app exits.
    #[cfg(windows)]
    pub(crate) tg_job: Option<ChildJob>,
    pub(crate) tg_external_pid: Option<u32>,
    pub(crate) tg_log: Arc<Mutex<LogBuffer>>,
    pub(crate) tg_setup_busy: bool,
    pub(crate) tg_notice: Option<Notice>,
    pub(crate) close_to_tray: bool,
    pub(crate) autostart: bool,
    pub(crate) tg_autostart: bool,
    pub(crate) settings_category: SettingsCategory,
    pub(crate) settings_notice: Option<Notice>,
    pub(crate) settings_path: Option<PathBuf>,
    pub(crate) close_to_tray_flag: Arc<AtomicBool>,
    pub(crate) tray_available: Arc<AtomicBool>,
    pub(crate) tray_state: Arc<Mutex<TrayState>>,
    pub(crate) tray_updates: async_channel::Sender<()>,
    pub(crate) hidden_workspace: Arc<Mutex<Option<String>>>,
    pub(crate) watchdog: Watchdog,
    pub(crate) connection_watch: ConnectionWatch,
    pub(crate) window_handle: AnyWindowHandle,
    pub(crate) _repo_events: Subscription,
    pub(crate) _appearance: Subscription,
    pub(crate) _window_events: Subscription,
    pub(crate) _ticker: Task<()>,
}

impl ZapretHub {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        tray_actions: async_channel::Receiver<TrayAction>,
        tray_state: Arc<Mutex<TrayState>>,
        tray_available: Arc<AtomicBool>,
        tray_updates: async_channel::Sender<()>,
        watchdog: Watchdog,
    ) -> Self {
        let theme = ThemePreference::initial();
        Theme::change(theme_mode(theme, window), Some(window), cx);

        let settings_path = settings_path();
        let settings = settings_path
            .as_deref()
            .map(read_settings)
            .unwrap_or_default();
        let autostart = autostart_enabled();
        let close_to_tray_flag = Arc::new(AtomicBool::new(settings.close_to_tray));
        let hidden_workspace = Arc::new(Mutex::new(None));
        let close_to_tray_for_window = close_to_tray_flag.clone();
        let tray_available_for_window = tray_available.clone();
        #[cfg(not(windows))]
        let hidden_workspace_for_window = hidden_workspace.clone();
        window.on_window_should_close(cx, move |window, _app| {
            let trap = close_to_tray_for_window.load(Ordering::Relaxed)
                && tray_available_for_window.load(Ordering::Relaxed);
            if trap {
                #[cfg(windows)]
                hide_window(window);
                #[cfg(not(windows))]
                if hyprland_session() {
                    hide_window_to_hyprland_tray(hidden_workspace_for_window.clone());
                } else {
                    window.minimize_window();
                }
                false
            } else {
                true
            }
        });
        let window_events = cx.on_window_closed(|cx, _| cx.quit());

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

        let engine_path = settings.engine_path.as_deref().map(expand_user_path);
        let strategies_path = settings.strategies_path.as_deref().map(expand_user_path);
        let log_dir = settings.log_dir.as_deref().map(expand_user_path);
        watchdog.set_path(watchdog_log_path_for(log_dir.as_deref()));

        let engine = Engine::discover_with(engine_path.as_deref());
        let bundled_strategies = load_strategies(&engine.strategy_dir());
        let cached_repo = strategy_repo_dir(&strategy_cache_root(), DEFAULT_STRATEGY_REPO);
        let repository_strategies = load_strategies(&strategy_repo_search_dir(&cached_repo));
        let custom_strategies = strategies_path
            .as_deref()
            .map(load_custom_strategies)
            .unwrap_or_default();
        let strategies = merge_custom_strategies(
            engine.platform,
            custom_strategies,
            bundled_strategies.clone(),
            repository_strategies,
        );
        let active_strategy = read_active_strategy(&engine, &strategies);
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

        let hosts_files = discover_host_lists(&engine);
        let hosts_editor = cx.new(|cx| TextareaState::new(window, cx));
        let hosts_selected = if hosts_files.is_empty() {
            None
        } else {
            Some(0)
        };
        if let Some(first) = hosts_files.first()
            && let Ok(content) = read_host_list(&first.path)
        {
            hosts_editor.update(cx, |state, cx| state.set_value(content, window, cx));
        }

        let tg_config_path = tg_proxy_config_path();
        let tg_config = match tg_config_path.as_deref() {
            Some(path) => load_tg_proxy_config(path),
            None => TgProxyConfig {
                secret: random_secret(),
                ..Default::default()
            },
        };
        let tg_bundle = tg_proxy_bundle(&engine);
        let tg_venv = tg_proxy_venv();
        let tg_external_pid = find_tg_proxy(&tg_config);
        let install_state = system_install_state(&engine);
        let tg_host =
            cx.new(|cx| InputState::new(window, cx).default_value(tg_config.host.clone()));
        let tg_port =
            cx.new(|cx| InputState::new(window, cx).default_value(tg_config.port.to_string()));
        let tg_secret =
            cx.new(|cx| InputState::new(window, cx).default_value(tg_config.secret.clone()));
        let tg_tls = cx
            .new(|cx| InputState::new(window, cx).default_value(tg_config.fake_tls_domain.clone()));
        let tg_log = Arc::new(Mutex::new(LogBuffer::new(400)));

        let repo_url =
            cx.new(|cx| InputState::new(window, cx).default_value(DEFAULT_STRATEGY_REPO));
        let engine_path_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                engine_path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        });
        let strategies_path_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                strategies_path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        });
        let log_dir_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                log_dir
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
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
                let engine = match this.update(cx, |view, _| view.engine.clone()) {
                    Ok(engine) => engine,
                    Err(_) => break,
                };
                let (status, counters) = cx
                    .background_spawn(async move {
                        (ZapretStatus::read(&engine), read_traffic_counters())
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
                        let active = status.active;
                        let service = view.engine.service.clone();
                        view.connection_watch
                            .observe_service(&view.watchdog, active, &service);
                        view.status = status;
                        view.active_strategy = read_active_strategy(&view.engine, &view.strategies);
                        if let Some(point) = point {
                            view.traffic.push(point);
                        }
                        if !view.install_busy {
                            view.install_state = system_install_state(&view.engine);
                        }
                        view.refresh_tg_status();
                        view.sync_tray();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let view = Self {
            status: ZapretStatus::read(&engine),
            traffic,
            engine,
            active_tab: Tab::default(),
            theme,
            strategies,
            bundled_strategies,
            selected_strategy: None,
            repo_url,
            engine_path,
            strategies_path,
            log_dir,
            engine_path_input,
            strategies_path_input,
            log_dir_input,
            service_busy: false,
            service_notice: None,
            install_state,
            install_busy: false,
            install_notice: None,
            engine_download_busy: false,
            engine_download_notice: None,
            strategy_busy: false,
            strategy_notice: None,
            check_targets,
            check_rows,
            check_busy: false,
            check_notice: None,
            sandbox_checks: HashMap::new(),
            sandbox_probes: HashMap::new(),
            sandbox_busy: false,
            sandbox_cancel: CancelToken::new(),
            sandbox_generation: 0,
            sandbox_notice: None,
            check_modal: None,
            apply_busy: false,
            apply_target: None,
            apply_notice: None,
            active_strategy,
            hosts_files,
            hosts_selected,
            hosts_editor,
            hosts_notice: None,
            tg_config,
            tg_config_path,
            tg_bundle,
            tg_venv,
            tg_host,
            tg_port,
            tg_secret,
            tg_tls,
            tg_child: None,
            #[cfg(windows)]
            tg_job: None,
            tg_external_pid,
            tg_log,
            tg_setup_busy: false,
            tg_notice: tg_external_pid.map(|pid| Notice {
                ok: true,
                text: match settings.language {
                    Language::English => format!("Attached to the running proxy (pid {pid})"),
                    Language::Russian => {
                        format!("Подключено к запущенному прокси (pid {pid})")
                    }
                },
            }),
            language: settings.language,
            close_to_tray: settings.close_to_tray,
            autostart,
            tg_autostart: settings.tg_autostart,
            settings_category: SettingsCategory::default(),
            settings_notice: None,
            settings_path,
            close_to_tray_flag,
            tray_available,
            tray_state,
            tray_updates,
            hidden_workspace,
            watchdog,
            connection_watch: ConnectionWatch::new(),
            window_handle: window.window_handle(),
            _repo_events: repo_events,
            _appearance: appearance,
            _window_events: window_events,
            _ticker: ticker,
        };

        cx.spawn(async move |this, cx| {
            while let Ok(action) = tray_actions.recv().await {
                if this
                    .update(cx, |view, cx| view.handle_tray_action(action, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        if view.tg_autostart && view.autostart {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |view, cx| view.start_tg_proxy(cx));
            })
            .detach();
        }

        view.sync_tray();
        view
    }
}
