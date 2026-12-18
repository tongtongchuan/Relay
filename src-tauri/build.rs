fn codex_destination<'a>(linux: &'a serde_json::Value, format: &str) -> &'a str {
    let files = linux[format]["files"]
        .as_object()
        .unwrap_or_else(|| panic!("Missing bundle.linux.{format}.files"));
    let (destination, _) = files
        .iter()
        .find(|(_, source)| *source == "resources/codex")
        .unwrap_or_else(|| panic!("Missing resources/codex in {format}"));
    destination
        .strip_prefix("/usr/")
        .unwrap_or_else(|| panic!("Expected {format} Codex destination under /usr/"))
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // Tauri omits bundle.linux from the runtime config. Compile the same
        // destination into Relay that both installers use for the official files.
        let config: serde_json::Value =
            serde_json::from_str(include_str!("tauri.linux.conf.json")).unwrap();
        let linux = &config["bundle"]["linux"];
        let dir = codex_destination(linux, "deb");
        assert_eq!(
            dir,
            codex_destination(linux, "appimage"),
            "Codex destinations differ"
        );
        println!("cargo:rustc-env=RELAY_CODEX_DIR={dir}");
    }
    tauri_build::build()
}
