//! Las peticiones a la RAM. Las atiende un servicio de Windows, que ya tiene los permisos que hacen
//! falta: la app nunca se eleva.

use std::fs;
use std::path::Path;
use std::ptr::null_mut;
use std::time::Duration;

use lightkilla_core::LightError;
use lightkilla_core::ram::{REPORT_FILE, RamCause, RamReport, RamRequest, nonce_text, to_args};
use lightkilla_core::service::{self, RAM_SERVICE, ServiceError, exit};
use lightkilla_core::settings::retry;
use lightkilla_core::windows::is_installed;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

use crate::exe;

/// Da para esperar a que acabe otra petición y hacer esta: cada una tarda como mucho unos 20 s, 5
/// esperando el bus y 15 de trabajo.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// Hace una petición al servicio y espera a que acabe. Con [`LightError::Unknown`] no se sabe qué ha
/// hecho; cualquier otro error asegura que no ha empezado.
pub fn call(req: &RamRequest) -> Result<RamReport, LightError> {
    let exe = exe().map_err(LightError::Explained)?;
    let nonce = new_nonce().ok_or_else(|| {
        let text = "Windows no ha podido preparar la petición a la RAM. Reinicia el PC y vuelve a \
                    intentarlo.";
        LightError::Explained(text.into())
    })?;
    // El servicio deja el informe junto a su programa. Una copia de la app en otra carpeta no lo
    // encontraría, o encontraría uno escrito por cualquiera.
    if !is_installed(&exe) {
        return Ok(unprotected(nonce));
    }
    let args = to_args(nonce, req);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ended = service::run(RAM_SERVICE, &args, TIME_LIMIT);
    outcome(ended, &exe.with_file_name(REPORT_FILE), nonce)
}

/// Un número que nadie puede adivinar, para reconocer el informe de cada petición.
fn new_nonce() -> Option<u64> {
    let mut bytes = [0; 8];
    // SAFETY: `bytes` tiene sitio para los que se piden.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    (status == 0).then(|| u64::from_ne_bytes(bytes))
}

/// Lo que ha hecho el servicio, según cómo ha acabado y su informe.
fn outcome(
    ended: Result<u32, ServiceError>,
    report: &Path,
    nonce: u64,
) -> Result<RamReport, LightError> {
    match ended {
        Ok(exit::DONE) => own_report(report, nonce),
        Ok(exit::UNPROTECTED) => Ok(unprotected(nonce)),
        // Con `FAILED` no ha podido escribir el informe. Con `BAD_ARGS` contesta a otro programa,
        // porque las órdenes de `to_args` siempre valen.
        Ok(_) => Err(LightError::Unknown),
        // Puede haberlo escrito aunque no se haya visto cómo acababa.
        Err(error) if error.may_have_run() => own_report(report, nonce),
        Err(error) => Err(LightError::Explained(error.to_string())),
    }
}

/// El informe de esta petición. Uno con otro número es de otra.
fn own_report(path: &Path, nonce: u64) -> Result<RamReport, LightError> {
    retry(|| fs::read(path))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .filter(|report: &RamReport| report.nonce == nonce_text(nonce))
        .ok_or(LightError::Unknown)
}

/// Fuera de Archivos de programa no se hace nada, ni siquiera un informe: este es el que habría.
fn unprotected(nonce: u64) -> RamReport {
    RamReport {
        nonce: nonce_text(nonce),
        cause: RamCause::Unprotected,
        modules: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use lightkilla_core::testing::{NOTHING, hold_briefly};

    use super::*;

    /// Carpeta con un informe, que se borra al terminar.
    struct Report(PathBuf);

    impl Report {
        fn new(test: &str, content: &str) -> Self {
            let name = format!("lightkilla-peticion-{test}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(REPORT_FILE), content).unwrap();
            Self(folder)
        }

        fn path(&self) -> PathBuf {
            self.0.join(REPORT_FILE)
        }
    }

    impl Drop for Report {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn report(nonce: u64, cause: RamCause) -> RamReport {
        RamReport {
            nonce: nonce_text(nonce),
            cause,
            modules: vec![],
        }
    }

    #[test]
    fn informe_de_otra_peticion_se_descarta() {
        let ours = report(7, RamCause::NotVerified);
        let file = Report::new("otra", &serde_json::to_string(&ours).unwrap());
        assert_eq!(outcome(Ok(0), &file.path(), 7), Ok(ours));
        assert_eq!(outcome(Ok(0), &file.path(), 8), Err(LightError::Unknown));
        assert!(file.path().exists(), "borrarlo no es cosa de la app");
    }

    #[test]
    fn un_informe_que_falta_o_no_se_entiende_no_dice_nada() {
        let file = Report::new("roto", "{\"nonce\":\"0000000000000007\"");
        for path in [file.path(), file.0.join("no-existe.json")] {
            assert_eq!(outcome(Ok(0), &path, 7), Err(LightError::Unknown));
        }
    }

    /// Un antivirus, por ejemplo. El cambio está hecho y verificado: no puede quedar en duda por eso.
    #[test]
    fn si_otro_programa_tiene_abierto_el_informe_se_reintenta() {
        let ours = report(7, RamCause::Ok);
        let file = Report::new("abierto", &serde_json::to_string(&ours).unwrap());
        let release = hold_briefly(&file.path(), NOTHING);
        assert_eq!(outcome(Ok(0), &file.path(), 7), Ok(ours));
        release.join().unwrap();
    }

    #[test]
    fn cada_codigo_de_salida_tiene_su_explicacion() {
        // Un informe con nuestro número no vale si el servicio dice que ha acabado mal.
        let ours = report(7, RamCause::Ok);
        let file = Report::new("codigos", &serde_json::to_string(&ours).unwrap());
        for (code, expected) in [
            (1, Err(LightError::Unknown)),
            // No es la respuesta a esta petición, cuyas órdenes siempre valen.
            (2, Err(LightError::Unknown)),
            (3, Ok(report(7, RamCause::Unprotected))),
            (4, Err(LightError::Unknown)),
        ] {
            assert_eq!(outcome(Ok(code), &file.path(), 7), expected, "{code}");
        }
    }

    #[test]
    fn si_puede_haber_hecho_algo_solo_lo_sabe_su_informe() {
        let ours = report(7, RamCause::Ok);
        let file = Report::new("sin-codigo", &serde_json::to_string(&ours).unwrap());
        for error in [
            ServiceError::Timeout,
            ServiceError::Lost,
            ServiceError::Crashed(1067),
            // Windows ha abierto su programa, aunque no le haya contestado a tiempo.
            ServiceError::NotStarted(1053),
        ] {
            assert_eq!(outcome(Err(error), &file.path(), 7), Ok(ours.clone()));
            for (path, nonce) in [(file.path(), 8), (file.0.join("no-existe.json"), 7)] {
                assert_eq!(
                    outcome(Err(error), &path, nonce),
                    Err(LightError::Unknown),
                    "{error:?}"
                );
            }
        }
    }

    /// Cualquier error que no sea [`LightError::Unknown`] asegura que la RAM no se ha tocado.
    #[test]
    fn si_no_ha_empezado_se_dice_por_que() {
        let explained = |text: &str| Err(LightError::Explained(text.into()));
        let nothing = Path::new("no-existe.json");
        assert_eq!(
            outcome(Err(ServiceError::Missing), nothing, 7),
            explained("Falta un servicio de LightKilla. Vuelve a instalar LightKilla.")
        );
        for error in [
            ServiceError::Disabled,
            ServiceError::Denied,
            ServiceError::Busy,
            ServiceError::NotStarted(2),
        ] {
            assert_eq!(
                outcome(Err(error), nothing, 7),
                explained(&error.to_string())
            );
        }
    }

    #[test]
    fn cada_peticion_lleva_otro_numero() {
        let numbers: Option<BTreeSet<u64>> = (0..50).map(|_| new_nonce()).collect();
        assert_eq!(numbers.unwrap().len(), 50);
    }
}
