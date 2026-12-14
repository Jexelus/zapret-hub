use super::common::*;
use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "zapret-hub-install-{name}-{}-{unique}",
        std::process::id()
    ))
}

fn bundle_engine(root: PathBuf) -> Engine {
    Engine {
        id: "zapret2".to_string(),
        name: "zapret2".to_string(),
        service: "zapret2".to_string(),
        process: "nfqws2".to_string(),
        binary: root.join("bin").join("nfqws2"),
        version_args: vec!["--version".to_string()],
        version_file: None,
        config: PathBuf::from("/opt/zapret2/config"),
        root,
        platform: Platform::Linux,
    }
}

#[test]
fn system_install_state_detects_every_part() {
    let root = temp_dir("state");
    let binary_dir = root.join("nfq2");
    let config = root.join("config");
    let units = root.join("units");
    std::fs::create_dir_all(&binary_dir).unwrap();
    std::fs::create_dir_all(&units).unwrap();
    std::fs::write(binary_dir.join("nfqws2"), b"").unwrap();
    std::fs::write(&config, b"").unwrap();

    let engine = custom_engine();
    let unit_dirs = vec![units.clone()];
    let state = system_install_state_at(&engine, &binary_dir, &config, &unit_dirs);
    assert_eq!(
        state,
        SystemInstall {
            binary: true,
            config: true,
            unit: false,
            ipset_helpers: false,
        }
    );
    assert!(!state.is_complete());

    // A unit alone is not enough: the firewall helpers must be present too.
    std::fs::write(units.join("custom-service.service"), b"").unwrap();
    assert!(!system_install_state_at(&engine, &binary_dir, &config, &unit_dirs).is_complete());

    let ipset = root.join("ipset");
    std::fs::create_dir_all(&ipset).unwrap();
    std::fs::write(ipset.join("create_ipset.sh"), b"#!/bin/sh\n").unwrap();
    assert!(system_install_state_at(&engine, &binary_dir, &config, &unit_dirs).is_complete());

    std::fs::remove_file(binary_dir.join("nfqws2")).unwrap();
    assert!(!system_install_state_at(&engine, &binary_dir, &config, &unit_dirs).is_complete());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bundled_install_assets_include_ipset_helpers() {
    let install = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2")
        .join("install")
        .join("ipset");

    for name in ["create_ipset.sh", "def.sh"] {
        let path = install.join(name);
        assert!(path.is_file(), "missing bundled asset: {}", path.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0, "{} is not executable", path.display());
        }
    }
}

#[test]
fn default_install_args_point_at_the_persistent_root() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2");
    let engine = bundle_engine(root);
    let dir = temp_dir("args");

    let args = write_default_strategy_args(&engine, &dir).unwrap();
    assert_eq!(
        args.file_name().and_then(|name| name.to_str()),
        Some("flowseal-general-alt.args")
    );
    let text = std::fs::read_to_string(&args).unwrap();
    let installed = strategy_install_root(&engine);
    assert!(text.contains(&format!("@{}/blobs.lua", installed.join("lua").display())));
    assert!(text.contains(&format!(
        "--hostlist={}",
        installed.join("lists/list-general.txt").display()
    )));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_runs_the_script_through_sudo() {
    let root = temp_dir("engine");
    std::fs::create_dir_all(root.join("install")).unwrap();
    let script = root.join("install").join("install.sh");
    std::fs::write(&script, b"#!/bin/sh\n").unwrap();
    let engine = bundle_engine(root.clone());
    let args = root.join("default.args");
    std::fs::write(&args, b"--filter-tcp=443\n").unwrap();

    let runner = successful_runner();
    assert_eq!(install_zapret2(&runner, &engine, &args).unwrap(), "");

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "sudo");
    assert_eq!(calls[0].1[0], "-n");
    assert_eq!(calls[0].1[1], "/bin/sh");
    assert_eq!(calls[0].1[2], script.to_string_lossy());
    assert_eq!(calls[0].1[4], "/opt/zapret2");
    assert_eq!(calls[0].1[8], args.to_string_lossy());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn install_falls_back_to_pkexec_and_reports_failures() {
    let root = temp_dir("fallback");
    std::fs::create_dir_all(root.join("install")).unwrap();
    std::fs::write(root.join("install").join("install.sh"), b"#!/bin/sh\n").unwrap();
    let engine = bundle_engine(root.clone());
    let args = root.join("default.args");
    std::fs::write(&args, b"--filter-tcp=443\n").unwrap();

    let runner = failing_runner("access denied");
    let error = install_zapret2(&runner, &engine, &args).unwrap_err();
    assert!(error.contains("polkit"));

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "sudo");
    assert_eq!(calls[1].0, "pkexec");
    assert_eq!(calls[1].1[0], "/bin/sh");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn windows_install_state_checks_binary_strategy_and_windivert_files() {
    let root = temp_dir("windows-state");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let engine = Engine::system_winws_at(root.clone());

    let missing = windows_install_state(&engine);
    assert!(!missing.binary && !missing.config && !missing.unit);
    assert!(
        missing.ipset_helpers,
        "ipset helpers do not apply to Windows"
    );
    assert!(
        !missing.is_complete(),
        "missing files must not count as installed"
    );

    std::fs::write(bin.join("winws2.exe"), b"").unwrap();
    assert!(windows_install_state(&engine).binary);
    assert!(!windows_install_state(&engine).is_complete());

    std::fs::write(bin.join("WinDivert.dll"), b"").unwrap();
    assert!(!windows_install_state(&engine).unit);
    std::fs::write(bin.join("WinDivert64.sys"), b"").unwrap();
    assert!(windows_install_state(&engine).unit);
    assert!(!windows_install_state(&engine).is_complete());

    std::fs::write(&engine.config, b"--wf-tcp-out=80\n").unwrap();
    assert!(windows_install_state(&engine).is_complete());

    let _ = std::fs::remove_dir_all(&root);
}

fn windows_bundle(root: &Path) -> Engine {
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("strategies")).unwrap();
    std::fs::write(root.join("bin/winws2.exe"), b"").unwrap();
    std::fs::write(root.join("bin/WinDivert.dll"), b"").unwrap();
    std::fs::write(root.join("bin/WinDivert64.sys"), b"").unwrap();
    std::fs::write(
        root.join("strategies/flowseal-general-alt.strategy"),
        "id = flowseal-general-alt\nname = Test preset\nargs = --wf-tcp-out=80,443 --wf-udp-out=443 --name=\"Domain Quic\" --lua-init=@<LUA>/blobs.lua\n",
    )
    .unwrap();
    Engine::system_winws_at(root.to_path_buf())
}

struct WindowsRunner {
    calls: RefCell<Vec<(String, Vec<String>)>>,
    service_exists: bool,
    elevated_success: bool,
}

impl WindowsRunner {
    fn new(service_exists: bool, elevated_success: bool) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            service_exists,
            elevated_success,
        }
    }
}

impl CommandRunner for WindowsRunner {
    fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
        Some(String::new())
    }

    fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
        self.calls.borrow_mut().push((
            program.to_string(),
            args.iter().map(|arg| arg.to_string()).collect(),
        ));
        let query = program == "sc.exe" && args.first() == Some(&"query");
        let success = if query {
            self.service_exists
        } else {
            self.elevated_success
        };
        CommandOutcome {
            success,
            stderr: if success {
                String::new()
            } else {
                "Access is denied.".to_string()
            },
            ..Default::default()
        }
    }
}

#[test]
fn installed_default_windows_strategy_is_recognized() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2-windows");
    let mut engine = Engine::load_from_dir(&root).unwrap();
    let dir = temp_dir("active-strategy");
    std::fs::create_dir_all(&dir).unwrap();
    engine.config = dir.join("strategy.args");

    let strategy = default_install_strategy(&engine).unwrap();
    write_strategy_args_file(&engine.config, &strategy, &engine).unwrap();
    let strategies = load_strategies(&engine.strategy_dir());
    let active = read_active_strategy(&engine, &strategies).unwrap();

    assert_eq!(
        active.matched.as_deref(),
        Some(strategy.id.as_str()),
        "the record written by the installer must match the preset"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn windows_bundle_builds_an_expanded_service_command_line() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2-windows");
    let engine = Engine::load_from_dir(&root).unwrap();
    let strategy = default_install_strategy(&engine).unwrap();
    let args = windows_strategy_args(&engine, &strategy).unwrap();
    let line = windows_service_command_line(&engine.binary, &args);

    assert!(line.contains("--wf-tcp-out=80,443,2053,2083,2087,2096,8443"));
    assert!(line.contains("--wf-udp-out=443,19294-19344,50000-50100"));
    assert!(line.contains("winws2.exe"));
    assert!(line.contains("lua\\blobs.lua") || line.contains("lua/blobs.lua"));
    assert!(line.contains("\"--name=Domain Quic\""));
}

#[test]
fn windows_service_command_line_quotes_arguments_with_spaces() {
    let line = windows_service_command_line(
        Path::new(r"C:\Program Files\zapret\bin\winws2.exe"),
        &[
            "--wf-tcp-out=80,443".to_string(),
            "--name=Domain Quic".to_string(),
        ],
    );
    assert_eq!(
        line,
        r#""C:\Program Files\zapret\bin\winws2.exe" --wf-tcp-out=80,443 "--name=Domain Quic""#
    );

    let trailing = windows_service_command_line(Path::new(r"C:\Program Files\zapret\bin\"), &[]);
    assert_eq!(trailing, r#""C:\Program Files\zapret\bin\\""#);

    let create = windows_service_update_script("zapret", "winws2.exe --x=1", true);
    assert!(
        create.contains(
            "create zapret binPath= 'winws2.exe --x=1' DisplayName= 'zapret' start= auto"
        )
    );
    assert!(create.contains("net stop zapret >$null 2>&1; net start zapret"));
    assert!(
        !create.contains("$ErrorActionPreference"),
        "native net stop stderr must not become a terminating error"
    );

    let update = windows_service_update_script("zapret", "winws2.exe --x=2", false);
    assert!(update.contains("config zapret binPath= 'winws2.exe --x=2'"));
    assert!(!update.contains("create zapret"));
}

#[test]
fn windows_service_script_escapes_quotes_for_native_arguments() {
    let line = windows_service_command_line(
        Path::new(r"C:\zapret\bin\winws2.exe"),
        &[
            "--name=Domain Quic".to_string(),
            "--wf-tcp-out=80".to_string(),
        ],
    );
    let script = windows_service_update_script("zapret", &line, true);

    assert!(
        script.contains(r#"\"--name=Domain Quic\" --wf-tcp-out=80"#),
        "PowerShell 5.1 needs escaped quotes for sc.exe: {script}"
    );
}

/// Extracts and decodes the `-EncodedCommand` payload from the outer script.
fn encoded_payload(script: &str) -> String {
    let marker = "'-EncodedCommand'";
    let start = script.find(marker).expect("encoded command marker") + marker.len();
    let rest = script[start..].trim_start();
    let rest = rest
        .strip_prefix(',')
        .expect("comma before payload")
        .trim_start();
    let rest = rest.strip_prefix('\'').expect("opening quote");
    let end = rest.find('\'').expect("closing quote");
    let encoded = &rest[..end];

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in encoded.bytes() {
        if byte == b'=' {
            break;
        }
        let value = ALPHABET
            .iter()
            .position(|&candidate| candidate == byte)
            .expect("base64 alphabet") as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16_lossy(&units)
}

#[test]
fn windows_install_creates_the_service_and_writes_the_strategy_record() {
    let root = temp_dir("windows-install");
    let engine = windows_bundle(&root);
    let runner = WindowsRunner::new(false, true);

    let id = install_windows_zapret2(&runner, &engine).unwrap();
    assert_eq!(id, "flowseal-general-alt");

    let record = std::fs::read_to_string(&engine.config).unwrap();
    assert!(record.contains("--wf-tcp-out=80,443"));
    assert!(record.contains("--wf-udp-out=443"));
    let strategies = load_strategies(&engine.strategy_dir());
    assert_eq!(
        read_active_strategy(&engine, &strategies).and_then(|active| active.matched),
        Some(id)
    );

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "sc.exe");
    assert_eq!(calls[0].1, vec!["query", "zapret"]);
    assert_eq!(calls[1].0, "powershell.exe");
    let script = calls[1].1.last().unwrap();
    let inner = encoded_payload(script);
    assert!(inner.contains("create zapret binPath="));
    assert!(inner.contains("start= auto"));
    assert!(inner.contains("net start zapret"));
    assert!(inner.contains("winws2.exe"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn windows_apply_updates_the_existing_service() {
    let root = temp_dir("windows-apply");
    let engine = windows_bundle(&root);
    std::fs::write(&engine.config, "old args\n").unwrap();
    let strategies = load_strategies(&engine.strategy_dir());
    let strategy = strategies.first().unwrap();
    let runner = WindowsRunner::new(true, true);

    let id = apply_windows_strategy(&runner, &engine, strategy).unwrap();
    assert_eq!(id, "flowseal-general-alt");
    assert_eq!(
        read_active_strategy(&engine, &strategies).and_then(|active| active.matched),
        Some(id)
    );

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].0, "powershell.exe");
    let script = calls[1].1.last().unwrap();
    let inner = encoded_payload(script);
    assert!(inner.contains("config zapret binPath="));
    assert!(!inner.contains("create zapret"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn windows_apply_restores_the_record_when_elevation_fails() {
    let root = temp_dir("windows-apply-fail");
    let engine = windows_bundle(&root);
    std::fs::write(&engine.config, "old args\n").unwrap();
    let strategies = load_strategies(&engine.strategy_dir());
    let strategy = strategies.first().unwrap();
    let runner = WindowsRunner::new(true, false);

    let error = apply_windows_strategy(&runner, &engine, strategy).unwrap_err();
    assert!(error.contains("administrator"));
    assert_eq!(
        std::fs::read_to_string(&engine.config).unwrap(),
        "old args\n"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn windows_install_copies_the_temporary_bundle_into_the_install_root() {
    let source_root = temp_dir("windows-copy-source");
    let target_root = temp_dir("windows-copy-target");
    let config = temp_dir("windows-copy-config").join("strategy.args");
    let source = windows_bundle(&source_root);
    let target = windows_installed_engine_at(&target_root, &config);
    let runner = WindowsRunner::new(false, true);

    let id = install_windows_bundle(&runner, &source, &target).unwrap();
    assert_eq!(id, "flowseal-general-alt");
    assert!(config.is_file());

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "sc.exe");
    let script = encoded_payload(calls[1].1.last().unwrap());
    let source_text = source_root.to_string_lossy().into_owned();
    let target_text = target_root.to_string_lossy().into_owned();
    let binary_text = target.binary.to_string_lossy().into_owned();
    assert!(
        script.contains("Copy-Item"),
        "bundle must be copied: {script}"
    );
    assert!(script.contains(source_text.as_str()));
    assert!(script.contains(target_text.as_str()));
    assert!(script.contains(binary_text.as_str()));
    assert!(script.contains("create zapret binPath="));
    assert!(
        script.contains("net stop zapret"),
        "the running service must be stopped before replacing its files"
    );

    let _ = std::fs::remove_dir_all(&source_root);
    let _ = std::fs::remove_dir_all(&target_root);
    let _ = std::fs::remove_dir_all(config.parent().unwrap());
}

#[test]
fn windows_install_skips_the_copy_for_an_installed_layout() {
    let root = temp_dir("windows-in-place");
    let engine = windows_bundle(&root);
    let runner = WindowsRunner::new(false, true);

    let id = install_windows_zapret2(&runner, &engine).unwrap();
    assert_eq!(id, "flowseal-general-alt");

    let calls = runner.calls.borrow();
    let script = encoded_payload(calls[1].1.last().unwrap());
    assert!(!script.contains("Copy-Item"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn engine_folders_follow_the_installed_layout() {
    let root = temp_dir("folders");
    let bundle = windows_bundle(&root);

    assert_eq!(engine_folder(&bundle, false), bundle.root);
    assert_eq!(
        strategy_folder(&bundle, false),
        bundle.root.join("strategies")
    );
    assert_eq!(engine_folder(&bundle, true), windows_install_root());
    assert_eq!(
        strategy_folder(&bundle, true),
        windows_install_root().join("strategies")
    );

    let linux = custom_engine();
    assert_eq!(engine_folder(&linux, false), linux.root);
    assert_eq!(engine_folder(&linux, true), PathBuf::from("/opt/zapret2"));
    assert_eq!(
        strategy_folder(&linux, true),
        PathBuf::from("/opt/zapret2/strategies")
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn windows_installed_engine_keeps_the_per_user_strategy_record() {
    let root = Path::new(r"C:\ProgramData\zapret");
    let config = Path::new(r"C:\Users\user\AppData\Local\zapret-hub\strategy.args");
    let engine = windows_installed_engine_at(root, config);

    assert_eq!(engine.root, root);
    assert_eq!(engine.binary, root.join("bin").join("winws2.exe"));
    assert_eq!(engine.config, config);
    assert_eq!(engine.service, "zapret");
}

#[test]
fn install_refuses_windows_engines() {
    let engine = Engine::system_winws_at(temp_dir("windows-install"));
    let runner = successful_runner();
    let error = install_zapret2(&runner, &engine, Path::new("args")).unwrap_err();

    assert!(error.contains("Windows"));
    assert!(runner.calls.borrow().is_empty());
}

#[test]
fn install_reports_a_missing_script() {
    let root = temp_dir("missing");
    std::fs::create_dir_all(&root).unwrap();
    let engine = bundle_engine(root.clone());
    let args = root.join("default.args");
    let runner = successful_runner();
    let error = install_zapret2(&runner, &engine, &args).unwrap_err();
    assert!(error.contains("install script not found"));
    assert!(runner.calls.borrow().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}
