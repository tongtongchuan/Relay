fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // Tauri omits bundle.linux from the runtime config. Compile the same
        // destination into Relay that both installers use for the official files.
        let config: serde_json::Value =
            serde_json::from_str(include_str!("tauri.linux.conf.json")).unwrap();
        let linux = &config["bundle"]["linux"];
        let destination = |format: &str| {
            linux[format]["files"]
                .as_object()
                .unwrap()
                .iter()
                .find(|(_, source)| *source == "resources/codex")
                .and_then(|(path, _)| path.strip_prefix("/usr/"))
                .expect("bundle resources/codex under /usr/")
        };
        let dir = destination("deb");
        assert_eq!(dir, destination("appimage"), "Codex destinations differ");
        println!("cargo:rustc-env=RELAY_CODEX_DIR={dir}");
    }
    tauri_build::build()
}
