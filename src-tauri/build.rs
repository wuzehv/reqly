fn main() {
    tauri_build::build();
    // The Windows MCP integration test also needs Tauri's Common Controls v6 manifest.
    if std::env::var("TARGET").unwrap().ends_with("windows-msvc") {
        println!(
            "cargo:rustc-link-search=native={}",
            std::env::var("OUT_DIR").unwrap()
        );
    }
}
