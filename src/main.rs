use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

mod tray;

use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    ActiveTheme, Disableable, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonGroup, ButtonVariants},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    label::Label,
    scroll::ScrollableElement,
    spinner::Spinner,
    switch::Switch,
};
use gpui_kit::*;
use zapret_hub_core::{
    ActiveStrategy, AppSettings, CHECK_TIMEOUT_SECS, CheckProtocol, CheckStatus, CheckTarget,
    CommandRunner, Engine, HostList, InstanceAcquire, InstanceListener, LogBuffer, PingStatus,
    REFRESH_INTERVAL, SandboxLine, SandboxProbe, ServiceAction, Strategy, SystemCommands,
    TRAFFIC_HISTORY_LEN, Tab, TgProxyConfig, ThemePreference, TrafficPoint, TrafficTelemetry,
    TrayAction, TrayState, TrayStrategy, ZapretStatus, control_service_privileged,
    copy_engine_runtime, discover_host_lists, engine_at_root, fetch_strategy_repo, format_rate,
    host_list_meta, load_strategies, load_tg_proxy_config, merge_strategies, mirror_host_list,
    parse_apply_output, parse_check_targets, parse_hypr_workspace_name, parse_sandbox_output,
    prepare_sandbox, probe_ping, probe_target, random_secret, read_active_strategy, read_host_list,
    read_settings, read_traffic_counters, settings_path, short_version, strategy_cache_root,
    strategy_install_root, strategy_repo_dir, strategy_repo_search_dir, system_binary_dir,
    tg_proxy_args, tg_proxy_bundle, tg_proxy_config_path, tg_proxy_link, tg_proxy_python,
    tg_proxy_ready, tg_proxy_setup_commands, tg_proxy_venv, write_host_list, write_settings,
    write_strategy_args, write_tg_proxy_config,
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

/// Per-strategy isolated check state shown on the card.
#[derive(Clone)]
enum CheckUi {
    Running,
    Done { ok: usize, total: usize },
    Failed(String),
}

fn shorten(text: &str, max: usize) -> String {
    let mut result: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        result.push('…');
    }
    result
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

/// Prepares the sandbox and runs `check/run-strategy.sh` with root.
fn run_sandbox_blocking(
    engine: Engine,
    strategies: Vec<Strategy>,
    targets: Vec<CheckTarget>,
) -> Result<Vec<SandboxLine>, String> {
    let script = engine.check_dir().join("run-strategy.sh");
    if !script.is_file() {
        return Err(format!("check script not found: {}", script.display()));
    }

    let dir = std::env::temp_dir().join(format!(
        "zapret-hub-check-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));

    let inputs = match prepare_sandbox(&engine, &strategies, &targets, &dir) {
        Ok(inputs) => inputs,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(err);
        }
    };

    let script_arg = script.to_string_lossy().into_owned();
    let workdir = inputs.dir.to_string_lossy().into_owned();
    let binary = inputs.engine.binary.to_string_lossy().into_owned();
    let timeout = CHECK_TIMEOUT_SECS.to_string();
    let base = vec![
        "sh",
        script_arg.as_str(),
        workdir.as_str(),
        binary.as_str(),
        timeout.as_str(),
    ];

    let mut sudo_args = vec!["-n"];
    sudo_args.extend(base.iter().copied());
    let mut outcome = SystemCommands.run("sudo", &sudo_args);
    if !outcome.success {
        outcome = SystemCommands.run("pkexec", &base);
    }
    let _ = std::fs::remove_dir_all(&dir);

    if outcome.success {
        Ok(parse_sandbox_output(&outcome.stdout))
    } else {
        Err(last_line(&outcome.stderr)
            .or_else(|| last_line(&outcome.stdout))
            .unwrap_or_else(|| "isolated check failed".to_string()))
    }
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Whether the app is running under Hyprland.
fn hyprland_session() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn hyprctl_dispatch(expression: &str) {
    let _ = std::process::Command::new("hyprctl")
        .args(["dispatch", expression])
        .output();
}

/// Hides the window in a dedicated special workspace.
///
/// `xdg_toplevel.set_minimized` is ignored for tiled windows on Hyprland, so
/// the close-to-tray path moves the window away instead.
fn hide_window_to_hyprland_tray(hidden: Arc<Mutex<Option<String>>>) {
    if !hyprland_session() {
        return;
    }
    std::thread::spawn(move || {
        let workspace = std::process::Command::new("hyprctl")
            .args(["-j", "activeworkspace"])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| parse_hypr_workspace_name(&text));
        if let Some(workspace) = workspace
            && !workspace.starts_with("special:")
            && let Ok(mut hidden) = hidden.lock()
        {
            *hidden = Some(workspace);
        }
        hyprctl_dispatch(
            "hl.dsp.window.move({ workspace = \"special:zapret-hub\", silent = true, window = \"class:zapret-hub\" })",
        );
        hyprctl_dispatch("hl.dsp.focus({ last = true })");
    });
}

/// Brings the window back to its workspace and focuses it.
fn show_window_from_hyprland_tray(hidden: Arc<Mutex<Option<String>>>) {
    if !hyprland_session() {
        return;
    }
    std::thread::spawn(move || {
        let stored = hidden.lock().ok().and_then(|mut hidden| hidden.take());
        let workspace = stored.or_else(|| {
            std::process::Command::new("hyprctl")
                .args(["-j", "activeworkspace"])
                .output()
                .ok()
                .and_then(|out| String::from_utf8(out.stdout).ok())
                .and_then(|text| parse_hypr_workspace_name(&text))
                .filter(|workspace| !workspace.starts_with("special:"))
        });
        if let Some(workspace) = workspace {
            let expression = format!(
                "hl.dsp.window.move({{ workspace = \"{}\", window = \"class:zapret-hub\" }})",
                workspace.replace('"', "")
            );
            hyprctl_dispatch(&expression);
        }
        hyprctl_dispatch("hl.dsp.focus({ window = \"class:zapret-hub\" })");
    });
}

/// Copies the runtime, validates and installs one strategy, then restarts the service.
fn apply_strategy_blocking(engine: Engine, strategy: Strategy) -> Result<String, String> {
    let script = engine.check_dir().join("apply-strategy.sh");
    if !script.is_file() {
        return Err(format!("apply script not found: {}", script.display()));
    }

    let install_root = strategy_install_root(&engine);
    let system_bin_dir = system_binary_dir(&engine);

    let dir = std::env::temp_dir().join(format!(
        "zapret-hub-apply-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));

    let result = (|| {
        let sandbox = copy_engine_runtime(&engine, &dir.join("engine"))?;
        let installed = engine_at_root(&engine, &install_root);
        write_strategy_args(&dir, &strategy, &installed)?;

        let script_arg = script.to_string_lossy().into_owned();
        let workdir = dir.to_string_lossy().into_owned();
        let sandbox_arg = sandbox.root.to_string_lossy().into_owned();
        let install_arg = install_root.to_string_lossy().into_owned();
        let config_arg = engine.config.to_string_lossy().into_owned();
        let service_arg = engine.service.clone();
        let bin_arg = system_bin_dir.to_string_lossy().into_owned();
        let process_arg = engine.process.clone();
        let base = vec![
            "sh",
            script_arg.as_str(),
            workdir.as_str(),
            strategy.id.as_str(),
            sandbox_arg.as_str(),
            install_arg.as_str(),
            config_arg.as_str(),
            service_arg.as_str(),
            bin_arg.as_str(),
            process_arg.as_str(),
        ];

        let mut sudo_args = vec!["-n"];
        sudo_args.extend(base.iter().copied());
        let mut outcome = SystemCommands.run("sudo", &sudo_args);
        if !outcome.success {
            outcome = SystemCommands.run("pkexec", &base);
        }

        match parse_apply_output(&outcome.stdout) {
            Ok(apply) => Ok(apply.strategy_id),
            Err(message) => {
                if outcome.success {
                    Err(message)
                } else {
                    Err(last_line(&outcome.stderr).unwrap_or(message))
                }
            }
        }
    })();

    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn push_log(log: &Arc<Mutex<LogBuffer>>, line: impl Into<String>) {
    if let Ok(mut log) = log.lock() {
        log.push(line);
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(reader: R, log: Arc<Mutex<LogBuffer>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else {
                break;
            };
            push_log(&log, line);
        }
    });
}

fn run_tg_setup(venv: &Path, bundle: &Path, log: &Arc<Mutex<LogBuffer>>) -> Result<(), String> {
    let use_uv = Command::new("uv")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    for command in tg_proxy_setup_commands(venv, bundle, use_uv) {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| "empty setup command".to_string())?;
        push_log(log, format!("$ {program} {}", args.join(" ")));
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|err| format!("{program}: {err}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        for line in stdout.lines().chain(stderr.lines()) {
            push_log(log, line.to_string());
        }
        if !output.status.success() {
            return Err(format!("{program} failed ({})", output.status));
        }
    }
    Ok(())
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
    sandbox_checks: HashMap<String, CheckUi>,
    sandbox_probes: HashMap<String, Vec<SandboxProbe>>,
    sandbox_busy: bool,
    sandbox_notice: Option<Notice>,
    check_modal: Option<String>,
    apply_busy: bool,
    apply_target: Option<String>,
    apply_notice: Option<Notice>,
    active_strategy: Option<ActiveStrategy>,
    hosts_files: Vec<HostList>,
    hosts_selected: Option<usize>,
    hosts_editor: Entity<TextareaState>,
    hosts_notice: Option<Notice>,
    tg_config: TgProxyConfig,
    tg_config_path: Option<PathBuf>,
    tg_bundle: PathBuf,
    tg_venv: Option<PathBuf>,
    tg_host: Entity<InputState>,
    tg_port: Entity<InputState>,
    tg_secret: Entity<InputState>,
    tg_tls: Entity<InputState>,
    tg_child: Option<Child>,
    tg_log: Arc<Mutex<LogBuffer>>,
    tg_setup_busy: bool,
    tg_notice: Option<Notice>,
    close_to_tray: bool,
    settings_path: Option<PathBuf>,
    close_to_tray_flag: Arc<AtomicBool>,
    tray_available: Arc<AtomicBool>,
    tray_state: Arc<Mutex<TrayState>>,
    tray_updates: async_channel::Sender<()>,
    hidden_workspace: Arc<Mutex<Option<String>>>,
    window_handle: AnyWindowHandle,
    _repo_events: Subscription,
    _appearance: Subscription,
    _window_events: Subscription,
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
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        tray_actions: async_channel::Receiver<TrayAction>,
        tray_state: Arc<Mutex<TrayState>>,
        tray_available: Arc<AtomicBool>,
        tray_updates: async_channel::Sender<()>,
    ) -> Self {
        let theme = ThemePreference::initial();
        Theme::change(theme_mode(theme, window), Some(window), cx);

        let settings_path = settings_path();
        let settings = settings_path
            .as_deref()
            .map(read_settings)
            .unwrap_or_default();
        let close_to_tray_flag = Arc::new(AtomicBool::new(settings.close_to_tray));
        let hidden_workspace = Arc::new(Mutex::new(None));
        let close_to_tray_for_window = close_to_tray_flag.clone();
        let tray_available_for_window = tray_available.clone();
        let hidden_workspace_for_window = hidden_workspace.clone();
        window.on_window_should_close(cx, move |window, _app| {
            let trap = close_to_tray_for_window.load(Ordering::Relaxed)
                && tray_available_for_window.load(Ordering::Relaxed);
            if trap {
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

        let engine = Engine::discover();
        let bundled_strategies = load_strategies(&engine.strategy_dir());
        let strategies = bundled_strategies.clone();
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
        let tg_host =
            cx.new(|cx| InputState::new(window, cx).default_value(tg_config.host.clone()));
        let tg_port =
            cx.new(|cx| InputState::new(window, cx).default_value(tg_config.port.to_string()));
        let tg_secret =
            cx.new(|cx| InputState::new(window, cx).default_value(tg_config.secret.clone()));
        let tg_tls = cx
            .new(|cx| InputState::new(window, cx).default_value(tg_config.fake_tls_domain.clone()));
        let tg_log = Arc::new(Mutex::new(LogBuffer::new(400)));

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
                        view.active_strategy = read_active_strategy(&view.engine, &view.strategies);
                        if let Some(point) = point {
                            view.traffic.push(point);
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
            service_busy: false,
            service_notice: None,
            strategy_busy: false,
            strategy_notice: None,
            check_targets,
            check_rows,
            check_busy: false,
            check_notice: None,
            sandbox_checks: HashMap::new(),
            sandbox_probes: HashMap::new(),
            sandbox_busy: false,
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
            tg_log,
            tg_setup_busy: false,
            tg_notice: None,
            close_to_tray: settings.close_to_tray,
            settings_path,
            close_to_tray_flag,
            tray_available,
            tray_state,
            tray_updates,
            hidden_workspace,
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
        view.sync_tray();
        view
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

    /// Persists the close-to-tray preference and updates the close handler.
    fn set_close_to_tray(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.close_to_tray = checked;
        self.close_to_tray_flag.store(checked, Ordering::Relaxed);
        if let Some(path) = &self.settings_path {
            let _ = write_settings(
                path,
                &AppSettings {
                    close_to_tray: checked,
                },
            );
        }
        cx.notify();
    }

    /// Publishes the current state to the tray menu.
    fn sync_tray(&self) {
        let changed = self
            .tray_state
            .lock()
            .map(|mut state| {
                let strategies = self
                    .strategies
                    .iter()
                    .map(|strategy| TrayStrategy {
                        id: strategy.id.clone(),
                        name: strategy.name.clone(),
                    })
                    .collect();
                let active = self
                    .active_strategy
                    .as_ref()
                    .and_then(|active| active.matched.clone());
                state.update(self.status.active, active, strategies)
            })
            .unwrap_or(false);
        if changed {
            let _ = self.tray_updates.send_blocking(());
        }
    }

    fn handle_tray_action(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        match action {
            TrayAction::Open => {
                let _ = cx.update_window(self.window_handle, |_, window, _| {
                    window.activate_window();
                });
                show_window_from_hyprland_tray(self.hidden_workspace.clone());
            }
            TrayAction::ToggleService => {
                let action = if self.status.active {
                    ServiceAction::Stop
                } else {
                    ServiceAction::Start
                };
                self.run_service_action(action, cx);
            }
            TrayAction::RestartService => self.run_service_action(ServiceAction::Restart, cx),
            TrayAction::ApplyStrategy(id) => self.apply_strategy(&id, cx),
            TrayAction::Quit => cx.quit(),
        }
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
            let (outcome, status) = cx
                .background_spawn(async move {
                    let outcome = control_service_privileged(&SystemCommands, &engine, action);
                    (outcome, ZapretStatus::read(&engine))
                })
                .await;
            this.update(cx, |view, cx| {
                view.service_busy = false;
                view.status = status;
                view.service_notice = Some(Notice {
                    ok: outcome.success,
                    text: outcome.summary(),
                });
                view.sync_tray();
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
                        let ids: Vec<String> =
                            view.strategies.iter().map(|s| s.id.clone()).collect();
                        view.sandbox_checks.retain(|id, _| ids.contains(id));
                        view.active_strategy = read_active_strategy(&view.engine, &view.strategies);
                        view.sync_tray();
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
        // Drop stale results so a re-run never shows the previous greens as current.
        for row in &mut self.check_rows {
            row.http = None;
            row.tls12 = None;
            row.tls13 = None;
            row.ping = None;
        }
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

    /// Runs an isolated reachability check for one preset.
    fn check_strategy(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.sandbox_busy || self.apply_busy {
            return;
        }
        let strategies: Vec<Strategy> = self
            .strategies
            .iter()
            .filter(|strategy| strategy.id == id)
            .cloned()
            .collect();
        self.run_sandbox(strategies, true, cx);
    }

    /// Runs the isolated reachability check for every preset, one after another.
    fn check_all_strategies(&mut self, cx: &mut Context<Self>) {
        if self.sandbox_busy || self.apply_busy || self.strategies.is_empty() {
            return;
        }
        self.run_sandbox(self.strategies.clone(), false, cx);
    }

    fn run_sandbox(&mut self, strategies: Vec<Strategy>, open_modal: bool, cx: &mut Context<Self>) {
        if strategies.is_empty() {
            return;
        }

        self.check_modal = None;
        self.apply_notice = None;
        self.sandbox_busy = true;
        for strategy in &strategies {
            self.sandbox_checks
                .insert(strategy.id.clone(), CheckUi::Running);
        }
        let ids: Vec<String> = strategies.iter().map(|s| s.id.clone()).collect();
        let total = strategies.len();
        let modal_id = if open_modal && ids.len() == 1 {
            Some(ids[0].clone())
        } else {
            None
        };
        self.sandbox_notice = Some(Notice {
            ok: true,
            text: format!(
                "Running isolated checks for {total} preset(s) in a temporary network namespace…"
            ),
        });
        cx.notify();

        let engine = self.engine.clone();
        let targets = self.check_targets.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { run_sandbox_blocking(engine, strategies, targets) })
                .await;
            this.update(cx, |view, cx| {
                view.sandbox_busy = false;
                view.apply_sandbox_result(result, &ids);
                if let Some(id) = modal_id {
                    view.check_modal = Some(id);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_sandbox_result(&mut self, result: Result<Vec<SandboxLine>, String>, ids: &[String]) {
        for id in ids {
            self.sandbox_probes.remove(id);
        }
        match result {
            Ok(lines) => {
                let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
                let mut failures: HashMap<String, String> = HashMap::new();
                let mut probes: HashMap<String, Vec<SandboxProbe>> = HashMap::new();
                for line in lines {
                    match line {
                        SandboxLine::Probe(probe) => {
                            let entry = counts.entry(probe.strategy_id.clone()).or_insert((0, 0));
                            entry.1 += 1;
                            if probe.status.is_ok() {
                                entry.0 += 1;
                            }
                            probes
                                .entry(probe.strategy_id.clone())
                                .or_default()
                                .push(probe);
                        }
                        SandboxLine::StrategyFailed {
                            strategy_id,
                            message,
                        } => {
                            failures.insert(strategy_id, message);
                        }
                    }
                }

                let mut ok_total = 0;
                let mut total = 0;
                for id in ids {
                    self.sandbox_probes
                        .insert(id.clone(), probes.remove(id).unwrap_or_default());
                    if let Some(message) = failures.remove(id) {
                        self.sandbox_checks
                            .insert(id.clone(), CheckUi::Failed(shorten(&message, 140)));
                        continue;
                    }
                    match counts.remove(id) {
                        Some((ok, probes)) if probes > 0 => {
                            ok_total += ok;
                            total += probes;
                            self.sandbox_checks
                                .insert(id.clone(), CheckUi::Done { ok, total: probes });
                        }
                        _ => {
                            self.sandbox_checks
                                .insert(id.clone(), CheckUi::Failed("no probes ran".to_string()));
                        }
                    }
                }

                self.sandbox_notice = Some(Notice {
                    ok: total > 0 && ok_total == total,
                    text: if total == 0 {
                        "no probe results returned".to_string()
                    } else {
                        format!("{ok_total}/{total} probes OK")
                    },
                });
            }
            Err(err) => {
                for id in ids {
                    self.sandbox_checks
                        .insert(id.clone(), CheckUi::Failed(err.clone()));
                }
                self.sandbox_notice = Some(Notice {
                    ok: false,
                    text: err,
                });
            }
        }
    }

    fn close_check_modal(&mut self, cx: &mut Context<Self>) {
        self.check_modal = None;
        self.apply_notice = None;
        cx.notify();
    }

    /// Installs the checked preset and restarts the engine service.
    fn apply_strategy(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.apply_busy || self.sandbox_busy {
            return;
        }
        let Some(strategy) = self
            .strategies
            .iter()
            .find(|strategy| strategy.id == id)
            .cloned()
        else {
            return;
        };

        self.apply_busy = true;
        self.apply_target = Some(id.to_string());
        let progress = Notice {
            ok: true,
            text: "Installing the strategy and restarting the service…".to_string(),
        };
        if self.check_modal.is_none() {
            self.sandbox_notice = Some(Notice {
                ok: true,
                text: progress.text.clone(),
            });
        }
        self.apply_notice = Some(progress);
        cx.notify();

        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { apply_strategy_blocking(engine, strategy) })
                .await;
            this.update(cx, |view, cx| {
                view.apply_busy = false;
                view.apply_target = None;
                match result {
                    Ok(name) => {
                        view.check_modal = None;
                        view.sandbox_notice = Some(Notice {
                            ok: true,
                            text: format!("Applied {name}; service restarted"),
                        });
                        view.active_strategy = read_active_strategy(&view.engine, &view.strategies);
                        view.sync_tray();
                    }
                    Err(err) => {
                        let message = shorten(&err, 240);
                        if view.check_modal.is_none() {
                            view.sandbox_notice = Some(Notice {
                                ok: false,
                                text: message.clone(),
                            });
                        }
                        view.apply_notice = Some(Notice {
                            ok: false,
                            text: message,
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn select_host_list(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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

    fn save_host_list(&mut self, cx: &mut Context<Self>) {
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
                    text: match mirrored {
                        Ok(Some(_)) => format!("Saved {path_label} · restart zapret2 to apply"),
                        Ok(None) => format!("Saved {path_label}"),
                        Err(err) => {
                            format!("Saved {path_label} · installed copy not updated: {err}")
                        }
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

    fn reload_host_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.hosts_selected {
            self.select_host_list(index, window, cx);
        }
    }

    fn refresh_host_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    text: "No host list files found".to_string(),
                });
                cx.notify();
            }
        }
    }
    fn refresh_tg_status(&mut self) {
        let Some(child) = &mut self.tg_child else {
            return;
        };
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
    }

    fn start_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if self.tg_child.is_some() {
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
        let Some(venv) = &self.tg_venv else {
            self.tg_notice = Some(Notice {
                ok: false,
                text: "No data directory for the Python environment".to_string(),
            });
            cx.notify();
            return;
        };
        if !tg_proxy_ready(&self.tg_bundle, venv) {
            self.tg_notice = Some(Notice {
                ok: false,
                text: "Install the proxy dependencies first".to_string(),
            });
            cx.notify();
            return;
        }

        let python = tg_proxy_python(venv);
        let args = tg_proxy_args(&self.tg_config);
        let mut command = Command::new(&python);
        command
            .args(&args)
            .current_dir(&self.tg_bundle)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        match command.spawn() {
            Ok(mut child) => {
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

    fn stop_tg_proxy(&mut self, cx: &mut Context<Self>) {
        if let Some(mut child) = self.tg_child.take() {
            let _ = child.kill();
            let _ = child.wait();
            self.tg_notice = Some(Notice {
                ok: true,
                text: "Telegram proxy stopped".to_string(),
            });
        }
        cx.notify();
    }

    fn restart_tg_proxy(&mut self, cx: &mut Context<Self>) {
        self.stop_tg_proxy(cx);
        self.start_tg_proxy(cx);
    }

    fn save_tg_config(&mut self, cx: &mut Context<Self>) {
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

        let running = self.tg_child.is_some();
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

    fn regenerate_tg_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let secret = random_secret();
        self.tg_secret
            .update(cx, |state, cx| state.set_value(secret.clone(), window, cx));
        self.save_tg_config(cx);
    }

    fn copy_tg_link(&mut self, cx: &mut Context<Self>) {
        let link = tg_proxy_link(&self.tg_config);
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.tg_notice = Some(Notice {
            ok: true,
            text: "Proxy link copied".to_string(),
        });
        cx.notify();
    }

    fn open_tg_link(&mut self, cx: &mut Context<Self>) {
        let link = tg_proxy_link(&self.tg_config);
        match Command::new("xdg-open").arg(&link).spawn() {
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

    fn setup_tg_proxy(&mut self, cx: &mut Context<Self>) {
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

    fn active_strategy_label(&self) -> String {
        self.active_strategy
            .as_ref()
            .map(ActiveStrategy::label)
            .unwrap_or_else(|| "unknown".to_string())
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
                div()
                    .id("engine-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .gap_4()
                            .child(self.render_traffic(cx))
                            .child(self.render_service_card(cx))
                            .child(self.render_check_card(cx)),
                    )
                    .overflow_y_scrollbar(),
            )
            .child(self.render_version_card(cx))
            .into_any_element()
    }

    /// Strategy presets with per-card isolated checks and a sequential batch run.
    fn render_strategies(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(self.render_strategy_header(cx))
            .child(self.render_git_card(cx))
            .child(self.render_strategy_details(cx))
            .child(
                div()
                    .id("strategy-grid-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .gap_3()
                            .children(self.strategies.chunks(2).map(|pair| {
                                let mut row = div().h_flex().w_full().items_stretch().gap_3();
                                for strategy in pair {
                                    row = row.child(self.render_strategy_card(strategy, cx));
                                }
                                if pair.len() == 1 {
                                    row = row.child(div().flex_1());
                                }
                                row
                            })),
                    )
                    .overflow_y_scrollbar(),
            )
            .into_any_element()
    }

    fn render_strategy_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let total = self.strategies.len();
        let checked = self.sandbox_checks.len();
        let passing = self
            .sandbox_checks
            .values()
            .filter(
                |state| matches!(state, CheckUi::Done { ok, total } if *total > 0 && ok == total),
            )
            .count();
        let muted = cx.theme().muted_foreground;

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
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
                            .child(Label::new("Strategies").text_sm().font_medium())
                            .child(
                                Label::new(format!(
                                    "{total} presets · {passing} passing · {checked} checked"
                                ))
                                .text_xs()
                                .text_color(muted),
                            ),
                    )
                    .child(
                        Button::new("check-all")
                            .label(if self.sandbox_busy {
                                "Checking…"
                            } else {
                                "Check all"
                            })
                            .secondary()
                            .disabled(self.sandbox_busy || self.apply_busy)
                            .on_click(cx.listener(|this, _, _, cx| this.check_all_strategies(cx))),
                    ),
            )
            .children(self.sandbox_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .child(
                Label::new(
                    "Isolated checks use a temporary network namespace; the running service is untouched",
                )
                .text_xs()
                .text_color(muted),
            )
            .into_any_element()
    }

    /// Repository loader kept compact above the preset grid.
    fn render_git_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted)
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
                            .on_click(
                                cx.listener(|this, _, _, cx| this.load_strategies_from_repo(cx)),
                            ),
                    ),
            )
            .children(self.strategy_notice.iter().map(|notice| {
                Label::new(notice.text.clone())
                    .text_xs()
                    .text_color(if notice.ok { muted } else { cx.theme().danger })
            }))
            .into_any_element()
    }

    /// Full expanded options for the selected preset.
    fn render_strategy_details(&self, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.mono(cx);
        let muted = cx.theme().muted_foreground;

        let Some(strategy) = self
            .selected_strategy
            .as_ref()
            .and_then(|id| self.strategies.iter().find(|strategy| &strategy.id == id))
        else {
            return div()
                .w_full()
                .flex_shrink_0()
                .child(
                    Label::new("Select a preset to inspect its nfqws2 options")
                        .text_xs()
                        .text_color(muted),
                )
                .into_any_element();
        };

        div()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        Label::new(strategy.name.clone())
                            .text_xs()
                            .font_medium()
                            .text_color(muted),
                    )
                    .child(
                        Label::new("expanded nfqws2 options")
                            .text_xs()
                            .text_color(muted),
                    ),
            )
            .child(
                div()
                    .id("strategy-args")
                    .h(px(96.))
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        Label::new(strategy.expand_args(&self.engine))
                            .text_xs()
                            .font_family(mono)
                            .text_color(cx.theme().foreground),
                    ),
            )
            .into_any_element()
    }

    /// One preset card with its own isolated check button and status.
    fn render_strategy_card(&self, strategy: &Strategy, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected_strategy.as_deref() == Some(strategy.id.as_str());
        let mono = self.mono(cx);
        let muted = cx.theme().muted_foreground;
        let (status_text, status_color) = match self.sandbox_checks.get(&strategy.id) {
            Some(CheckUi::Running) => ("checking…".to_string(), muted),
            Some(CheckUi::Done { ok, total }) if ok == total => {
                (format!("{ok}/{total} OK"), cx.theme().success)
            }
            Some(CheckUi::Done { ok, total }) => (format!("{ok}/{total} OK"), cx.theme().danger),
            Some(CheckUi::Failed(_)) => ("failed".to_string(), cx.theme().danger),
            None => ("—".to_string(), muted),
        };
        let failure = match self.sandbox_checks.get(&strategy.id) {
            Some(CheckUi::Failed(message)) => Some(shorten(message, 110)),
            _ => None,
        };
        let select_id = strategy.id.clone();
        let check_id = strategy.id.clone();
        let switch_id = strategy.id.clone();
        let applying = self.apply_target.as_deref() == Some(strategy.id.as_str());

        div()
            .id(format!("strategy-card-{}", strategy.id))
            .v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(if selected {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .bg(cx.theme().muted)
            .on_click(cx.listener(move |this, _, _, cx| this.select_strategy(&select_id, cx)))
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new(strategy.name.clone())
                            .text_sm()
                            .font_medium()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                    )
                    .child(
                        Label::new(status_text)
                            .text_xs()
                            .text_color(status_color)
                            .whitespace_nowrap(),
                    ),
            )
            .child(
                Label::new(strategy.description.clone())
                    .text_xs()
                    .text_color(muted)
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
            .child(
                Label::new(strategy.args_preview(74))
                    .text_xs()
                    .font_family(mono)
                    .text_color(muted)
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
            .children(failure.map(|message| {
                Label::new(message)
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .whitespace_nowrap()
                    .text_ellipsis()
            }))
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new(format!("check-{}", strategy.id))
                            .label("Check")
                            .small()
                            .ghost()
                            .disabled(self.sandbox_busy || self.apply_busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.check_strategy(&check_id, cx)
                            })),
                    )
                    .child(
                        Button::new(format!("switch-{}", strategy.id))
                            .label(if applying { "Switching…" } else { "Switch" })
                            .small()
                            .secondary()
                            .loading(applying)
                            .disabled(self.apply_busy || self.sandbox_busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_strategy(&switch_id, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Modal with the per-probe result of a single strategy check.
    fn render_check_modal(&self, cx: &mut Context<Self>) -> AnyElement {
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
        let failure = match self.sandbox_checks.get(&id) {
            Some(CheckUi::Failed(message)) => Some(message.clone()),
            _ => None,
        };
        let can_apply = total > 0 && failure.is_none() && !self.apply_busy;
        let apply_id = id.clone();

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
                                        Label::new(format!("Check: {name}"))
                                            .text_sm()
                                            .font_medium()
                                            .whitespace_nowrap()
                                            .text_ellipsis(),
                                    )
                                    .child(
                                        Label::new(if total == 0 {
                                            "no probes ran".to_string()
                                        } else {
                                            format!("{ok}/{total} probes OK")
                                        })
                                        .text_xs()
                                        .text_color(
                                            if total > 0 && ok == total {
                                                cx.theme().success
                                            } else {
                                                cx.theme().danger
                                            },
                                        ),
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
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Label::new("Target").text_xs().text_color(muted)),
                            )
                            .child(
                                div()
                                    .w(px(80.))
                                    .child(Label::new("Probe").text_xs().text_color(muted)),
                            )
                            .child(
                                div()
                                    .w(px(58.))
                                    .child(Label::new("Result").text_xs().text_color(muted)),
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
                            .child(div().v_flex().w_full().gap_1().children(probes.iter().map(
                                |probe| {
                                    div()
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
                                        .child(self.check_cell(Some(probe.status), cx))
                                },
                            ))),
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
                                    .children(self.apply_busy.then(|| Spinner::new().small()))
                                    .child(
                                        Button::new("check-modal-cancel")
                                            .label("Cancel")
                                            .small()
                                            .ghost()
                                            .disabled(self.apply_busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.close_check_modal(cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("check-modal-apply")
                                            .label(if self.apply_busy {
                                                "Applying…"
                                            } else {
                                                "Switch to strategy"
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
                            )
                            .child(
                                Label::new(format!(
                                    "Active strategy: {}",
                                    self.active_strategy_label()
                                ))
                                .text_xs()
                                .text_color(muted),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .children(self.check_busy.then(|| Spinner::new().small()))
                            .child(
                                Button::new("run-target-check")
                                    .label(if self.check_busy {
                                        "Checking…"
                                    } else {
                                        "Run check"
                                    })
                                    .loading(self.check_busy)
                                    .disabled(self.check_busy)
                                    .secondary()
                                    .on_click(cx.listener(|this, _, _, cx| this.run_check(cx))),
                            ),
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

    /// Strategy, version and config card docked at the bottom of the Engine settings tab.
    fn render_version_card(&self, cx: &mut Context<Self>) -> AnyElement {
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
                    .items_end()
                    .justify_between()
                    .gap_6()
                    .child(
                        self.field("Strategy", &self.active_strategy_label(), cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(self.field("Last check", &self.status.checked_at_label(), cx)),
            )
            .child(
                div()
                    .h_flex()
                    .w_full()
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
            .into_any_element()
    }

    /// Host and IP list files used by the engine, with a plain-text editor.
    fn render_hosts(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let selected_name = self
            .hosts_selected
            .and_then(|index| self.hosts_files.get(index))
            .map(|file| file.name.clone());

        div()
            .h_flex()
            .flex_1()
            .min_h_0()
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
                            .child(Label::new("Files").text_sm().font_medium())
                            .child(
                                Button::new("hosts-refresh")
                                    .label("Refresh")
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
                                            Label::new(format!(
                                                "{} lines · {} B",
                                                file.lines, file.bytes
                                            ))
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
                            Label::new("No *.txt files in the engine list directory")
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
                                Label::new(
                                    selected_name
                                        .clone()
                                        .unwrap_or_else(|| "No file selected".to_string()),
                                )
                                .text_sm()
                                .font_medium(),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("hosts-reload")
                                            .label("Reload")
                                            .small()
                                            .ghost()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.reload_host_list(window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("hosts-save")
                                            .label("Save")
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
                                Label::new("Select a list file on the left")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    /// Telegram: the vendored Flowseal MTProto WebSocket proxy.
    fn render_telegram(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mono = self.mono(cx);
        let running = self.tg_child.is_some();
        let ready = self
            .tg_venv
            .as_deref()
            .map(|venv| tg_proxy_ready(&self.tg_bundle, venv))
            .unwrap_or(false);
        let link = tg_proxy_link(&self.tg_config);
        let bundle_label = self.tg_bundle.display().to_string();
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
                                                                "running on {}:{}",
                                                                self.tg_config.host,
                                                                self.tg_config.port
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
                                                        self.tg_setup_busy
                                                            .then(|| Spinner::new().small()),
                                                    )
                                                    .child(
                                                        Button::new("tg-install")
                                                            .label(if self.tg_setup_busy {
                                                                "Installing…"
                                                            } else if ready {
                                                                "Reinstall dependencies"
                                                            } else {
                                                                "Install dependencies"
                                                            })
                                                            .secondary()
                                                            .disabled(self.tg_setup_busy)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.setup_tg_proxy(cx)
                                                            })),
                                                    ),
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
                                                        Label::new(if ready {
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
                                    .child(self.field("Python environment", &venv_label, cx))
                                    .child(
                                        Label::new(
                                            "Setup uses uv when available, otherwise python3 -m venv",
                                        )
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
                                                    .children(log_lines.into_iter().map(|line| {
                                                        Label::new(line)
                                                            .text_xs()
                                                            .font_family(mono.clone())
                                                            .whitespace_nowrap()
                                                            .text_ellipsis()
                                                    }))
                                                    .into_any_element()
                                            }),
                                    ),
                            ),
                    )
                    .overflow_y_scrollbar(),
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
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(Label::new("Window").text_sm().font_medium())
                    .child(
                        Label::new(
                            "Closing the window keeps zapret-hub running in the system tray",
                        )
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        Switch::new("close-to-tray")
                            .checked(self.close_to_tray)
                            .label("Close to tray")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_close_to_tray(*checked, cx)
                            })),
                    )
                    .children((!self.tray_available.load(Ordering::Relaxed)).then(|| {
                        Label::new("System tray is not available; the window will close normally")
                            .text_xs()
                            .text_color(cx.theme().danger)
                    })),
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
                Tab::Hosts => self.render_hosts(cx),
                Tab::Telegram => self.render_telegram(cx),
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
            .child(self.render_check_modal(cx))
    }
}

impl Drop for ZapretHub {
    fn drop(&mut self) {
        if let Some(mut child) = self.tg_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn main() {
    let instance = match InstanceListener::acquire_default() {
        Ok(InstanceAcquire::Primary(listener)) => Some(listener),
        Ok(InstanceAcquire::Secondary) => return,
        Err(err) => {
            eprintln!("zapret-hub: single-instance socket unavailable: {err}");
            None
        }
    };

    let (tray_actions, tray_actions_rx) = async_channel::unbounded();
    let (tray_updates, tray_updates_rx) = async_channel::unbounded();
    let tray_state = Arc::new(Mutex::new(TrayState::default()));
    let tray_available = Arc::new(AtomicBool::new(false));

    if let Some(listener) = instance {
        let actions = tray_actions.clone();
        std::thread::Builder::new()
            .name("zapret-hub-instance".to_string())
            .spawn(move || {
                while listener.wait_for_show() {
                    if actions.send_blocking(TrayAction::Open).is_err() {
                        break;
                    }
                }
            })
            .ok();
    }

    tray::spawn(
        tray_state.clone(),
        tray_actions,
        tray_updates_rx,
        tray_available.clone(),
    );

    application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(assets::Assets)
        .run(move |cx| {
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
            open_window(options, cx, move |window, cx| {
                cx.new(|cx| {
                    ZapretHub::new(
                        window,
                        cx,
                        tray_actions_rx,
                        tray_state,
                        tray_available,
                        tray_updates,
                    )
                })
            })
            .detach_and_log_err(cx);
        });
}
