fn main() {
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/plus-keep.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = concat!(
            "APP_VERSION=",
            env!("CARGO_PKG_VERSION_MAJOR"),
            ",",
            env!("CARGO_PKG_VERSION_MINOR"),
            ",",
            env!("CARGO_PKG_VERSION_PATCH"),
            ",0",
        );
        let version_text = concat!("APP_VERSION_TEXT=", env!("CARGO_PKG_VERSION"));
        embed_resource::compile("assets/windows.rc", [version, version_text])
            .manifest_required()
            .expect("failed to embed Windows application resources");
    }
}
