fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/notifications.m");
        println!("cargo:rerun-if-changed=src/app_quit.m");
        println!("cargo:rerun-if-changed=src/window_appearance.m");
        println!("cargo:rerun-if-changed=src/file_events.m");
        println!("cargo:rerun-if-changed=src/editor_undo.m");
        println!("cargo:rustc-link-lib=framework=UserNotifications");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=CoreServices");
        cc::Build::new()
            .files([
                "src/app_quit.m",
                "src/notifications.m",
                "src/window_appearance.m",
                "src/file_events.m",
                "src/editor_undo.m",
            ])
            .flag("-fobjc-arc")
            .compile("burim_macos");
    }
    tauri_build::build();
}
