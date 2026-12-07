//! Embeds the Windows manifest for layered child windows and detached console allocation.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/app.manifest");
        println!("cargo:rustc-link-arg-bin=openosaka-wallpaper=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=openosaka-wallpaper=/MANIFESTINPUT:{manifest}");
    }
}
