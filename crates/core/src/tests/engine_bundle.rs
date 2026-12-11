use super::common::*;
use super::*;

use std::cell::Cell;

fn temp_dir(name: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "zapret-hub-bundle-{name}-{}-{unique}",
        std::process::id()
    ))
}

#[test]
fn engine_bundle_assets_match_the_release_layout() {
    assert_eq!(
        engine_bundle_asset(Platform::Linux, "0.4.0"),
        "zapret-hub-0.4.0-engines-linux-x86_64.tar.gz"
    );
    assert_eq!(
        engine_bundle_asset(Platform::Windows, "0.4.0"),
        "zapret-hub-0.4.0-engines-windows-x86_64.zip"
    );
    assert_eq!(
        engine_bundle_url_on(Platform::Windows, "0.4.0", "owner/repo"),
        "https://github.com/owner/repo/releases/download/v0.4.0/zapret-hub-0.4.0-engines-windows-x86_64.zip"
    );
    assert!(engine_download_bundle_root().ends_with("engines"));
}

/// Creates the archive in `curl` and the `engines/` layout in `tar`, so the
/// orchestrator can be tested without the network or a real tar.
struct BundleRunner {
    calls: RefCell<Vec<(String, Vec<String>)>>,
    fail_download: bool,
    fail_extract: bool,
    revocation_failures: Cell<usize>,
}

impl BundleRunner {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            fail_download: false,
            fail_extract: false,
            revocation_failures: Cell::new(0),
        }
    }
}

impl CommandRunner for BundleRunner {
    fn stdout(&self, _: &str, _: &[&str]) -> Option<String> {
        Some(String::new())
    }

    fn run(&self, program: &str, args: &[&str]) -> CommandOutcome {
        self.calls.borrow_mut().push((
            program.to_string(),
            args.iter().map(|arg| arg.to_string()).collect(),
        ));
        let value_after = |flag: &str| {
            args.iter()
                .position(|arg| *arg == flag)
                .and_then(|index| args.get(index + 1))
                .copied()
        };
        match program {
            "curl" => {
                if self.fail_download {
                    return CommandOutcome {
                        success: false,
                        stderr: "network unreachable".to_string(),
                        ..Default::default()
                    };
                }
                if self.revocation_failures.get() > 0 {
                    self.revocation_failures
                        .set(self.revocation_failures.get() - 1);
                    return CommandOutcome {
                        success: false,
                        stderr: "curl: (35) schannel: next InitializeSecurityContext failed: CRYPT_E_REVOCATION_OFFLINE (0x80092013)".to_string(),
                        ..Default::default()
                    };
                }
                let archive = Path::new(value_after("-o").expect("curl output path"));
                std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
                std::fs::write(archive, b"archive").unwrap();
                CommandOutcome {
                    success: true,
                    ..Default::default()
                }
            }
            "tar" => {
                if self.fail_extract {
                    return CommandOutcome {
                        success: false,
                        stderr: "corrupt archive".to_string(),
                        ..Default::default()
                    };
                }
                let dest = Path::new(value_after("-C").expect("tar destination"));
                let engine = dest.join("engines").join("zapret2");
                std::fs::create_dir_all(&engine).unwrap();
                std::fs::write(engine.join("engine.conf"), b"id = zapret2\n").unwrap();
                CommandOutcome {
                    success: true,
                    ..Default::default()
                }
            }
            _ => CommandOutcome {
                success: true,
                ..Default::default()
            },
        }
    }
}

#[test]
fn download_engine_bundle_downloads_and_extracts_into_temp() {
    let root = temp_dir("success");
    let runner = BundleRunner::new();

    let engines = download_engine_bundle_from(
        &runner,
        "https://example.test/bundle.zip",
        "bundle.zip",
        &root,
    )
    .unwrap();
    assert_eq!(engines, root.join("engines"));
    assert!(engines.join("zapret2/engine.conf").is_file());
    assert!(
        !root.join("bundle.zip").exists(),
        "the downloaded archive is removed after extraction"
    );

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "curl");
    assert_eq!(
        calls[0].1,
        vec![
            "-L".to_string(),
            "--fail".to_string(),
            "--silent".to_string(),
            "--show-error".to_string(),
            "-o".to_string(),
            root.join("bundle.zip").to_string_lossy().into_owned(),
            "https://example.test/bundle.zip".to_string(),
        ]
    );
    assert_eq!(calls[1].0, "tar");
    assert_eq!(
        calls[1].1,
        vec![
            "-xf".to_string(),
            root.join("bundle.zip").to_string_lossy().into_owned(),
            "-C".to_string(),
            root.to_string_lossy().into_owned(),
        ]
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn download_engine_bundle_reports_network_and_archive_failures() {
    let root = temp_dir("failures");

    let mut download = BundleRunner::new();
    download.fail_download = true;
    let error =
        download_engine_bundle_from(&download, "https://example.test/a.zip", "a.zip", &root)
            .unwrap_err();
    assert!(error.contains("download failed"));
    assert!(error.contains("network unreachable"));

    let mut extract = BundleRunner::new();
    extract.fail_extract = true;
    let error = download_engine_bundle_from(&extract, "https://example.test/a.zip", "a.zip", &root)
        .unwrap_err();
    assert!(error.contains("extract failed"));
    assert!(error.contains("corrupt archive"));

    let error = download_file(&extract, "  ", &root.join("a.zip")).unwrap_err();
    assert!(error.contains("URL is empty"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn download_file_retries_when_revocation_is_offline() {
    let root = temp_dir("revocation");
    let runner = BundleRunner::new();
    runner.revocation_failures.set(1);

    download_file(
        &runner,
        "https://example.test/bundle.zip",
        &root.join("bundle.zip"),
    )
    .unwrap();

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 2, "one failed attempt and one retry");
    assert!(!calls[0].1.iter().any(|arg| arg == "--ssl-no-revoke"));
    assert!(calls[1].1.iter().any(|arg| arg == "--ssl-no-revoke"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn download_file_reports_revocation_failure_when_the_retry_also_fails() {
    let root = temp_dir("revocation-failure");
    let runner = BundleRunner::new();
    runner.revocation_failures.set(2);

    let error = download_file(
        &runner,
        "https://example.test/bundle.zip",
        &root.join("bundle.zip"),
    )
    .unwrap_err();
    assert!(error.contains("download failed"));
    assert!(error.contains("CRYPT_E_REVOCATION_OFFLINE"));
    assert_eq!(runner.calls.borrow().len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn download_engine_bundle_requires_the_engines_directory() {
    let root = temp_dir("empty");
    let runner = RecordingRunner {
        outcome: CommandOutcome {
            success: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let error = download_engine_bundle_from(&runner, "https://example.test/a.zip", "a.zip", &root)
        .unwrap_err();
    assert!(error.contains("engines/ directory"));
    let _ = std::fs::remove_dir_all(&root);
}
