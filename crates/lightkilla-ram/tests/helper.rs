//! El módulo de PawnIO incluido y lo que se le pide. Ninguna prueba llega a usar el bus.

use lightkilla_ram::ene::RamAddr;
use lightkilla_ram::pawnio::{MODULE, Protocol, pack};
use sha2::{Digest, Sha256};

#[test]
fn el_modulo_incluido_es_el_oficial() {
    let hash: String = Sha256::digest(MODULE)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hash,
        "91f9b4b1c39e3d399ce48477a89d8f6bd3e58a2241064a4daec3a1513dff56e5"
    );
}

#[test]
fn formato_de_las_operaciones_del_bus() {
    let a = RamAddr::try_from(0x71).unwrap();
    assert_eq!(
        pack(a, false, 0x00, Protocol::Word, 0x2180),
        [0x71, 0, 0x00, 3, 0x2180, 0, 0, 0, 0]
    );
    assert_eq!(
        pack(a, false, 0x01, Protocol::ByteData, 0xAA),
        [0x71, 0, 0x01, 2, 0xAA, 0, 0, 0, 0]
    );
    assert_eq!(
        pack(a, true, 0x81, Protocol::ByteData, 0),
        [0x71, 1, 0x81, 2, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        pack(a, true, 0, Protocol::Byte, 0),
        [0x71, 1, 0, 1, 0, 0, 0, 0, 0]
    );
}
