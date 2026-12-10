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
        config: PathBuf::from("/opt/zapret2/config"),
        root,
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
        }
    );
    assert!(!state.is_complete());

    std::fs::write(units.join("custom-service.service"), b"").unwrap();
    assert!(system_install_state_at(&engine, &binary_dir, &config, &unit_dirs).is_complete());

    std::fs::remove_file(binary_dir.join("nfqws2")).unwrap();
    assert!(!system_install_state_at(&engine, &binary_dir, &config, &unit_dirs).is_complete());
    let _ = std::fs::remove_dir_all(&root);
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
    assert!(text.contains("/opt/zapret2/zapret-hub/lua/blobs.lua"));
    assert!(text.contains("/opt/zapret2/zapret-hub/lists/list-general.txt"));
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
