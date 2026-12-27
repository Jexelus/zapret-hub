//! Shared imports for the application modules.
//!
//! Every `app::*` module starts with `use crate::app::prelude::*;`, which keeps
//! the per-module import lists short and identical to the old single-file
//! layout.

pub(crate) use std::collections::HashMap;
pub(crate) use std::io::{BufRead, BufReader};
pub(crate) use std::path::{Path, PathBuf};
pub(crate) use std::process::{Child, Stdio};
pub(crate) use std::sync::atomic::{AtomicBool, Ordering};
pub(crate) use std::sync::{Arc, Mutex};
pub(crate) use std::time::Instant;

pub(crate) use gpui_kit::base::StyledExt;
pub(crate) use gpui_kit::component::{
    ActiveTheme, Disableable, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonGroup, ButtonVariants},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    label::Label,
    scroll::ScrollableElement,
    spinner::Spinner,
    switch::Switch,
};
pub(crate) use gpui_kit::*;
pub(crate) use zapret_hub_core::{
    ActiveStrategy, AppSettings, CHECK_TIMEOUT_SECS, CancelToken, CheckProtocol, CheckStatus,
    CheckTarget, CommandRunner, ConnectionWatch, DEFAULT_STRATEGY_REPO, Engine, HostList, Language,
    LogBuffer, PingStatus, Platform, REFRESH_INTERVAL, SandboxLine, SandboxProbe, ServiceAction,
    SettingsCategory, Strategy, SystemCommands, SystemInstall, TRAFFIC_HISTORY_LEN, Tab,
    TgProxyConfig, ThemePreference, TrafficPoint, TrafficTelemetry, TrayAction, TrayState,
    TrayStrategy, Watchdog, ZapretStatus, app_build_label, apply_windows_strategy,
    autostart_enabled, control_service_privileged, copy_engine_runtime, discover_host_lists,
    download_engine_bundle, engine_at_root, engine_download_bundle_root, engine_download_root,
    engine_folder, expand_user_path, explain_failure, fetch_strategy_repo, find_tg_proxy,
    format_rate, host_list_meta, install_windows_bundle, install_zapret2, load_custom_strategies,
    load_strategies, load_tg_proxy_config, merge_custom_strategies, merge_strategies,
    mirror_host_list, parse_apply_output, parse_check_targets, parse_hypr_workspace_name,
    parse_sandbox_line, prepare_sandbox, prepare_windows_check, probe_ping, probe_target,
    quiet_command, random_secret, read_active_strategy, read_host_list, read_settings,
    read_traffic_counters, run_windows_check, set_autostart_enabled, settings_path, short_version,
    strategy_cache_root, strategy_folder, strategy_install_root, strategy_repo_dir,
    strategy_repo_search_dir, stream_command_cancellable, system_base_dir, system_binary_dir,
    system_install_state, tg_proxy_adoptable, tg_proxy_binary, tg_proxy_bundle,
    tg_proxy_config_path, tg_proxy_launch, tg_proxy_link, tg_proxy_pid_matches, tg_proxy_ready,
    tg_proxy_setup_commands, tg_proxy_venv, watchdog_log_path_for, windows_install_root,
    windows_installed_engine, windows_service_engine, write_default_strategy_args, write_host_list,
    write_settings, write_strategy_args, write_tg_proxy_config,
};
