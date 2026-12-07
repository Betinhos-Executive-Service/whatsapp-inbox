//! Versão do app = a do `package.json` da raiz (o release automático sobe o PATCH lá),
//! para o app, o instalador e o updater falarem do mesmo número.

fn main() {
    println!("cargo:rerun-if-changed=../../package.json");
    let version = std::fs::read_to_string("../../package.json")
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["version"].as_str().map(String::from))
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=INBOX_VERSION={version}");
    // Manifesto do comando `bridge`: as páginas das contas vêm de 127.0.0.1, que o Tauri trata como
    // origem remota, e origem remota só chama comando do app com a permissão `allow-bridge` (capabilities/).
    let manifest = tauri_build::AppManifest::new().commands(&["bridge"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("tauri-build");
}
