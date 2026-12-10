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
fn bundle_roots_include_the_workspace_engines_directory() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = manifest.parent().and_then(Path::parent).unwrap();
    let expected = workspace.join("engines");

    assert!(
        Engine::bundle_roots()
            .iter()
            .any(|root| root.as_path() == expected.as_path())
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
fn probe_uses_engine_fields() {
    let engine = Engine {
        id: "custom".into(),
        name: "Custom DPI".into(),
        service: "custom-service".into(),
        process: "customd".into(),
        binary: PathBuf::from("/opt/custom/dpi"),
        version_args: vec!["--version".into()],
        config: PathBuf::from("/opt/custom/config"),
        root: PathBuf::from("/opt/custom"),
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
    assert_eq!(status.pid_label("customd"), "customd · pid 77");
}
