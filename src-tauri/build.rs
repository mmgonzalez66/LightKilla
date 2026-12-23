/// Órdenes de la app (las de `generate_handler!` en `src/lib.rs`). Declararlas crea un permiso
/// `allow-<orden>` para cada una, y la ventana solo puede usar las que le concede
/// `capabilities/default.json`. Una prueba de `lib.rs` comprueba que las tres listas coinciden.
const COMMANDS: &[&str] = &[
    "get_state",
    "apply_looks",
    "read_ram",
    "rename_light",
    "hide_light",
    "open_driver_site",
    "get_update",
    "check_update",
    "refresh_update",
    "install_update",
    "set_auto_update",
    "restart_app",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("error en tauri-build");
}
