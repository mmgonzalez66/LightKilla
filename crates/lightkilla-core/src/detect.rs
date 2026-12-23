//! Qué aparatos USB admitidos hay conectados.

use std::io;

use serde::{Deserialize, Serialize};

use crate::feature::FeaturePort;
use crate::model::{Driver, LightError};
use crate::msi::{Msi, knows_connectors};
use crate::windows::{board_name, hid_entries};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Board,
    Ram,
}

/// Una interfaz USB tal como la enumera Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HidEntry {
    pub path: String,
    pub vendor: u16,
    pub product: u16,
    pub usage_page: u16,
}

/// Las interfaces que pueden ser de una placa admitida. No abre nada: la identidad se comprueba
/// después.
fn candidates(entries: &[HidEntry]) -> impl Iterator<Item = &HidEntry> {
    entries
        .iter()
        .filter(|e| (e.vendor, e.product, e.usage_page) == (0x0db0, 0x0076, 0x0001))
}

/// Un aparato que ha respondido como se esperaba.
pub struct Found {
    pub device_id: String,
    pub kind: Kind,
    pub name: String,
    pub driver: Box<dyn Driver>,
}

/// Uno que está conectado y no se ha podido abrir. Sin identificador, porque solo lo sabe él.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unopened {
    pub name: String,
    pub error: LightError,
}

/// Lo que ha dado una búsqueda.
#[derive(Default)]
pub struct Scan {
    pub found: Vec<Found>,
    pub unopened: Vec<Unopened>,
    /// Lo que hay en el PC y no se puede configurar, o no del todo. No es un fallo.
    pub unsupported: Vec<String>,
    /// Por qué no se ha podido buscar nada.
    pub failure: Option<LightError>,
}

/// Busca los aparatos USB admitidos. Solo lee.
pub fn scan() -> Scan {
    let Some(entries) = hid_entries() else {
        return Scan {
            failure: Some(LightError::Io("Windows no da la lista".into())),
            ..Scan::default()
        };
    };
    let mut scan = Scan::default();
    match open_first(&entries, open_board) {
        Ok(Some((serial, driver))) => {
            let name = board_name();
            if !knows_connectors(&serial) {
                scan.unsupported.push(unsure_connectors(&name));
            }
            scan.found.push(Found {
                device_id: format!("msi:{serial}"),
                kind: Kind::Board,
                name,
                driver: Box::new(driver),
            });
        }
        Ok(None) => scan.unsupported.push(no_board(&board_name())),
        Err(error) => scan.unopened.push(Unopened {
            name: board_name(),
            error,
        }),
    }
    scan
}

/// La placa del PC, por la BIOS, cuando ninguna interfaz es de una admitida. No dice «no es compatible»:
/// puede serlo y que Windows no vea ahora su controlador.
fn no_board(name: &str) -> String {
    format!(
        "{name}: no se ha encontrado en ella un controlador de luces compatible. LightKilla solo \
         conoce algunas placas MSI."
    )
}

/// Una placa admitida de un modelo del que no consta qué conectores tiene.
fn unsure_connectors(name: &str) -> String {
    format!(
        "{name}: LightKilla no tiene comprobados los conectores de este modelo. En la lista puede \
         faltar alguno o salir uno que la placa no tenga."
    )
}

/// Un PC tiene una sola placa, aunque ella puede tener varias interfaces candidatas: vale la primera
/// interfaz que se abra bien. Si no se abre ninguna, da el primer fallo; `None` es que ninguna es
/// compatible.
fn open_first<T>(
    entries: &[HidEntry],
    mut open: impl FnMut(&str) -> Result<T, LightError>,
) -> Result<Option<T>, LightError> {
    let mut failure = None;
    for entry in candidates(entries) {
        match open(&entry.path) {
            Ok(board) => return Ok(Some(board)),
            // No es compatible: no se enseña y ya está.
            Err(LightError::WrongDevice(_)) => {}
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    failure.map_or(Ok(None), Err)
}

/// La placa y su número de serie.
fn open_board(path: &str) -> Result<(String, Msi<FeaturePort>), LightError> {
    let port = FeaturePort::open(path)?;
    let serial = port.serial()?;
    let board = Msi::open(port, &serial)?;
    Ok((serial, board))
}

/// El aviso de un aparato que no se ha podido abrir o leer.
pub fn notice(name: &str, error: &LightError) -> String {
    format!("{name}: {error}")
}

/// Traduce un fallo de Windows. Nunca da un error que prometa que no se ha cambiado nada.
impl From<io::Error> for LightError {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            // Archivo no encontrado, no existe el aparato, aparato sin conectar.
            Some(2 | 433 | 1167) => Self::NotConnected,
            // Acceso denegado, uso compartido, ocupado.
            Some(5 | 32 | 170) => Self::Busy,
            // Se ha agotado el tiempo, según el controlador del aparato o según Windows.
            Some(121 | 1460) => Self::NotResponding,
            _ => Self::Io(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    fn entry(path: &str, vendor: u16, product: u16, usage_page: u16) -> HidEntry {
        HidEntry {
            path: path.into(),
            vendor,
            product,
            usage_page,
        }
    }

    fn paths(entries: &[HidEntry]) -> Vec<&str> {
        candidates(entries).map(|e| e.path.as_str()).collect()
    }

    #[test]
    fn en_este_pc_solo_sale_la_placa() {
        let entries = [
            entry("luces-de-otra-marca", 0x342d, 0xe51a, 0xff60),
            entry("otra-marca", 0x342d, 0xe51a, 1),
            entry("otra-marca-consumo", 0x342d, 0xe51a, 0x0c),
            entry("placa", 0x0db0, 0x0076, 1),
            entry("raton", 0x373b, 0x1278, 0xff02),
            entry("cascos", 0x046d, 0x0b1c, 0x0c),
        ];
        assert_eq!(paths(&entries), ["placa"]);
    }

    #[test]
    fn otra_pagina_modelo_o_marca_no_es_la_placa() {
        let entries = [
            entry("otra página", 0x0db0, 0x0076, 0xff00),
            entry("otro modelo", 0x0db0, 0x0077, 1),
            entry("otra marca", 0x342d, 0x0076, 1),
        ];
        assert!(paths(&entries).is_empty(), "{:?}", paths(&entries));
    }

    /// Busca una placa cuyas interfaces, «0», «1»…, dan esos resultados al abrirlas. Dice también
    /// cuáles ha abierto.
    fn search(
        results: &[Result<(), LightError>],
    ) -> (Result<Option<usize>, LightError>, Vec<usize>) {
        let mut entries = vec![entry("otra marca", 0x342d, 0x0076, 1)];
        entries.extend((0..results.len()).map(|i| entry(&i.to_string(), 0x0db0, 0x0076, 1)));
        let mut opened = Vec::new();
        let found = open_first(&entries, |path| {
            let index: usize = path.parse().unwrap();
            opened.push(index);
            results[index].clone().map(|()| index)
        });
        (found, opened)
    }

    #[test]
    fn si_una_interfaz_falla_vale_la_siguiente() {
        let got = search(&[Err(LightError::NotResponding), Ok(())]);
        assert_eq!(got, (Ok(Some(1)), vec![0, 1]));
    }

    #[test]
    fn abierta_una_las_demas_ni_se_abren() {
        assert_eq!(search(&[Ok(()), Ok(())]), (Ok(Some(0)), vec![0]));
    }

    #[test]
    fn si_no_se_abre_ninguna_hay_un_solo_aviso() {
        let got = search(&[Err(LightError::NotResponding), Err(LightError::Busy)]);
        assert_eq!(got, (Err(LightError::NotResponding), vec![0, 1]));
        // El de una interfaz que no es compatible no se enseña.
        let wrong = LightError::WrongDevice("x".into());
        let got = search(&[Err(wrong), Err(LightError::Busy)]);
        assert_eq!(got, (Err(LightError::Busy), vec![0, 1]));
    }

    #[test]
    fn si_ninguna_es_compatible_no_se_ensena_nada() {
        let wrong = || Err(LightError::WrongDevice("x".into()));
        assert_eq!(search(&[wrong(), wrong()]), (Ok(None), vec![0, 1]));
        assert_eq!(search(&[]), (Ok(None), vec![]));
    }

    #[test]
    fn lo_no_compatible_se_nombra_sin_decir_que_sea_un_fallo() {
        let text = no_board("ASUS TUF GAMING B650-PLUS");
        assert!(text.starts_with("ASUS TUF GAMING B650-PLUS: no se ha encontrado"));
        let text = unsure_connectors("MSI MAG Z790 TOMAHAWK MAX WIFI");
        assert!(text.starts_with("MSI MAG Z790 TOMAHAWK MAX WIFI: "));
        assert!(text.contains("puede faltar alguno"));
    }

    #[test]
    fn tipo_en_minusculas() {
        for (kind, text) in [(Kind::Board, "\"board\""), (Kind::Ram, "\"ram\"")] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), text);
        }
    }

    #[test]
    fn los_fallos_de_windows_no_prometen_que_no_se_ha_cambiado_nada() {
        let os = |code| LightError::from(io::Error::from_raw_os_error(code));
        for gone in [2, 433, 1167] {
            assert_eq!(os(gone), LightError::NotConnected, "{gone}");
        }
        for busy in [5, 32, 170] {
            assert_eq!(os(busy), LightError::Busy, "{busy}");
        }
        for silent in [121, 1460] {
            assert_eq!(os(silent), LightError::NotResponding, "{silent}");
        }
        for other in [io::Error::from_raw_os_error(31), io::Error::other("x")] {
            assert!(matches!(other.into(), LightError::Io(_)));
        }
    }

    #[test]
    fn el_aviso_lleva_el_nombre_y_el_fallo() {
        for error in [LightError::Busy, LightError::NotResponding] {
            assert_eq!(notice("X", &error), format!("X: {error}"));
        }
    }
}
