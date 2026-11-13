//! Build identity for `openosaka_runtime::build_info`: the commit the binary was built from, whether the tree was modified,
//! and the target and profile. Emits `OPENOSAKA_COMMIT`, `OPENOSAKA_DIRTY`, `OPENOSAKA_TARGET` and `OPENOSAKA_PROFILE`.
//!
//! The commit is `git rev-parse --short=12 HEAD` of the checkout, else the `OPENOSAKA_BUILD_COMMIT` environment variable
//! (for builds from a source archive), else `unknown`. `OPENOSAKA_DIRTY` is `true`/`false` from `git status --porcelain`,
//! or `unknown` without git. The script reruns when the checkout's `HEAD`, its branch ref or its index change, so the
//! modified flag follows staged work only until the next index change.
use std::{path::Path, process::Command};

/// Characters of the commit hash shown by `--version`.
const COMMIT_LENGTH: &str = "--short=12";

/// Trimmed standard output of `git -C dir args..`, `None` when git fails or prints nothing.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn main() {
    println!("cargo:rerun-if-env-changed=OPENOSAKA_BUILD_COMMIT");
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from).unwrap_or_default();

    let commit = git(&manifest, &["rev-parse", COMMIT_LENGTH, "HEAD"])
        .or_else(|| std::env::var("OPENOSAKA_BUILD_COMMIT").ok().filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "unknown".to_owned());
    // `git status` prints nothing for a clean tree, so only a failed command means unknown.
    let dirty = match Command::new("git").arg("-C").arg(&manifest).args(["status", "--porcelain"]).output() {
        Ok(output) if output.status.success() => (!output.stdout.is_empty()).to_string(),
        _ => "unknown".to_owned(),
    };
    println!("cargo:rustc-env=OPENOSAKA_COMMIT={commit}");
    println!("cargo:rustc-env=OPENOSAKA_DIRTY={dirty}");
    println!("cargo:rustc-env=OPENOSAKA_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo:rustc-env=OPENOSAKA_PROFILE={}", std::env::var("PROFILE").unwrap_or_default());

    // Rebuild the identity when the commit or the index moves: HEAD, the branch ref HEAD names, and the index.
    if let Some(git_dir) = git(&manifest, &["rev-parse", "--absolute-git-dir"]) {
        let git_dir = Path::new(&git_dir);
        println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
        println!("cargo:rerun-if-changed={}", git_dir.join("index").display());
        if let Some(reference) = git(&manifest, &["symbolic-ref", "-q", "HEAD"])
            && let Some(common) = git(&manifest, &["rev-parse", "--git-common-dir"])
        {
            let common = if Path::new(&common).is_absolute() {
                Path::new(&common).to_path_buf()
            } else {
                manifest.join(&common)
            };
            println!("cargo:rerun-if-changed={}", common.join(reference).display());
        }
    }
}
