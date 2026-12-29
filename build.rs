//! The C++ runtime of openh264 (the streamed picture's decoder) where the system may not have one
//! (`.cargo/config.toml` keeps `cc` from asking for the shared one there).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/fonts/NotoSansCJK-Subset.otf");
    println!("cargo:rustc-check-cfg=cfg(has_cjk_subset_font)");
    if std::path::Path::new("assets/fonts/NotoSansCJK-Subset.otf").exists() {
        println!("cargo:rustc-cfg=has_cjk_subset_font");
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let args: &[&str] = match (os.as_str(), env.as_str()) {
        // A bare Alpine has no libstdc++: it goes into the program, with libgcc after it for the
        // atomics that it calls on arm64.
        ("linux", "musl") => &["-Wl,--push-state,-Bstatic", "-lstdc++", "-lgcc", "-Wl,--pop-state"],
        // The NDK's static libc++ leaves its ABI library to the program.
        ("android", _) => &["-lc++abi"],
        _ => &[],
    };
    for arg in args {
        println!("cargo:rustc-link-arg={arg}");
    }
}
