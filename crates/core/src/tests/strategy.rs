use super::common::*;
use super::*;

#[test]
fn strategy_manifest_parses_fields_with_equals_in_args() {
    let parsed = Strategy::from_manifest(
            "# bundled\nid = tls\nname = TLS only\ndescription = Handles TLS\nargs = --filter-tcp=443 --filter-l7=tls --new\n",
            "fallback",
        )
        .unwrap();

    assert_eq!(parsed.id, "tls");
    assert_eq!(parsed.name, "TLS only");
    assert_eq!(parsed.description, "Handles TLS");
    assert_eq!(parsed.args, "--filter-tcp=443 --filter-l7=tls --new");
}

#[test]
fn strategy_manifest_defaults_and_requires_args() {
    let parsed = Strategy::from_manifest("args = --new\n", "bundled").unwrap();
    assert_eq!(parsed.id, "bundled");
    assert_eq!(parsed.name, "bundled");
    assert_eq!(parsed.description, "");

    assert!(Strategy::from_manifest("id = noargs\n", "x").is_none());
    assert!(Strategy::from_manifest("args = \n", "x").is_none());
    assert!(Strategy::from_manifest("", "").is_none());
}

#[test]
fn strategy_args_preview_truncates() {
    let preset = Strategy {
        id: "x".into(),
        name: "X".into(),
        description: String::new(),
        args: "abcdef".into(),
    };

    assert_eq!(preset.args_preview(6), "abcdef");
    assert_eq!(preset.args_preview(20), "abcdef");
    assert_eq!(preset.args_preview(3), "abc…");
}

#[test]
fn load_strategies_reads_sorted_files_and_skips_invalid_ones() {
    let dir =
        std::env::temp_dir().join(format!("zapret-hub-strategies-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.strategy"), "args = --new\n").unwrap();
    std::fs::write(
        dir.join("a.strategy"),
        "id = alpha\nname = Alpha\nargs = --filter-tcp=80 --new\n",
    )
    .unwrap();
    std::fs::write(dir.join("broken.strategy"), "id = broken\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "ignored\n").unwrap();

    let strategies = load_strategies(&dir);
    let ids: Vec<&str> = strategies.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["alpha", "b"]);
    assert_eq!(strategies[0].name, "Alpha");

    assert!(load_strategies(&dir.join("missing")).is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn merge_strategies_prefers_primary_and_keeps_unique_fallbacks() {
    let merged = merge_strategies(
        vec![strategy("tls"), strategy("remote")],
        vec![strategy("tls"), strategy("bundled")],
    );
    let ids: Vec<&str> = merged.iter().map(|item| item.id.as_str()).collect();

    assert_eq!(ids, vec!["tls", "remote", "bundled"]);
}

#[test]
fn custom_strategies_dir_supports_direct_and_nested_layouts() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-custom-strategies-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let direct = root.join("direct");
    let nested = root.join("repo").join("strategies");
    std::fs::create_dir_all(&direct).unwrap();
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        direct.join("one.strategy"),
        "id = one\nname = One\nargs = --new\n",
    )
    .unwrap();
    std::fs::write(
        nested.join("two.strategy"),
        "id = two\nname = Two\nargs = --new\n",
    )
    .unwrap();

    let direct_ids: Vec<String> = load_custom_strategies(&direct)
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(direct_ids, ["one"]);

    let nested_ids: Vec<String> = load_custom_strategies(&root.join("repo"))
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(nested_ids, ["two"]);
    assert!(load_custom_strategies(&root.join("missing")).is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn merge_custom_strategies_prefers_custom_presets() {
    let mut custom = strategy("tls");
    custom.args = "--custom".to_string();
    let merged = merge_custom_strategies(
        Platform::Linux,
        vec![custom, strategy("only-custom")],
        vec![strategy("tls"), strategy("bundled")],
        vec![strategy("tls"), strategy("repo")],
    );
    let ids: Vec<&str> = merged.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["tls", "only-custom", "repo", "bundled"]);
    assert_eq!(merged[0].args, "--custom");
}

#[test]
fn merge_strategies_for_platform_prefers_bundled_on_windows() {
    let mut bundled = strategy("tls");
    bundled.args = "--wf-tcp-out=443 --new --name=bundled".to_string();
    let mut repository = strategy("tls");
    repository.args = "--new --name=repository".to_string();

    let windows = merge_strategies_for_platform(
        Platform::Windows,
        vec![bundled.clone()],
        vec![repository.clone()],
    );
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].args, bundled.args);

    let linux =
        merge_strategies_for_platform(Platform::Linux, vec![bundled], vec![repository.clone()]);
    assert_eq!(linux.len(), 1);
    assert_eq!(linux[0].args, repository.args);
}

#[test]
fn strategy_cache_root_prefers_xdg_then_home() {
    assert_eq!(
        resolve_strategy_cache_root(Some(Path::new("/xdg")), Some(Path::new("/home/u"))),
        Path::new("/xdg/zapret-hub/strategies")
    );
    assert_eq!(
        resolve_strategy_cache_root(None, Some(Path::new("/home/u"))),
        Path::new("/home/u/.cache/zapret-hub/strategies")
    );

    let fallback = resolve_strategy_cache_root(Some(Path::new("")), None);
    assert!(fallback.ends_with("zapret-hub/strategies"));
}

#[test]
fn strategy_repo_dir_is_deterministic_and_url_specific() {
    let root = Path::new("/cache");
    let first = strategy_repo_dir(root, "https://example.com/a.git");

    assert_eq!(
        first,
        strategy_repo_dir(root, " https://example.com/a.git ")
    );
    assert_ne!(first, strategy_repo_dir(root, "https://example.com/b.git"));
    assert_eq!(first.parent(), Some(root));
}

#[test]
fn fetch_strategy_repo_clones_into_a_new_checkout() {
    let runner = successful_runner();
    let dest = std::env::temp_dir().join(format!("zapret-hub-clone-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dest);

    let checkout = fetch_strategy_repo(&runner, "https://example.com/s.git", &dest).unwrap();
    assert_eq!(checkout, dest);
    assert_eq!(
        runner.calls.borrow().as_slice(),
        &[(
            "git".to_string(),
            vec![
                "clone".to_string(),
                "--depth".to_string(),
                "1".to_string(),
                "https://example.com/s.git".to_string(),
                dest.to_string_lossy().into_owned(),
            ],
        )]
    );

    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn fetch_strategy_repo_updates_an_existing_checkout() {
    let dest = std::env::temp_dir().join(format!("zapret-hub-fetch-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(dest.join(".git")).unwrap();

    let runner = successful_runner();
    fetch_strategy_repo(&runner, "https://example.com/s.git", &dest).unwrap();

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].1[0], "-C");
    assert_eq!(calls[0].1[2], "fetch");
    assert_eq!(calls[1].1[2], "reset");
    drop(calls);

    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn fetch_strategy_repo_rejects_empty_url_and_reports_git_errors() {
    let runner = successful_runner();
    assert_eq!(
        fetch_strategy_repo(&runner, "  ", Path::new("/tmp/checkout")).unwrap_err(),
        "enter a git repository URL"
    );
    assert!(runner.calls.borrow().is_empty());

    let failing = failing_runner("fatal: repository not found");
    let dest = std::env::temp_dir().join(format!("zapret-hub-fail-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dest);
    assert_eq!(
        fetch_strategy_repo(&failing, "https://example.com/missing.git", &dest).unwrap_err(),
        "fatal: repository not found"
    );
    let _ = std::fs::remove_dir_all(&dest);
}

#[test]
fn strategy_repo_search_dir_prefers_nested_strategies_directory() {
    let root = std::env::temp_dir().join(format!("zapret-hub-search-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    assert_eq!(strategy_repo_search_dir(&root), root);

    std::fs::create_dir_all(root.join("strategies")).unwrap();
    assert_eq!(strategy_repo_search_dir(&root), root.join("strategies"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn active_strategy_reads_the_windows_args_record() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-active-windows-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let engine = Engine::system_winws_at(root.clone());
    let strategy = Strategy {
        id: "win".into(),
        name: "Windows".into(),
        description: String::new(),
        args: "--wf-tcp-out=80,443 --name=\"Domain Quic\"".into(),
    };

    write_strategy_args_file(&engine.config, &strategy, &engine).unwrap();
    let active = read_active_strategy(&engine, std::slice::from_ref(&strategy)).unwrap();
    assert_eq!(active.matched.as_deref(), Some("win"));
    assert_eq!(active.name, "Windows");

    assert_eq!(parse_args_file("\n a\n b\n"), Some("a b".to_string()));
    assert_eq!(parse_args_file("\n\n"), None);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn active_strategy_matches_args_expanded_for_the_installed_engine() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let bundle_root = std::env::temp_dir().join(format!(
        "zapret-hub-active-bundle-{}-{unique}",
        std::process::id()
    ));
    let installed_root = std::env::temp_dir().join(format!(
        "zapret-hub-active-installed-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&bundle_root);
    let _ = std::fs::remove_dir_all(&installed_root);
    std::fs::create_dir_all(&bundle_root).unwrap();
    std::fs::create_dir_all(&installed_root).unwrap();

    let bundle = Engine::system_winws_at(bundle_root.clone());
    let installed = Engine::system_winws_at(installed_root.clone());
    let strategy = Strategy {
        id: "preset".into(),
        name: "Preset".into(),
        description: String::new(),
        args: "--wf-tcp-out=443 --lua-init=@<LUA>/blobs.lua".into(),
    };

    // The service record is expanded against the installed engine, while the
    // UI may be running from a downloaded bundle with a different root.
    write_strategy_args_file(&bundle.config, &strategy, &installed).unwrap();

    let matched =
        read_active_strategy_with(&bundle, Some(&installed), std::slice::from_ref(&strategy))
            .unwrap();
    assert_eq!(matched.matched.as_deref(), Some("preset"));
    assert_eq!(matched.name, "Preset");
    assert_eq!(matched.profiles, 1);

    let custom = read_active_strategy_with(&bundle, None, std::slice::from_ref(&strategy)).unwrap();
    assert_eq!(
        custom.matched, None,
        "bundle expansion alone must not hide the installed-engine record"
    );

    let _ = std::fs::remove_dir_all(&bundle_root);
    let _ = std::fs::remove_dir_all(&installed_root);
}

#[test]
fn windows_bundle_ships_winws_presets_and_runtime_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2-windows");
    let strategies = load_strategies(&root.join("strategies"));

    assert!(strategies.len() >= 24, "expected the Flowseal preset set");
    assert!(
        strategies
            .iter()
            .any(|strategy| strategy.id == DEFAULT_INSTALL_STRATEGY)
    );
    for strategy in &strategies {
        assert!(
            strategy.args.starts_with("--wf-tcp-out="),
            "{} lacks --wf-tcp-out",
            strategy.id
        );
        assert!(
            strategy.args.contains("--wf-udp-out="),
            "{} lacks --wf-udp-out",
            strategy.id
        );
    }

    let engine = Engine::load_from_dir(&root).unwrap();
    assert_eq!(engine.platform, Platform::Windows);
    assert_eq!(engine.service, "zapret");
    assert_eq!(engine.process, "winws2.exe");
    assert_eq!(engine.version_file, Some(root.join("version.txt")));
    for strategy in &strategies {
        let args = windows_strategy_args(&engine, strategy).unwrap();
        assert!(
            args.iter().any(|arg| arg.starts_with("--wf-tcp-out=")),
            "{} lost --wf-tcp-out",
            strategy.id
        );
        assert!(
            args.iter().any(|arg| arg.starts_with("--wf-udp-out=")),
            "{} lost --wf-udp-out",
            strategy.id
        );
        assert!(
            args.iter().all(|arg| !arg.trim().is_empty()),
            "{} produced an empty argument",
            strategy.id
        );
    }
    assert!(root.join("version.txt").is_file());
    assert!(root.join("bin/winws2.exe").is_file());
    assert!(root.join("bin/WinDivert.dll").is_file());
    assert!(root.join("bin/WinDivert64.sys").is_file());

    #[cfg(windows)]
    {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        assert_eq!(
            engine.config,
            local.join("zapret-hub").join("strategy.args")
        );
    }
}

#[test]
fn strategy_manifest_joins_backslash_continuations() {
    let parsed = Strategy::from_manifest(
        "id = wrapped\nargs = --filter-tcp=80 \\\n    --lua-desync=fake --new\n",
        "x",
    )
    .unwrap();

    assert_eq!(parsed.args, "--filter-tcp=80 --lua-desync=fake --new");
}

#[test]
fn strategy_expand_args_replaces_engine_placeholders() {
    let engine = custom_engine();
    let args = "--lua-init=@<LUA>/blobs.lua --hostlist=<LISTS>/g.txt --blob=<BIN>/x.bin --x=<ENGINE> <HOSTLIST> <HOSTLIST_NOAUTO>";
    let root = &engine.root;
    let hostlist = root.join("lists/list-general.txt").display().to_string();
    let expanded = format!(
        "--lua-init=@{}/blobs.lua --hostlist={}/g.txt --blob={}/x.bin --x={} --hostlist={hostlist} --hostlist={hostlist}",
        root.join("lua").display(),
        root.join("lists").display(),
        root.join("bin").display(),
        root.display(),
    );

    assert_eq!(expand_strategy_args(args, &engine), expanded);

    let strategy = Strategy {
        id: "x".into(),
        name: "X".into(),
        description: String::new(),
        args: args.into(),
    };
    assert_eq!(strategy.expand_args(&engine), expanded);
}

#[test]
fn engine_exposes_strategy_and_check_dirs() {
    let engine = Engine::default();
    assert_eq!(engine.strategy_dir(), Path::new("/opt/zapret2/strategies"));
    assert_eq!(engine.check_dir(), Path::new("/opt/zapret2/check"));
}

#[test]
fn parse_nfqws2_opt_reads_quoted_multiline_values() {
    let text = "X=1\nNFQWS2_OPT=\"\n--filter-tcp=80 --new\n--filter-tcp=443\n\"\nMODE=1\n";
    assert_eq!(
        parse_nfqws2_opt(text).unwrap(),
        "\n--filter-tcp=80 --new\n--filter-tcp=443\n"
    );
    assert_eq!(parse_nfqws2_opt("NFQWS2_OPT='a b'").unwrap(), "a b");
    assert_eq!(
        parse_nfqws2_opt("NFQWS2_OPT=plain text\n").unwrap(),
        "plain text"
    );
    assert!(parse_nfqws2_opt("nothing here").is_none());
}

#[test]
fn active_strategy_matches_preset_or_reports_custom() {
    let root = std::env::temp_dir().join(format!("zapret-hub-active-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config");
    let engine = Engine::from_manifest(
        "platform = linux\nid = t\nservice = t\nprocess = t\nbinary = bin/t\n",
        &root,
    )
    .unwrap();
    let strategies = vec![Strategy {
        id: "default".into(),
        name: "Default".into(),
        description: String::new(),
        args: "--filter-tcp=80 --new --filter-tcp=443".into(),
    }];

    std::fs::write(
        &config,
        "NFQWS2_OPT=\"\n--filter-tcp=80 --new --filter-tcp=443\n\"\n",
    )
    .unwrap();
    let active = read_active_strategy(&engine, &strategies).unwrap();
    assert_eq!(active.matched.as_deref(), Some("default"));
    assert_eq!(active.name, "Default");
    assert_eq!(active.profiles, 2);
    assert_eq!(active.label(Language::English), "Default");
    assert_eq!(active.label(Language::Russian), "Default");

    std::fs::write(&config, "NFQWS2_OPT=\"\n--filter-tcp=8080\n\"\n").unwrap();
    let custom = read_active_strategy(&engine, &strategies).unwrap();
    assert_eq!(custom.matched, None);
    assert_eq!(custom.label(Language::English), "custom · 1 profiles");
    assert_eq!(custom.label(Language::Russian), "своя · 1 профиль");
    let custom_two = ActiveStrategy {
        profiles: 2,
        ..custom.clone()
    };
    assert_eq!(custom_two.label(Language::Russian), "своя · 2 профиля");
    let custom_five = ActiveStrategy {
        profiles: 5,
        ..custom
    };
    assert_eq!(custom_five.label(Language::Russian), "своя · 5 профилей");

    std::fs::remove_file(&config).unwrap();
    assert!(read_active_strategy(&engine, &strategies).is_none());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn split_args_honours_quotes() {
    assert_eq!(split_args("a b"), vec!["a", "b"]);
    assert_eq!(split_args("   "), Vec::<String>::new());
    assert_eq!(
        split_args(r#"--name="Domain Quic" --hostlist="/a b/l.txt" ""#),
        vec!["--name=Domain Quic", "--hostlist=/a b/l.txt", ""]
    );
    assert_eq!(split_args("'one two'"), vec!["one two"]);
    assert_eq!(split_args("a\\ b"), vec!["a b"]);
    assert_eq!(
        split_args(r"--lua-init=@C:\zapret\lua\blobs.lua --name=Domain"),
        vec![r"--lua-init=@C:\zapret\lua\blobs.lua", "--name=Domain"]
    );
    assert_eq!(
        split_args(r#"--hostlist="C:\Program Files\zapret\list.txt""#),
        vec![r"--hostlist=C:\Program Files\zapret\list.txt"]
    );
}

#[test]
fn validate_strategy_runs_the_engine_in_dry_run() {
    let runner = successful_runner();
    let engine = custom_engine();
    let strategy = Strategy {
        id: "x".into(),
        name: "X".into(),
        description: String::new(),
        args: "--name=\"Domain Quic\" --filter-tcp=443".into(),
    };

    let result = validate_strategy(&runner, &engine, &strategy);
    assert!(result.ok);
    assert_eq!(result.id, "x");
    assert_eq!(result.message, "parameters verified");

    let calls = runner.calls.borrow();
    let (program, args) = &calls[0];
    assert_eq!(program, &engine.binary.to_string_lossy().into_owned());
    assert_eq!(args[0], "--dry-run");
    assert_eq!(args[1], format!("--qnum={VALIDATION_QUEUE}"));
    assert!(args.contains(&"--name=Domain Quic".to_string()));
    assert!(args.contains(&"--filter-tcp=443".to_string()));
}

#[test]
fn validate_strategy_reports_the_last_error_line() {
    let runner = failing_runner("loading\ncannot access hostlist file\n\n");
    let result = validate_strategy(&runner, &custom_engine(), &strategy("broken"));

    assert!(!result.ok);
    assert_eq!(result.message, "cannot access hostlist file");
}

#[test]
fn default_strategy_repo_points_at_the_project_repository() {
    assert_eq!(
        DEFAULT_STRATEGY_REPO,
        "https://github.com/Jexelus/zapret-hub-strategies"
    );
}

#[test]
fn bundled_strategies_are_flowseal_only() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2")
        .join("strategies");
    let strategies = load_strategies(&dir);
    assert!(!strategies.is_empty());
    assert!(
        strategies
            .iter()
            .all(|strategy| strategy.id.starts_with("flowseal-"))
    );
    assert!(
        !strategies
            .iter()
            .any(|strategy| matches!(strategy.id.as_str(), "default" | "tls-only" | "http-only"))
    );
}
