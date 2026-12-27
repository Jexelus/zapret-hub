use super::*;

#[test]
fn engine_manifest_resolves_relative_paths() {
    let dir = Path::new("/bundle/engines/myengine");
    let engine = Engine::from_manifest(
            "# a comment\nid = myengine\nname = \"My Engine\"\nservice = my-service\nprocess = myd\nbinary = bin/myd\nversion_args = --version -v\nconfig = conf/myd.conf\n",
            dir,
        )
        .unwrap();

    assert_eq!(engine.id, "myengine");
    assert_eq!(engine.name, "My Engine");
    assert_eq!(engine.service, "my-service");
    assert_eq!(engine.process, "myd");
    assert_eq!(engine.binary, dir.join("bin/myd"));
    assert_eq!(engine.config, dir.join("conf/myd.conf"));
    assert_eq!(engine.version_args, vec!["--version", "-v"]);
}

#[test]
fn engine_manifest_keeps_absolute_paths_and_defaults() {
    let dir = Path::new("/bundle/engines/other");
    let engine = Engine::from_manifest(
            "id = other\nservice = other\nprocess = otherd\nbinary = /usr/bin/otherd\nconfig = /etc/other.conf\n",
            dir,
        )
        .unwrap();

    assert_eq!(engine.name, "other");
    assert_eq!(engine.binary, PathBuf::from("/usr/bin/otherd"));
    assert_eq!(engine.config, PathBuf::from("/etc/other.conf"));
    assert_eq!(engine.version_args, vec!["--version"]);
}

#[test]
fn engine_manifest_reads_the_platform() {
    let dir = Path::new("/bundle/engines/test");
    let windows = Engine::from_manifest(
        "platform = windows\nid = w\nservice = zapret\nprocess = winws2.exe\nbinary = bin/winws2.exe\nversion_file = version.txt\n",
        dir,
    )
    .unwrap();
    assert_eq!(windows.platform, Platform::Windows);
    assert_eq!(windows.version_file, Some(dir.join("version.txt")));

    let linux = Engine::from_manifest(
        "platform = linux\nid = l\nservice = zapret2\nprocess = nfqws2\nbinary = bin/nfqws2\n",
        dir,
    )
    .unwrap();
    assert_eq!(linux.platform, Platform::Linux);

    let fallback =
        Engine::from_manifest("id = f\nservice = s\nprocess = p\nbinary = b\n", dir).unwrap();
    assert_eq!(fallback.platform, Platform::current());
}

#[test]
fn system_platform_defaults_stay_separate() {
    let linux = Engine::system_zapret2();
    assert_eq!(linux.platform, Platform::Linux);
    assert_eq!(linux.process, "nfqws2");

    let windows = Engine::system_winws_at(PathBuf::from("/win/zapret"));
    assert_eq!(windows.platform, Platform::Windows);
    assert_eq!(windows.service, "zapret");
    assert_eq!(windows.process, "winws2.exe");
    assert_eq!(windows.binary, Path::new("/win/zapret/bin/winws2.exe"));
}

#[test]
fn manifest_paths_expand_percent_environment_variables() {
    let path = std::env::var("PATH").unwrap_or_default();
    assert_eq!(expand_env_path("%PATH%"), path);
    assert_eq!(
        expand_env_path("%ZAPRET_HUB_MISSING_TEST_VAR%\\x"),
        "%ZAPRET_HUB_MISSING_TEST_VAR%\\x"
    );
    assert_eq!(expand_env_path("plain"), "plain");
}

#[test]
fn engine_manifest_requires_core_fields() {
    let dir = Path::new("/bundle/engines/broken");
    assert!(Engine::from_manifest("id = broken\nservice = s\nbinary = b\n", dir).is_none());
    assert!(Engine::from_manifest("", dir).is_none());
}

#[test]
fn engine_load_from_dir_reads_manifest() {
    let dir = std::env::temp_dir().join(format!("zapret-hub-engine-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("engine.conf"),
        "id = custom\nservice = custom-service\nprocess = customd\nbinary = bin/customd\n",
    )
    .unwrap();

    let engine = Engine::load_from_dir(&dir).unwrap();
    assert_eq!(engine.id, "custom");
    assert_eq!(engine.binary, dir.join("bin/customd"));
    assert_eq!(engine.config, dir.join("config"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bundle_roots_include_the_workspace_and_download_directories() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = manifest.parent().and_then(Path::parent).unwrap();
    let expected = workspace.join("engines");
    let roots = Engine::bundle_roots();

    assert!(
        roots
            .iter()
            .any(|root| root.as_path() == expected.as_path())
    );
    assert!(
        roots
            .iter()
            .any(|root| root.as_path() == engine_download_bundle_root().as_path())
    );
}

#[test]
fn engine_discover_from_finds_selected_engine() {
    let root = std::env::temp_dir().join(format!("zapret-hub-engines-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let engine_dir = root.join("custom");
    std::fs::create_dir_all(&engine_dir).unwrap();
    std::fs::write(
        engine_dir.join("engine.conf"),
        "id = custom\nservice = custom-service\nprocess = customd\nbinary = bin/customd\n",
    )
    .unwrap();

    let engine = Engine::discover_from(std::slice::from_ref(&root), "custom").unwrap();
    assert_eq!(engine.id, "custom");
    assert_eq!(engine.service, "custom-service");
    assert!(Engine::discover_from(std::slice::from_ref(&root), "missing").is_none());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn engine_discover_from_custom_path_accepts_engine_dir_and_root() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-custom-engine-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let direct = root.join("direct");
    let nested = root.join("root").join("chosen");
    std::fs::create_dir_all(&direct).unwrap();
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        direct.join("engine.conf"),
        "id = direct\nservice = direct-service\nprocess = directd\nbinary = bin/directd\n",
    )
    .unwrap();
    std::fs::write(
        nested.join("engine.conf"),
        "id = chosen\nservice = chosen-service\nprocess = chosend\nbinary = bin/chosend\n",
    )
    .unwrap();

    let engine = Engine::discover_from_path_for(&direct, "ignored").unwrap();
    assert_eq!(engine.id, "direct");
    assert_eq!(engine.root, direct);

    let engine = Engine::discover_from_path_for(&root.join("root"), "chosen").unwrap();
    assert_eq!(engine.id, "chosen");
    assert_eq!(engine.root, nested);

    // An unknown id still resolves the first engine directory with a manifest.
    let engine = Engine::discover_from_path_for(&root.join("root"), "missing").unwrap();
    assert_eq!(engine.id, "chosen");

    assert!(Engine::discover_from_path_for(&root.join("absent"), "chosen").is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn probe_uses_engine_fields() {
    let engine = Engine {
        id: "custom".into(),
        name: "Custom DPI".into(),
        service: "custom-service".into(),
        process: "customd".into(),
        binary: PathBuf::from("/opt/custom/dpi"),
        version_args: vec!["--version".into()],
        version_file: None,
        config: PathBuf::from("/opt/custom/config"),
        root: PathBuf::from("/opt/custom"),
        platform: Platform::Linux,
    };
    let runner = |program: &str, _args: &[&str]| -> Option<String> {
        match program {
            "systemctl" => Some("active\n".to_string()),
            "pgrep" => Some("77\n".to_string()),
            "/opt/custom/dpi" => Some("custom v9\n".to_string()),
            "date" => Some("12:00:00\n".to_string()),
            _ => None,
        }
    };

    let status = ZapretStatus::probe(&runner, &engine);
    assert!(status.active);
    assert_eq!(status.pid, Some(77));
    assert_eq!(status.version, "custom v9");
    assert_eq!(status.config, "/opt/custom/config");
    assert_eq!(
        status.pid_label("customd", Language::English),
        "customd · pid 77"
    );
}
