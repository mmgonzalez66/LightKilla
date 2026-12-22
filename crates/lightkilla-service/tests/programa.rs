//! El programa, abierto a mano en vez de por Windows. Ninguna prueba le da una orden que valga.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use lightkilla_core::service::SERVICE_EXE;
use lightkilla_core::testing::Folder;

#[test]
fn abierto_a_mano_solo_dice_que_no_hay_que_abrirlo() {
    let built = PathBuf::from(env!("CARGO_BIN_EXE_lightkilla-servicio"));
    assert_eq!(built.file_name().unwrap(), SERVICE_EXE);
    let folder = Folder::new("programa");
    let exe = folder.0.join(SERVICE_EXE);
    fs::copy(&built, &exe).unwrap();
    for args in [
        &[][..],
        &["basura"],
        &["ram", "basura"],
        &["registrar", "basura"],
        &["basura", "retirar"],
    ] {
        // Si pidiera permiso de administrador, ni siquiera se podría abrir así (error 740).
        let output = Command::new(&exe).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim_end(),
            "Este programa lo usa LightKilla: no hay que abrirlo.",
            "{args:?}"
        );
    }
    assert_eq!(folder.files(), [SERVICE_EXE]);
}

/// En sus propiedades y en el Administrador de tareas.
#[test]
fn windows_puede_ensenar_que_es() {
    let program = fs::read(env!("CARGO_BIN_EXE_lightkilla-servicio")).unwrap();
    let (pairs, _) = program.as_chunks();
    let units: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16_lossy(&units);
    for (name, value) in [
        ("FileDescription", "LightKilla: servicio"),
        ("ProductName", "LightKilla"),
        ("CompanyName", "mmgonzalez66"),
        ("LegalCopyright", "Copyright (c) 2026 mmgonzalez66"),
        ("FileVersion", env!("CARGO_PKG_VERSION")),
        ("ProductVersion", env!("CARGO_PKG_VERSION")),
    ] {
        // Va el nombre, uno o dos ceros, para que cuadre, y el valor.
        let found = ["\0", "\0\0"].map(|zeros| text.contains(&format!("{name}{zeros}{value}\0")));
        assert!(found.contains(&true), "{name}");
    }
}
