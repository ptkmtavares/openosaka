//! Links the checked-in Windows icon resource into the executable without a build-time resource compiler.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let resource = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/openosaka.res");
        println!("cargo:rerun-if-changed={resource}");
        println!("cargo:rustc-link-arg-bin=openosaka={resource}");
        println!("cargo:rustc-link-arg-bin=openosaka-launcher={resource}");
        println!("cargo:rustc-link-arg-bin=openosaka-wallpaper-launcher={resource}");
    }
}
