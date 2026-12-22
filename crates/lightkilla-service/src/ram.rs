//! El servicio de la RAM: atiende una petición sobre sus luces y deja el resultado junto al programa.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use lightkilla_core::ram::{REPORT_FILE, RamCause, RamReport, RamRequest, nonce_text, parse_args};
use lightkilla_core::service::exit;
use lightkilla_core::settings::{RamModule, retry, write_whole};
use lightkilla_core::windows::running_game;
use lightkilla_ram::{ene, pawnio};

use crate::host::protected_exe;

/// Pasado este tiempo no se empieza con otro módulo.
const TIME_LIMIT: Duration = Duration::from_secs(15);
/// Lo más que puede durar una petición. Sobra para esperar el bus, lo de arriba y acabar el último
/// módulo: lo que tarde más es que se ha quedado parado.
pub const JOB_LIMIT: Duration = Duration::from_secs(45);

/// Acaba con [`exit::DONE`] si hay informe, aunque lo que cuente sea un fallo, y con
/// [`exit::FAILED`] si no se ha podido escribir.
pub fn serve(args: &[String]) -> u32 {
    let Some((nonce, req)) = parse_args(args) else {
        return exit::BAD_ARGS;
    };
    // Fuera de ahí, cualquiera podría cambiar el programa o el informe. No se escribe nada.
    let Some(exe) = protected_exe() else {
        return exit::UNPROTECTED;
    };
    let (cause, modules) = attend(&req);
    let report = RamReport {
        nonce: nonce_text(nonce),
        cause,
        modules,
    };
    match save(&report, &exe.with_file_name(REPORT_FILE)) {
        Ok(()) => exit::DONE,
        Err(_) => exit::FAILED,
    }
}

fn attend(req: &RamRequest) -> (RamCause, Vec<RamModule>) {
    if running_game().is_some() {
        return (RamCause::GameRunning, vec![]);
    }
    match pawnio::open() {
        Ok(mut bus) => {
            let start = Instant::now();
            ene::run(&mut bus, req, &|| start.elapsed() >= TIME_LIMIT)
        }
        Err(cause) => (cause, vec![]),
    }
}

/// Lo sustituye entero: la app no puede encontrar un informe a medias.
fn save(report: &RamReport, path: &Path) -> io::Result<()> {
    let data = serde_json::to_vec(report)?;
    retry(|| write_whole(path, &data))
}

#[cfg(test)]
mod tests {
    use std::{env, fs};

    use lightkilla_core::testing::{Folder, READING, hold_briefly};

    use super::*;

    /// Solo con órdenes que no valen: con `leer` o `poner` tocaría la RAM de verdad.
    #[test]
    fn unas_ordenes_que_no_valen_no_hacen_nada() {
        for args in [&[][..], &["basura"], &["basura", "00000000000000ff"]] {
            let args: Vec<String> = args.iter().map(|&arg| arg.into()).collect();
            assert_eq!(serve(&args), 2, "{args:?}");
        }
        let report = env::current_exe().unwrap().with_file_name(REPORT_FILE);
        assert!(!report.exists());
    }

    /// Guarda un informe y comprueba que queda entero y solo.
    fn save_in(folder: &Folder, cause: RamCause) {
        let report = RamReport {
            nonce: nonce_text(7),
            cause,
            modules: vec![],
        };
        let path = folder.0.join(REPORT_FILE);
        save(&report, &path).unwrap();
        let read: RamReport = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(read, report);
        assert_eq!(folder.files(), [REPORT_FILE]);
    }

    #[test]
    fn el_informe_se_sustituye_sin_dejar_temporales() {
        let folder = Folder::new("informe");
        save_in(&folder, RamCause::Ok);
        save_in(&folder, RamCause::Timeout);
    }

    #[test]
    fn si_otro_programa_lo_esta_leyendo_se_reintenta() {
        let folder = Folder::new("informe-leyendo");
        save_in(&folder, RamCause::Ok);
        // Mientras lo tenga abierto, no se puede sustituir.
        let release = hold_briefly(&folder.0.join(REPORT_FILE), READING);
        save_in(&folder, RamCause::Timeout);
        release.join().unwrap();
    }
}
