use super::*;

#[test]
fn host_lists_are_discovered_and_edited() {
    let root = std::env::temp_dir().join(format!("zapret-hub-hosts-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("lists");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.txt"), "1.1.1.1\n").unwrap();
    std::fs::write(dir.join("a.txt"), "# comment\none\ntwo\n\n").unwrap();
    std::fs::write(dir.join("notes.md"), "ignored\n").unwrap();

    let engine =
        Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root).unwrap();

    assert_eq!(host_list_dir(&engine), dir);
    let lists = discover_host_lists(&engine);
    let names: Vec<&str> = lists.iter().map(|list| list.name.as_str()).collect();
    assert_eq!(names, vec!["a.txt", "b.txt"]);
    assert_eq!(lists[0].lines, 3);

    write_host_list(&lists[0].path, "z\n").unwrap();
    assert_eq!(read_host_list(&lists[0].path).unwrap(), "z\n");
    assert!(!dir.join("a.txt.zapret-hub.tmp").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mirror_host_list_updates_installed_runtime() {
    let root = std::env::temp_dir().join(format!("zapret-hub-mirror-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("lists")).unwrap();
    std::fs::create_dir_all(root.join("zapret-hub/lists")).unwrap();
    std::fs::write(root.join("lists/list-general.txt"), "old\n").unwrap();
    std::fs::write(root.join("zapret-hub/lists/list-general.txt"), "old\n").unwrap();
    let engine = Engine::from_manifest(
        &format!(
            "id = t\nservice = t\nprocess = t\nbinary = bin/t\nconfig = {}\n",
            root.join("config").display()
        ),
        &root,
    )
    .unwrap();

    let mirrored =
        mirror_host_list(&engine, &root.join("lists/list-general.txt"), "new\n").unwrap();
    assert_eq!(
        mirrored.as_deref(),
        Some(root.join("zapret-hub/lists/list-general.txt").as_path())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("zapret-hub/lists/list-general.txt")).unwrap(),
        "new\n"
    );

    let outside = root.join("outside.txt");
    std::fs::write(&outside, "x\n").unwrap();
    assert_eq!(mirror_host_list(&engine, &outside, "x\n").unwrap(), None);

    std::fs::remove_dir_all(root.join("zapret-hub/lists")).unwrap();
    assert_eq!(
        mirror_host_list(&engine, &root.join("lists/list-general.txt"), "x\n").unwrap(),
        None
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_list_dir_falls_back_to_ipset() {
    let root = std::env::temp_dir().join(format!("zapret-hub-ipset-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("ipset")).unwrap();

    let engine =
        Engine::from_manifest("id = t\nservice = t\nprocess = t\nbinary = bin/t\n", &root).unwrap();

    assert_eq!(host_list_dir(&engine), root.join("ipset"));
    assert!(discover_host_lists(&engine).is_empty());

    let _ = std::fs::remove_dir_all(&root);
}
