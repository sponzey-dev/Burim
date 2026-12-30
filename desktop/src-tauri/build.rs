fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/notifications.m");
        println!("cargo:rerun-if-changed=src/app_quit.m");
        println!("cargo:rerun-if-changed=src/window_appearance.m");
        println!("cargo:rerun-if-changed=src/file_events.m");
        println!("cargo:rustc-link-lib=framework=UserNotifications");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=CoreServices");
        println!("cargo:rerun-if-changed=src/tree_trash.m");
        println!("cargo:rerun-if-changed=src/terminal_file.m");
        println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
        println!("cargo:rerun-if-changed=src/pdf_preview.m");
        println!("cargo:rustc-link-lib=framework=CoreGraphics");
        println!("cargo:rustc-link-lib=framework=ImageIO");
        cc::Build::new()
            .files([
                "src/app_quit.m",
                "src/notifications.m",
                "src/window_appearance.m",
                "src/file_events.m",
                "src/tree_trash.m",
                "src/terminal_file.m",
                "src/pdf_preview.m",
            ])
            .flag("-fobjc-arc")
            .compile("burim_macos");
    }
    tauri_build::build();
}
