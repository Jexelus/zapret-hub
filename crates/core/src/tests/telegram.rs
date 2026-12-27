use super::common::*;
use super::*;

#[test]
fn tg_proxy_config_roundtrip_and_validation() {
    let config = TgProxyConfig {
        host: "127.0.0.1".into(),
        port: 1443,
        secret: "0123456789abcdef0123456789abcdef".into(),
        fake_tls_domain: "example.com".into(),
    };
    assert_eq!(TgProxyConfig::parse(&config.render()), config);
    assert!(config.validate().is_ok());
    assert!(
        TgProxyConfig {
            port: 0,
            ..config.clone()
        }
        .validate()
        .is_err()
    );
    assert!(
        TgProxyConfig {
            secret: "xyz".into(),
            ..config.clone()
        }
        .validate()
        .is_err()
    );
    assert_eq!(
        config.validate_in(Language::Russian),
        Ok(()),
        "valid configs pass in every language"
    );
    let empty_host = TgProxyConfig {
        host: String::new(),
        ..config
    };
    assert!(empty_host.validate().is_err());
    assert_eq!(
        empty_host.validate_in(Language::Russian).unwrap_err(),
        "хост не может быть пустым"
    );

    let parsed = TgProxyConfig::parse(
        "host = 0.0.0.0\nport = 2050\nsecret = \"0123456789abcdef0123456789abcdef\"\n",
    );
    assert_eq!(parsed.host, "0.0.0.0");
    assert_eq!(parsed.port, 2050);
    assert_eq!(parsed.secret.len(), 32);
}

#[test]
fn tg_proxy_load_generates_a_secret() {
    let dir =
        std::env::temp_dir().join(format!("zapret-hub-tg-config-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("tg-proxy.conf");

    let config = load_tg_proxy_config(&path);
    assert!(config.validate().is_ok());
    assert_eq!(config.secret.len(), 32);
    assert!(path.is_file());
    assert_eq!(load_tg_proxy_config(&path), config);

    let secret = random_secret();
    assert_eq!(secret.len(), 32);
    assert!(secret.chars().all(|ch| ch.is_ascii_hexdigit()));
    assert_ne!(secret, random_secret());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tg_proxy_args_and_link() {
    let config = TgProxyConfig {
        host: "127.0.0.1".into(),
        port: 1443,
        secret: "0123456789abcdef0123456789abcdef".into(),
        fake_tls_domain: String::new(),
    };
    assert_eq!(
        tg_proxy_args(&config),
        vec![
            "-m",
            "proxy.tg_ws_proxy",
            "--host",
            "127.0.0.1",
            "--port",
            "1443",
            "--secret",
            "0123456789abcdef0123456789abcdef",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>()
    );
    assert_eq!(
        tg_proxy_link(&config),
        "tg://proxy?server=127.0.0.1&port=1443&secret=dd0123456789abcdef0123456789abcdef"
    );

    let fake = TgProxyConfig {
        fake_tls_domain: "example.com".into(),
        ..config.clone()
    };
    assert!(tg_proxy_link(&fake).starts_with(
        "tg://proxy?server=127.0.0.1&port=1443&secret=ee0123456789abcdef0123456789abcdef"
    ));
    assert!(
        tg_proxy_args(&fake)
            .ends_with(&["--fake-tls-domain".to_string(), "example.com".to_string()])
    );

    let any = TgProxyConfig {
        host: "0.0.0.0".into(),
        ..config
    };
    assert!(tg_proxy_link(&any).contains("server=127.0.0.1"));
}

#[test]
fn tg_proxy_paths_and_setup_commands() {
    assert_eq!(
        tg_proxy_bundle(&custom_engine()),
        Path::new("/bundle/engines/tg-ws-proxy")
    );

    let venv = Path::new("/data/venv");
    let bundle = Path::new("/bundle/tg-ws-proxy");
    let uv = tg_proxy_setup_commands_on(Platform::Linux, venv, bundle, true);
    assert_eq!(
        uv[0],
        ["uv", "venv", "--allow-existing", "--quiet", "/data/venv"]
    );
    assert_eq!(&uv[1][..4], ["uv", "pip", "install", "--quiet"]);
    assert!(
        uv[1].contains(
            &tg_proxy_python_on(Platform::Linux, venv)
                .to_string_lossy()
                .into_owned()
        )
    );
    assert!(
        uv[1].contains(
            &bundle
                .join("requirements.txt")
                .to_string_lossy()
                .into_owned()
        )
    );

    let fallback = tg_proxy_setup_commands_on(Platform::Linux, venv, bundle, false);
    assert_eq!(fallback[0], ["python3", "-m", "venv", "/data/venv"]);
    assert_eq!(
        fallback[1][0],
        tg_proxy_python_on(Platform::Linux, venv).to_string_lossy()
    );

    let windows = tg_proxy_setup_commands_on(Platform::Windows, venv, bundle, false);
    assert_eq!(windows[0], ["python", "-m", "venv", "/data/venv"]);
    assert_eq!(
        windows[1][0],
        tg_proxy_python_on(Platform::Windows, venv).to_string_lossy()
    );
    assert_eq!(
        tg_proxy_python_on(Platform::Windows, venv),
        Path::new("/data/venv/Scripts/python.exe")
    );

    let dir = std::env::temp_dir().join(format!("zapret-hub-tg-ready-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bundle = dir.join("bundle");
    let venv = dir.join("venv");
    std::fs::create_dir_all(bundle.join("proxy")).unwrap();
    std::fs::create_dir_all(venv.join("bin")).unwrap();
    std::fs::write(bundle.join("proxy/tg_ws_proxy.py"), b"").unwrap();
    std::fs::write(venv.join("bin/python"), b"").unwrap();
    assert!(tg_proxy_ready_on(Platform::Linux, &bundle, &venv));
    std::fs::create_dir_all(venv.join("Scripts")).unwrap();
    std::fs::write(venv.join("Scripts/python.exe"), b"").unwrap();
    assert!(tg_proxy_ready_on(Platform::Windows, &bundle, &venv));
    std::fs::remove_file(bundle.join("proxy/tg_ws_proxy.py")).unwrap();
    assert!(!tg_proxy_ready_on(Platform::Linux, &bundle, &venv));
    assert!(!tg_proxy_ready_on(Platform::Windows, &bundle, &venv));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn log_buffer_is_bounded() {
    let mut buffer = LogBuffer::new(2);
    assert!(buffer.is_empty());
    buffer.push("one");
    buffer.push("two");
    buffer.push("three");
    assert_eq!(buffer.len(), 2);
    assert_eq!(buffer.joined(), "two\nthree");
    assert_eq!(buffer.lines().collect::<Vec<_>>(), vec!["two", "three"]);
    buffer.clear();
    assert!(buffer.is_empty());
}

#[test]
fn tg_proxy_binary_is_preferred_over_python() {
    let dir = temp_proc_dir();
    let bundle = dir.join("bundle");
    let venv = dir.join("venv");
    let empty_venv = dir.join("empty-venv");
    std::fs::create_dir_all(bundle.join("proxy")).unwrap();
    std::fs::create_dir_all(venv.join("bin")).unwrap();
    std::fs::create_dir_all(venv.join("Scripts")).unwrap();
    std::fs::write(bundle.join("proxy/tg_ws_proxy.py"), b"").unwrap();
    std::fs::write(venv.join("bin/python"), b"").unwrap();
    std::fs::write(venv.join("Scripts/python.exe"), b"").unwrap();

    let secret = "ab".repeat(16);
    let config = tg_config(1443, &secret);
    let binary_args = vec!["--host", "127.0.0.1", "--port", "1443", "--secret", &secret]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();

    assert_eq!(tg_proxy_binary(Platform::Linux, &bundle), None);
    assert_eq!(tg_proxy_binary(Platform::Windows, &bundle), None);
    assert_eq!(
        tg_proxy_launch(Platform::Linux, &bundle, Some(&venv), &config),
        Some((
            tg_proxy_python_on(Platform::Linux, &venv),
            tg_proxy_args(&config)
        ))
    );
    assert_eq!(
        tg_proxy_launch(Platform::Linux, &bundle, None, &config),
        None
    );

    std::fs::write(bundle.join("tg-ws-proxy"), b"").unwrap();
    assert_eq!(
        tg_proxy_binary(Platform::Linux, &bundle),
        Some(bundle.join("tg-ws-proxy"))
    );
    assert_eq!(tg_proxy_binary(Platform::Windows, &bundle), None);
    assert!(tg_proxy_ready_on(Platform::Linux, &bundle, &empty_venv));
    assert_eq!(
        tg_proxy_launch(Platform::Linux, &bundle, Some(&venv), &config),
        Some((bundle.join("tg-ws-proxy"), binary_args.clone()))
    );

    let fake = TgProxyConfig {
        fake_tls_domain: "example.com".into(),
        ..config.clone()
    };
    let (program, args) = tg_proxy_launch(Platform::Linux, &bundle, None, &fake).unwrap();
    assert_eq!(program, bundle.join("tg-ws-proxy"));
    assert!(args.ends_with(&["--fake-tls-domain".to_string(), "example.com".to_string()]));

    std::fs::write(bundle.join("tg-ws-proxy.exe"), b"").unwrap();
    assert_eq!(
        tg_proxy_binary(Platform::Windows, &bundle),
        Some(bundle.join("tg-ws-proxy.exe"))
    );
    assert_eq!(
        tg_proxy_launch(Platform::Windows, &bundle, Some(&venv), &config),
        Some((bundle.join("tg-ws-proxy.exe"), binary_args))
    );

    std::fs::remove_file(bundle.join("tg-ws-proxy")).unwrap();
    std::fs::remove_file(bundle.join("tg-ws-proxy.exe")).unwrap();
    assert_eq!(
        tg_proxy_launch(Platform::Windows, &bundle, Some(&venv), &config),
        Some((
            tg_proxy_python_on(Platform::Windows, &venv),
            tg_proxy_args(&config)
        ))
    );
    assert_eq!(
        tg_proxy_launch(Platform::Linux, &bundle, Some(&empty_venv), &config),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tg_proxy_pid_matches_binary_module_and_config() {
    let root = temp_proc_dir();
    let secret = "ab".repeat(16);
    let config = tg_config(1443, &secret);

    write_cmdline(
        &root,
        "600",
        &[
            "/opt/zapret-hub/engines/tg-ws-proxy/tg-ws-proxy",
            "--host",
            "127.0.0.1",
            "--port",
            "1443",
            "--secret",
            &secret,
        ],
    );
    write_cmdline(
        &root,
        "601",
        &[
            "/venv/bin/python",
            "-m",
            "proxy.tg_ws_proxy",
            "--port",
            "1443",
            "--secret",
            &secret,
        ],
    );
    write_cmdline(
        &root,
        "602",
        &["/opt/tg-ws-proxy", "--port", "2443", "--secret", &secret],
    );
    write_cmdline(&root, "603", &["python", "-m", "http.server", "1443"]);
    std::fs::create_dir_all(root.join("604")).unwrap();
    std::fs::write(root.join("604/cmdline"), b"").unwrap();

    assert!(tg_proxy_pid_matches(&root, 600, &config));
    assert!(tg_proxy_pid_matches(&root, 601, &config));
    assert!(!tg_proxy_pid_matches(&root, 602, &config));
    assert!(!tg_proxy_pid_matches(&root, 603, &config));
    assert!(!tg_proxy_pid_matches(&root, 604, &config));
    assert!(!tg_proxy_pid_matches(&root, 605, &config));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn find_tg_proxy_matches_the_bundled_binary() {
    let root = temp_proc_dir();
    let secret = "ab".repeat(16);
    let config = tg_config(1443, &secret);
    write_cmdline(
        &root,
        "555",
        &[
            "/opt/zapret-hub/engines/tg-ws-proxy/tg-ws-proxy",
            "--host",
            "127.0.0.1",
            "--port",
            "1443",
            "--secret",
            &secret,
        ],
    );
    write_cmdline(
        &root,
        "556",
        &[
            "/opt/zapret-hub/engines/tg-ws-proxy/tg-ws-proxy-helper",
            "--port",
            "1443",
            "--secret",
            &secret,
        ],
    );

    assert_eq!(find_tg_proxy_in(&root, &config), Some(555));
    let _ = std::fs::remove_dir_all(&root);
}

fn temp_proc_dir() -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "zapret-hub-tg-proc-{}-{unique}",
        std::process::id()
    ))
}

fn write_cmdline(root: &Path, pid: &str, args: &[&str]) {
    let dir = root.join(pid);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("cmdline"), args.join("\0")).unwrap();
}

#[test]
fn windows_never_adopts_a_foreign_proxy() {
    assert!(!tg_proxy_adoptable(Platform::Windows));
    assert!(tg_proxy_adoptable(Platform::Linux));
}

#[test]
fn stop_command_kills_the_proxy_tree_on_windows() {
    let (program, args) = tg_proxy_stop_command(Platform::Windows, 42);
    assert_eq!(program, "taskkill");
    assert_eq!(args, ["/PID", "42", "/T", "/F"]);

    let (program, args) = tg_proxy_stop_command(Platform::Linux, 42);
    assert_eq!(program, "kill");
    assert_eq!(args, ["-TERM", "42"]);
}

fn tg_config(port: u16, secret: &str) -> TgProxyConfig {
    TgProxyConfig {
        host: "127.0.0.1".to_string(),
        port,
        secret: secret.to_string(),
        fake_tls_domain: String::new(),
    }
}

#[test]
fn find_tg_proxy_matches_module_port_and_secret() {
    let root = temp_proc_dir();
    let secret = "ab".repeat(16);
    let config = tg_config(1443, &secret);
    write_cmdline(
        &root,
        "111",
        &[
            "/venv/bin/python",
            "-m",
            "proxy.tg_ws_proxy",
            "--host",
            "127.0.0.1",
            "--port",
            "1443",
            "--secret",
            &secret,
        ],
    );
    write_cmdline(
        &root,
        "222",
        &[
            "python",
            "-m",
            "proxy.tg_ws_proxy",
            "--port",
            "2443",
            "--secret",
            &secret,
        ],
    );
    write_cmdline(
        &root,
        "333",
        &[
            "python",
            "-m",
            "proxy.tg_ws_proxy",
            "--port",
            "1443",
            "--secret",
            "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd",
        ],
    );

    assert_eq!(find_tg_proxy_in(&root, &config), Some(111));
    assert_eq!(
        find_tg_proxy_in(&root, &tg_config(2443, &secret)),
        Some(222)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn find_tg_proxy_ignores_unrelated_processes() {
    let root = temp_proc_dir();
    let secret = "ab".repeat(16);
    let config = tg_config(1443, &secret);
    write_cmdline(&root, "444", &["python", "-m", "http.server", "1443"]);
    write_cmdline(
        &root,
        "445",
        &["python", "script.py", "--port", "1443", "--secret", &secret],
    );
    std::fs::create_dir_all(root.join("not-a-pid")).unwrap();
    std::fs::create_dir_all(root.join("446")).unwrap();
    std::fs::write(root.join("446/cmdline"), b"").unwrap();

    assert_eq!(find_tg_proxy_in(&root, &config), None);
    let _ = std::fs::remove_dir_all(&root);
}
