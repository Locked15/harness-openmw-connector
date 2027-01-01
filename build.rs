fn main() {
    println!("cargo:rerun-if-changed=native/macos");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var_os("CARGO_FEATURE_MICROPHONE").is_some()
    {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!(
            "cargo:rustc-link-arg-bin=harness=-Wl,-sectcreate,__TEXT,__info_plist,{root}/native/macos/Info.plist"
        );
        println!("cargo:rustc-link-lib=framework=AppKit");
        cc::Build::new()
            .file("native/macos/focus.m")
            .compile("harness_focus");
    }
}
