use specta_typescript::Typescript;

fn main() {
    let bindings_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/ipc/bindings.ts");
    relay_lib::specta_builder()
        .export(Typescript::default(), &bindings_path)
        .expect("failed to export TypeScript IPC bindings");
    println!("Exported {}", bindings_path.display());
}
