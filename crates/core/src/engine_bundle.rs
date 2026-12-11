use crate::prelude::*;
use crate::*;

/// GitHub repository that publishes the engine bundles together with the app.
pub const ENGINE_BUNDLE_REPO: &str = "Jexelus/zapret-hub";

/// File name of the engine bundle asset for `platform` and `version`.
///
/// The bundles contain `engines/` with the DPI engine, its strategies, host
/// lists and the compiled Telegram proxy for the target platform.
pub fn engine_bundle_asset(platform: Platform, version: &str) -> String {
    match platform {
        Platform::Linux => format!("zapret-hub-{version}-engines-linux-x86_64.tar.gz"),
        Platform::Windows => format!("zapret-hub-{version}-engines-windows-x86_64.zip"),
    }
}

/// Download URL of the engine bundle for `platform` and `version`.
///
/// `ZAPRET_HUB_ENGINE_BUNDLE_URL` overrides the URL, which is useful for a
/// mirror or a local test server.
pub fn engine_bundle_url(platform: Platform, version: &str) -> String {
    std::env::var("ZAPRET_HUB_ENGINE_BUNDLE_URL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| engine_bundle_url_on(platform, version, ENGINE_BUNDLE_REPO))
}

/// [`engine_bundle_url`] for an explicit repository (`owner/name`).
pub fn engine_bundle_url_on(platform: Platform, version: &str, repo: &str) -> String {
    format!(
        "https://github.com/{repo}/releases/download/v{version}/{}",
        engine_bundle_asset(platform, version)
    )
}

/// Temporary root where downloaded runtime assets are unpacked.
pub fn engine_download_root() -> PathBuf {
    std::env::temp_dir().join("zapret-hub")
}

/// Directory that holds `engines/<id>` after the bundle is extracted.
pub fn engine_download_bundle_root() -> PathBuf {
    engine_download_root().join("engines")
}

/// Downloads the engine bundle for the current app version and unpacks it.
///
/// Returns the extracted `engines` directory. The archive is removed after a
/// successful extraction; the bundle itself stays in the temporary directory
/// and is rediscovered through [`Engine::bundle_roots`].
pub fn download_engine_bundle<R: CommandRunner>(
    runner: &R,
    platform: Platform,
    version: &str,
    dest_root: &Path,
) -> Result<PathBuf, String> {
    download_engine_bundle_from(
        runner,
        &engine_bundle_url(platform, version),
        &engine_bundle_asset(platform, version),
        dest_root,
    )
}

/// [`download_engine_bundle`] with an explicit URL and asset file name.
pub fn download_engine_bundle_from<R: CommandRunner>(
    runner: &R,
    url: &str,
    asset: &str,
    dest_root: &Path,
) -> Result<PathBuf, String> {
    let archive = dest_root.join(asset);
    download_file(runner, url, &archive)?;
    let extracted = extract_archive(runner, &archive, dest_root);
    let _ = std::fs::remove_file(&archive);
    extracted?;

    let engines = dest_root.join("engines");
    if !engines.is_dir() {
        return Err("the engine bundle has no engines/ directory".to_string());
    }
    Ok(engines)
}

/// Downloads `url` into `archive` with `curl`.
pub fn download_file<R: CommandRunner>(
    runner: &R,
    url: &str,
    archive: &Path,
) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("the engine bundle URL is empty".to_string());
    }
    if let Some(parent) = archive.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let archive = archive.to_string_lossy().into_owned();
    let outcome = runner.run(
        "curl",
        &[
            "-L",
            "--fail",
            "--silent",
            "--show-error",
            "-o",
            archive.as_str(),
            url,
        ],
    );
    if outcome.success {
        Ok(())
    } else {
        Err(format!(
            "download failed: {}",
            explain_failure(&outcome.stderr)
        ))
    }
}

/// Extracts a zip or tar archive with the platform `tar`.
///
/// Windows 10/11 ships bsdtar, which handles both `.zip` and `.tar.gz`;
/// Linux uses GNU tar for the tarball produced by the release workflow.
pub fn extract_archive<R: CommandRunner>(
    runner: &R,
    archive: &Path,
    dest: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|err| err.to_string())?;
    let archive = archive.to_string_lossy().into_owned();
    let dest = dest.to_string_lossy().into_owned();
    let outcome = runner.run("tar", &["-xf", archive.as_str(), "-C", dest.as_str()]);
    if outcome.success {
        Ok(())
    } else {
        Err(format!(
            "extract failed: {}",
            explain_failure(&outcome.stderr)
        ))
    }
}
