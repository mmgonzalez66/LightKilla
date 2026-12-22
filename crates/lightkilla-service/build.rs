//! Lo que enseñan de este programa sus propiedades y el Administrador de tareas. La versión sale de
//! `Cargo.toml`.

fn main() {
    tauri_winres::WindowsResource::new()
        .set("FileDescription", "LightKilla: servicio")
        .set("ProductName", "LightKilla")
        .set("CompanyName", "mmgonzalez66")
        .set("LegalCopyright", "Copyright (c) 2026 mmgonzalez66")
        .compile()
        .expect("no se han podido poner los datos del programa");
}
