//! Las actualizaciones, vistas desde la app y desde el servicio que las instala: cómo son las
//! versiones, lo que el servicio deja dicho y si se instalan solas.

use std::path::Path;
use std::ptr::null_mut;
use std::str::FromStr;
use std::time::Duration;
use std::{fmt, io};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
};

use crate::settings::{read, retry, write_whole};
use crate::windows::wide;

/// La carpeta de las actualizaciones, dentro de la del programa.
pub const FOLDER: &str = "actualizaciones";
/// Lo que deja dicho el servicio, en esa carpeta.
pub const STATUS_FILE: &str = "estado.json";

/// Lo que espera la app a que el servicio mire qué versión hay publicada.
pub const CHECK_WAIT: Duration = Duration::from_secs(90);
/// Lo que espera a que la instale. El servicio se cierra solo antes.
pub const INSTALL_WAIT: Duration = Duration::from_secs(20 * 60);
/// Lo que espera a que cambie si se instalan solas.
pub const AUTOMATIC_WAIT: Duration = Duration::from_secs(30);

/// Dónde se guarda si se instalan solas, para todo el PC. Solo pueden escribir ahí un administrador y
/// el servicio, al que se lo puede pedir cualquier usuario.
const KEY: &str = r"Software\mmgonzalez66\LightKilla";
const AUTOMATIC: &str = "AutoUpdate";

/// Una versión publicada. Como texto es `1.2.3`, y nada más.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(major, minor, patch) = self;
        write!(f, "{major}.{minor}.{patch}")
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let numbers: Vec<u32> = text.split('.').flat_map(str::parse).collect();
        if let [major, minor, patch] = numbers[..] {
            let version = Self(major, minor, patch);
            // `parse` también admite «+1» y «01»: solo vale si se escribe igual.
            if version.to_string() == text {
                return Ok(version);
            }
        }
        Err(format!("versión no válida: «{text}» (se espera 1.2.3)"))
    }
}

/// Lo que deja dicho el servicio de las actualizaciones.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateStatus {
    /// Cuándo se miró por última vez qué versión hay publicada, en segundos desde 1970.
    pub last_check: Option<u64>,
    /// La que había. Si se ha mirado y no hay, lo apuntó una 0.2 al no encontrar ninguna.
    pub latest: Option<String>,
    /// Por qué ha fallado la última petición.
    pub error: Option<String>,
    /// La versión instalada: la del servicio que atendió la última petición o, si acababa de
    /// instalarla, la nueva. Nada, si al acabar había otro y no se sabe cuál, como cuando alguien
    /// instala a mano mientras tanto.
    pub installed: Option<String>,
    /// Los intentos de instalar la última, mientras no se consiga.
    pub attempts: Attempts,
}

/// Los intentos de instalar una versión. Vacío, si no hay ninguno.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Attempts {
    pub version: String,
    /// Cuántos van. Cuenta cada descarga, también las que se cortan.
    pub count: u32,
    /// Cuándo se apuntó el último, en segundos desde 1970.
    pub last: u64,
    /// Por qué falló el último.
    pub error: String,
    /// La versión desde la que se hizo el último: si ya hay otra, acabó bien.
    pub from: String,
    /// La huella SHA-256 de la app que había entonces, hasta que se sepa que no tiene que volver.
    pub app: Option<String>,
}

/// Lo que hay apuntado en `folder`, la carpeta [`FOLDER`]. Si falta, está dañado o no se puede leer,
/// nada.
pub fn read_status(folder: &Path) -> UpdateStatus {
    load_status(folder).unwrap_or_default()
}

/// Como [`read_status`], pero si no se puede leer da el error: puede que haya algo apuntado.
pub fn load_status(folder: &Path) -> io::Result<UpdateStatus> {
    let data = read(&folder.join(STATUS_FILE))?;
    let status = data.and_then(|data| serde_json::from_slice(&data).ok());
    Ok(status.unwrap_or_default())
}

/// Lo apunta en `folder`, la carpeta [`FOLDER`].
pub fn write_status(folder: &Path, status: &UpdateStatus) -> io::Result<()> {
    let path = folder.join(STATUS_FILE);
    let data = serde_json::to_vec_pretty(status)?;
    retry(|| write_whole(&path, &data))
}

/// ¿Se instalan solas las versiones nuevas? Sí, salvo que conste que no.
pub fn automatic() -> bool {
    is_on(KEY, AUTOMATIC)
}

/// Lo cambia para todo el PC: solo puede un administrador o el sistema.
pub fn set_automatic(on: bool) -> io::Result<()> {
    let (key, name) = (wide(KEY), wide(AUTOMATIC));
    let number = u32::from(on);
    // SAFETY: las cadenas acaban en cero y se da el tamaño en bytes de `number`.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            REG_DWORD,
            (&raw const number).cast(),
            size_of_val(&number) as u32,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// Falso solo si en el registro de Windows hay un 0. Sin valor, o si no es un número, cierto.
fn is_on(key: &str, name: &str) -> bool {
    let (key, name) = (wide(key), wide(name));
    let mut number = 0u32;
    let mut size = size_of_val(&number) as u32;
    // SAFETY: las cadenas acaban en cero y `size` es el tamaño en bytes de `number`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut number).cast(),
            &mut size,
        )
    };
    status != ERROR_SUCCESS || number != 0
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use super::*;
    use crate::testing::{Folder, NOTHING, READING, hold, hold_briefly};

    #[test]
    fn una_version_son_tres_numeros() {
        for (text, version) in [
            ("1.2.3", Version(1, 2, 3)),
            ("0.0.0", Version(0, 0, 0)),
            ("0.10.20", Version(0, 10, 20)),
            ("4294967295.0.1", Version(u32::MAX, 0, 1)),
        ] {
            assert_eq!(text.parse(), Ok(version));
            assert_eq!(version.to_string(), text);
        }
    }

    #[test]
    fn nada_mas_vale_como_version() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.3-beta",
            "1.2.3+4",
            "01.2.3",
            "1.2.00",
            "+1.2.3",
            "-1.2.3",
            " 1.2.3",
            "1.2.3\n",
            "1..3",
            "1.2.",
            "1.2.x.3",
            "a.b.c",
            "1/2/3",
            "4294967296.0.0",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn las_versiones_se_comparan_por_numeros() {
        let versions = ["0.0.9", "0.9.9", "0.10.0", "0.10.1", "1.0.0", "10.0.0"]
            .map(|text| text.parse::<Version>().unwrap());
        assert!(versions.is_sorted_by(|a, b| a < b), "{versions:?}");
    }

    fn sample() -> UpdateStatus {
        UpdateStatus {
            last_check: Some(1_766_400_000),
            latest: Some("0.3.0".into()),
            error: Some("Sin conexión.".into()),
            installed: Some("0.2.1".into()),
            attempts: Attempts {
                version: "0.3.0".into(),
                count: 2,
                last: 1_766_300_000,
                error: "El instalador ha fallado.".into(),
                from: "0.2.1".into(),
                app: Some("0".repeat(64)),
            },
        }
    }

    #[test]
    fn el_estado_va_y_vuelve_sin_dejar_temporales() {
        let folder = Folder::new("estado");
        let dir = folder.0.join(FOLDER);
        write_status(&dir, &UpdateStatus::default()).unwrap();
        assert_eq!(read_status(&dir), UpdateStatus::default());
        write_status(&dir, &sample()).unwrap();
        assert_eq!(read_status(&dir), sample());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let json = fs::read_to_string(dir.join("estado.json")).unwrap();
        for key in ["lastCheck", "latest", "error", "installed", "attempts"] {
            assert!(json.contains(&format!("\"{key}\"")), "{json}");
        }
    }

    #[test]
    fn sin_estado_o_danado_no_hay_nada_apuntado() {
        let folder = Folder::new("estado-danado");
        assert_eq!(read_status(&folder.0), UpdateStatus::default());
        for text in ["", "{\"latest\":", "[]", r#"{"latest":3}"#] {
            fs::write(folder.0.join(STATUS_FILE), text).unwrap();
            assert_eq!(read_status(&folder.0), UpdateStatus::default(), "{text}");
        }
    }

    /// Lo puede haber escrito otra versión.
    #[test]
    fn los_campos_de_mas_se_ignoran_y_los_que_faltan_van_vacios() {
        let folder = Folder::new("estado-campos");
        let text =
            r#"{"nuevo":[1],"latest":"0.3.0","error":null,"attempts":{"count":2,"otro":""}}"#;
        fs::write(folder.0.join(STATUS_FILE), text).unwrap();
        let attempts = Attempts {
            count: 2,
            ..Attempts::default()
        };
        let expected = UpdateStatus {
            latest: Some("0.3.0".into()),
            attempts,
            ..UpdateStatus::default()
        };
        assert_eq!(read_status(&folder.0), expected);
    }

    #[test]
    fn el_estado_se_cambia_aunque_la_app_lo_este_leyendo() {
        let folder = Folder::new("estado-abierto");
        write_status(&folder.0, &UpdateStatus::default()).unwrap();
        let _reading = File::open(folder.0.join(STATUS_FILE)).unwrap();
        write_status(&folder.0, &sample()).unwrap();
        assert_eq!(read_status(&folder.0), sample());
    }

    /// No todos los programas dejan que se sustituya lo que están leyendo.
    #[test]
    fn si_otro_programa_lo_tiene_cogido_un_momento_se_insiste() {
        let folder = Folder::new("estado-cogido");
        write_status(&folder.0, &UpdateStatus::default()).unwrap();
        let path = folder.0.join(STATUS_FILE);
        let release = hold_briefly(&path, READING);
        write_status(&folder.0, &sample()).unwrap();
        release.join().unwrap();
        let release = hold_briefly(&path, NOTHING);
        assert_eq!(read_status(&folder.0), sample());
        release.join().unwrap();
    }

    #[test]
    fn que_no_se_pueda_leer_no_es_que_no_haya_nada() {
        let folder = Folder::new("estado-ilegible");
        assert_eq!(load_status(&folder.0).unwrap(), UpdateStatus::default());
        write_status(&folder.0, &sample()).unwrap();
        let _held = hold(&folder.0.join(STATUS_FILE), NOTHING);
        assert!(load_status(&folder.0).is_err());
        assert_eq!(read_status(&folder.0), UpdateStatus::default());
    }

    /// Solo lee valores que Windows tiene siempre.
    #[test]
    fn automaticas_salvo_que_conste_un_cero() {
        let windows = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        assert!(!is_on(r"SYSTEM\Setup", "SystemSetupInProgress")); // un 0
        assert!(is_on(windows, "CurrentMajorVersionNumber")); // un 10
        assert!(is_on(windows, "ProductName")); // un texto
        assert!(is_on(windows, "LightKillaNoExiste"));
        assert!(is_on(r"SOFTWARE\LightKillaNoExiste", "AutoUpdate"));
    }
}
