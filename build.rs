use std::process::Command;

fn main() {
    // The build hash should follow commits even when no source file changed.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=.git/HEAD");
    if let Ok(head) = std::fs::read_to_string(".git/HEAD")
        && let Some(reference) = head.trim().strip_prefix("ref: ")
    {
        println!("cargo:rerun-if-changed=.git/{reference}");
    }

    let build = Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|build| !build.is_empty())
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=ZAPRET_HUB_BUILD={build}");
}
