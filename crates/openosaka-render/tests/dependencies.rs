//! `openosaka-render` must not depend on `openosaka-formats`.
use std::{path::Path, process::Command};

#[test]
fn render_removes_osaka_formats_dependency() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .args(["tree", "-p", "openosaka-render", "-e", "normal", "--offline"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "cargo tree failed: {}", String::from_utf8_lossy(&output.stderr));
    let tree = String::from_utf8(output.stdout).unwrap();
    assert!(tree.starts_with("openosaka-render "), "unexpected cargo tree output:\n{tree}");
    for crate_name in ["openosaka-formats", "openosaka-import"] {
        assert!(!tree.contains(crate_name), "openosaka-render's normal dependencies include {crate_name}:\n{tree}");
    }
}
