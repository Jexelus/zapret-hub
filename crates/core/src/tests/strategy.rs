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
    let expanded = "--lua-init=@/bundle/engines/custom/lua/blobs.lua --hostlist=/bundle/engines/custom/lists/g.txt --blob=/bundle/engines/custom/bin/x.bin --x=/bundle/engines/custom --hostlist=/bundle/engines/custom/lists/list-general.txt --hostlist=/bundle/engines/custom/lists/list-general.txt";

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
    let engine =
        Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root).unwrap();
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
    assert_eq!(active.label(), "Default");

    std::fs::write(&config, "NFQWS2_OPT=\"\n--filter-tcp=8080\n\"\n").unwrap();
    let custom = read_active_strategy(&engine, &strategies).unwrap();
    assert_eq!(custom.matched, None);
    assert_eq!(custom.label(), "custom · 1 profiles");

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
    assert_eq!(program, "/bundle/engines/custom/bin/customd");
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
