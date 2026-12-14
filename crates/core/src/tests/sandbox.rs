use super::common::*;
use super::*;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[test]
fn parse_sandbox_output_reads_probes_and_failures() {
    let text = "probe\tid\tDiscordMain\tHTTP\tOK\n\
            probe\tid\tDiscordMain\tTLS1.2\tSSL\n\
            probe\tid\tDiscordMain\tTLS1.3\tUNSUP\n\
            failed\tbad\tunrecognized option\n\
            garbage\n";
    let lines = parse_sandbox_output(text);

    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[0],
        SandboxLine::Probe(SandboxProbe {
            strategy_id: "id".into(),
            target: "DiscordMain".into(),
            protocol: CheckProtocol::Http11,
            status: CheckStatus::Ok,
        })
    );
    assert_eq!(
        lines[1],
        SandboxLine::Probe(SandboxProbe {
            strategy_id: "id".into(),
            target: "DiscordMain".into(),
            protocol: CheckProtocol::Tls12,
            status: CheckStatus::Ssl,
        })
    );
    assert_eq!(
        lines[3],
        SandboxLine::StrategyFailed {
            strategy_id: "bad".into(),
            message: "unrecognized option".into(),
        }
    );
}

#[test]
fn parse_sandbox_line_reads_streamed_results() {
    assert_eq!(
        parse_sandbox_line("probe\tid\tSite\tTLS1.3\tOK"),
        Some(SandboxLine::Probe(SandboxProbe {
            strategy_id: "id".into(),
            target: "Site".into(),
            protocol: CheckProtocol::Tls13,
            status: CheckStatus::Ok,
        }))
    );
    assert_eq!(
        parse_sandbox_line("failed\tid\tengine exited"),
        Some(SandboxLine::StrategyFailed {
            strategy_id: "id".into(),
            message: "engine exited".into(),
        })
    );
    assert_eq!(parse_sandbox_line("engine log noise"), None);
    assert_eq!(parse_sandbox_line("probe\tid\tSite"), None);
    assert_eq!(parse_sandbox_line("probe\tid\tSite\tHTTP\tBROKEN"), None);
}

#[test]
fn linux_check_runs_probes_inside_the_namespace() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("engines")
        .join("zapret2")
        .join("check")
        .join("run-strategy.sh");
    let text = std::fs::read_to_string(&script).unwrap();

    assert!(
        text.contains("ip netns exec \"$NS\" curl"),
        "the probe must run inside the throwaway namespace"
    );
    assert!(
        text.contains("ip netns exec \"$NS\" \"$NFQWS2\""),
        "the engine must run inside the namespace so it sees the NFQUEUE"
    );
    assert!(
        text.contains("host_resolve_args") && text.contains("--resolve"),
        "hostnames must be resolved on the host and pinned for curl"
    );
}

#[test]
fn prepare_sandbox_copies_engine_and_writes_inputs() {
    let root = std::env::temp_dir().join(format!("zapret-hub-sandbox-test-{}", std::process::id()));
    let work = root.join("work");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("lua")).unwrap();
    std::fs::create_dir_all(root.join("lists")).unwrap();
    std::fs::write(root.join("bin/tool"), "#!/bin/sh\n").unwrap();
    std::fs::write(root.join("lua/x.lua"), "-- lua\n").unwrap();
    std::fs::write(root.join("lists/a.txt"), "example.com\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        root.join("bin/tool"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let engine = Engine::from_manifest(
        "platform = linux\nid = t\nservice = t\nprocess = t\nbinary = bin/tool\n",
        &root,
    )
    .unwrap();
    let targets = vec![
        CheckTarget {
            name: "Site".into(),
            url: Some("https://example.com".into()),
            ping: Some("example.com".into()),
        },
        CheckTarget {
            name: "Ping only".into(),
            url: None,
            ping: Some("1.1.1.1".into()),
        },
    ];
    let strategies = vec![
        Strategy {
            id: "ok".into(),
            name: "OK".into(),
            description: String::new(),
            args: "--lua-init=@<LUA>/x.lua --hostlist=<LISTS>/a.txt --name=\"Domain Quic\"".into(),
        },
        Strategy {
            id: "../evil".into(),
            name: "Evil".into(),
            description: String::new(),
            args: "--new".into(),
        },
    ];

    std::fs::create_dir_all(&work).unwrap();
    let inputs = prepare_sandbox(&engine, &strategies, &targets, &work).unwrap();

    assert_eq!(inputs.strategy_ids, vec!["ok"]);
    assert!(inputs.engine.binary.ends_with("engine/bin/tool"));
    assert!(inputs.engine.binary.exists());
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(&inputs.engine.binary)
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0);
    }

    let targets_text = std::fs::read_to_string(work.join("targets.tsv")).unwrap();
    assert_eq!(targets_text, "Site\thttps://example.com\n");
    assert_eq!(
        std::fs::read_to_string(work.join("order.txt")).unwrap(),
        "ok\n"
    );
    let args = std::fs::read_to_string(work.join("ok.args")).unwrap();
    assert!(args.contains(&format!("engine{}lua/x.lua", std::path::MAIN_SEPARATOR)));
    assert!(args.contains(&format!("engine{}lists/a.txt", std::path::MAIN_SEPARATOR)));
    assert!(args.lines().any(|line| line == "--name=Domain Quic"));
    assert!(!work.join("../evil.args").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prepare_windows_check_writes_targets_and_expanded_args() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-sandbox-windows-inputs-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let engine = Engine::system_winws_at(root.clone());
    let strategies = vec![strategy("win")];
    let targets = vec![CheckTarget {
        name: "Site".into(),
        url: Some("https://example.com".into()),
        ping: None,
    }];
    let dir = root.join("work");

    let inputs = prepare_windows_check(&engine, &strategies, &targets, &dir).unwrap();
    assert_eq!(inputs.strategy_ids, vec!["win"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("order.txt")).unwrap(),
        "win\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("targets.tsv")).unwrap(),
        "Site\thttps://example.com\n"
    );
    let args = std::fs::read_to_string(dir.join("win.args")).unwrap();
    assert!(args.contains("--filter-tcp=443"));
    assert!(args.contains("--lua-desync=fake"));

    let (program, command) = windows_check_command(&engine, &dir, 7);
    assert_eq!(program, "powershell.exe");
    assert!(command.contains(&"-File".to_string()));
    assert!(command.contains(&"-WorkDir".to_string()));
    assert!(command.contains(&dir.to_string_lossy().into_owned()));
    assert!(command.contains(&"7".to_string()));
    assert!(command.contains(&"zapret".to_string()));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prepare_windows_check_rejects_linux_engines() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-sandbox-windows-linux-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let engine = custom_engine();
    let error = prepare_windows_check(&engine, &[], &[], &root).unwrap_err();
    assert!(error.contains("Windows engine"));
    assert!(!root.exists());
}

#[test]
fn run_windows_check_reads_the_results_file() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-sandbox-windows-run-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("results.tsv"),
        "\u{feff}probe\twin\tSite\tHTTP\tOK\nprobe\twin\tSite\tTLS1.2\tSSL\n",
    )
    .unwrap();
    let engine = Engine::system_winws_at(root.clone());
    let runner = successful_runner();

    let lines = run_windows_check(&runner, &engine, &root).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(runner.calls.borrow()[0].0, "powershell.exe");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn run_windows_check_surfaces_script_level_failures() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-sandbox-windows-script-fail-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("results.tsv"), "failed\t*\taccess is denied\n").unwrap();
    let engine = Engine::system_winws_at(root.clone());
    let runner = successful_runner();

    let error = run_windows_check(&runner, &engine, &root).unwrap_err();
    assert!(error.contains("access is denied"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn run_windows_check_reports_elevation_failures() {
    let root = std::env::temp_dir().join(format!(
        "zapret-hub-sandbox-windows-fail-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let engine = Engine::system_winws_at(root.clone());
    let runner = failing_runner("Access is denied.");

    let error = run_windows_check(&runner, &engine, &root).unwrap_err();
    assert!(error.contains("administrator"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prepare_sandbox_rejects_windows_engines() {
    let root =
        std::env::temp_dir().join(format!("zapret-hub-sandbox-windows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let engine = Engine::system_winws_at(root.clone());
    let error = prepare_sandbox(&engine, &[], &[], &root.join("work")).unwrap_err();

    assert!(error.contains("only supported on Linux"));
    assert!(!root.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prepare_sandbox_rejects_missing_pieces() {
    let root = std::env::temp_dir().join(format!("zapret-hub-sandbox-err-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let engine = Engine::from_manifest(
        "platform = linux\nid = t\nservice = t\nprocess = t\nbinary = bin/t\n",
        &root,
    )
    .unwrap();
    let target = CheckTarget {
        name: "Site".into(),
        url: Some("https://example.com".into()),
        ping: None,
    };
    let strategy = strategy("ok");

    assert_eq!(
        prepare_sandbox(
            &engine,
            std::slice::from_ref(&strategy),
            &[target],
            &root.join("w")
        )
        .unwrap_err(),
        "isolated checks need the bundled engine layout (bin/)"
    );

    std::fs::create_dir_all(root.join("bin")).unwrap();
    let ping_only = CheckTarget {
        name: "Ping".into(),
        url: None,
        ping: Some("1.1.1.1".into()),
    };
    assert_eq!(
        prepare_sandbox(&engine, &[strategy], &[ping_only], &root.join("w2")).unwrap_err(),
        "no URL targets to check"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn parse_apply_output_reads_success_and_error() {
    let outcome =
        parse_apply_output("noise line\napplied\tflowseal-general\t/opt/zapret2/config.bak\n")
            .unwrap();
    assert_eq!(outcome.strategy_id, "flowseal-general");
    assert_eq!(outcome.backup, Path::new("/opt/zapret2/config.bak"));

    assert_eq!(
        parse_apply_output("error\tstrategy validation failed\n").unwrap_err(),
        "strategy validation failed"
    );
    assert_eq!(parse_apply_output("error\n").unwrap_err(), "apply failed");
    assert_eq!(
        parse_apply_output("applied\t\t\n").unwrap_err(),
        "apply output is missing the strategy id"
    );
    assert_eq!(
        parse_apply_output("nothing useful").unwrap_err(),
        "apply script produced no result"
    );
}
