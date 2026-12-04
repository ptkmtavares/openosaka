//! Links the icon into all MSVC Windows binaries and the console-allocation manifest into the game executable.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let resource = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/openosaka.res");
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/app.manifest");
        println!("cargo:rerun-if-changed={manifest}");
        println!("cargo:rustc-link-arg-bin=openosaka=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=openosaka=/MANIFESTINPUT:{manifest}");
        println!("cargo:rerun-if-changed={resource}");
        println!("cargo:rustc-link-arg-bin=openosaka={resource}");
        println!("cargo:rustc-link-arg-bin=openosaka-launcher={resource}");
        println!("cargo:rustc-link-arg-bin=openosaka-wallpaper-launcher={resource}");
    }
}
