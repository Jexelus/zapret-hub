use super::common::*;
use super::*;

#[test]
fn install_root_and_engine_at_root() {
    let engine = custom_engine();
    assert_eq!(
        strategy_install_root(&engine),
        Path::new("/bundle/engines/custom/zapret-hub")
    );

    let installed = engine_at_root(&engine, Path::new("/opt/zapret2/zapret-hub"));
    assert_eq!(installed.root, Path::new("/opt/zapret2/zapret-hub"));
    assert_eq!(
        installed.binary,
        Path::new("/opt/zapret2/zapret-hub/bin/customd")
    );
}

#[test]
fn system_binary_dir_resolves_service_launch_directory() {
    // Without the system layout the bundled binary directory is used.
    assert_eq!(
        system_binary_dir(&custom_engine()),
        Path::new("/bundle/engines/custom/bin")
    );

    let root =
        std::env::temp_dir().join(format!("zapret-hub-system-bin-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("nfq2")).unwrap();
    std::fs::write(root.join("nfq2/nfqws2"), b"").unwrap();
    std::fs::write(root.join("config"), b"").unwrap();
    let engine = Engine::from_manifest(
        &format!(
            "platform = linux\nid = t\nservice = t\nprocess = t\nbinary = bin/t\nconfig = {}\n",
            root.join("config").display()
        ),
        &root,
    )
    .unwrap();

    // The launch directory is returned even when `nfqws2` is a symlink.
    let other = root.join("binaries");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("nfqws2"), b"").unwrap();
    let _ = std::fs::remove_file(root.join("nfq2/nfqws2"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(other.join("nfqws2"), root.join("nfq2/nfqws2")).unwrap();
    #[cfg(not(unix))]
    std::fs::write(root.join("nfq2/nfqws2"), b"").unwrap();
    assert_eq!(system_binary_dir(&engine), root.join("nfq2"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn write_strategy_args_writes_one_argument_per_line() {
    let dir = std::env::temp_dir().join(format!("zapret-hub-args-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let engine = custom_engine();
    let strategy = Strategy {
        id: "ok".into(),
        name: "OK".into(),
        description: String::new(),
        args: "--name=\"Domain Quic\" --filter-tcp=443".into(),
    };
    write_strategy_args(&dir, &strategy, &engine).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("ok.args")).unwrap(),
        "--name=Domain Quic\n--filter-tcp=443\n"
    );

    let unsafe_strategy = Strategy {
        id: "../escape".into(),
        ..strategy
    };
    assert!(write_strategy_args(&dir, &unsafe_strategy, &engine).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn copy_engine_runtime_copies_bin_lua_lists() {
    let root = std::env::temp_dir().join(format!("zapret-hub-runtime-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("lua")).unwrap();
    std::fs::create_dir_all(root.join("lists")).unwrap();
    std::fs::create_dir_all(root.join("strategies")).unwrap();
    std::fs::write(root.join("bin/customd"), b"bin").unwrap();
    std::fs::write(root.join("lua/helper.lua"), b"lua").unwrap();
    std::fs::write(root.join("lists/list.txt"), b"list").unwrap();

    let engine = Engine::from_manifest(
        "id = t\nservice = t\nprocess = t\nbinary = bin/customd\n",
        &root,
    )
    .unwrap();
    let dest = root.join("installed");
    let copied = copy_engine_runtime(&engine, &dest).unwrap();

    assert_eq!(copied.root, dest);
    assert_eq!(copied.binary, dest.join("bin/customd"));
    assert!(dest.join("bin/customd").is_file());
    assert!(dest.join("lua/helper.lua").is_file());
    assert!(dest.join("lists/list.txt").is_file());
    assert!(!dest.join("strategies").exists());

    let missing = Engine::from_manifest(
        "id = t\nservice = t\nprocess = t\nbinary = bin/customd\n",
        &root.join("missing"),
    )
    .unwrap();
    assert!(copy_engine_runtime(&missing, &root.join("other")).is_err());

    let _ = std::fs::remove_dir_all(&root);
}
