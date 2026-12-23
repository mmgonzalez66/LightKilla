//! Lo que la app recuerda entre una vez y otra.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::model::Look;
use crate::ram::RAM_ADDRESSES;

const NAME_LIMIT: usize = 40;
/// Esperas en milisegundos entre un intento y otro.
const RETRIES: [u64; 3] = [50, 100, 200];

/// Las claves de los mapas identifican una luz: `<aparato>/<clave>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Nombres puestos por el usuario.
    pub names: BTreeMap<String, String>,
    /// Luces que no se enseñan.
    pub hidden: BTreeSet<String>,
    /// Último aspecto encendido, para que «Encender» lo recupere.
    pub last_on: BTreeMap<String, Look>,
    /// Luces cuyo último cambio falló cuando ya podía haberse escrito algo. Las de la RAM van en
    /// `ram_unsure`.
    pub unsaved: BTreeSet<String>,
    /// Lo que se sabe guardado en cada luz de la placa: el último cambio verificado, mientras las
    /// lecturas posteriores coincidan con él. Las de la RAM van en `ram_saved`.
    pub board_saved: BTreeMap<String, Look>,
    /// Lo último que se leyó o cambió en la RAM, para enseñarlo mientras se vuelve a leer.
    pub ram: Vec<RamModule>,
    pub ram_checked: bool,
    /// Módulos con un cambio que pudo quedar a medias. Solo deja de estarlo con otro verificado:
    /// lo que se lee puede no estar guardado.
    pub ram_unsure: BTreeSet<u8>,
    /// Lo que se sabe guardado en cada módulo: el último cambio verificado, mientras las lecturas
    /// posteriores coincidan con él.
    pub ram_saved: BTreeMap<u8, Look>,
    /// Hay un archivo anterior que no se ha podido leer ni apartar: no se sustituye.
    #[serde(skip)]
    blocked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RamModule {
    pub module: u8,
    pub look: Look,
}

/// Lo intenta varias veces: otro programa puede tener el archivo abierto un momento. Si no existe,
/// no espera.
pub fn retry<T>(attempt: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for wait in RETRIES {
        match attempt() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                thread::sleep(Duration::from_millis(wait));
            }
            result => return result,
        }
    }
    attempt()
}

/// El contenido del archivo, o `None` si no existe.
pub(crate) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match retry(|| fs::read(path)) {
        Ok(data) => Ok(Some(data)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// La ruta del archivo con algo añadido al final del nombre.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Aparta el archivo sin pisar ninguno y devuelve dónde ha quedado.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut aside = sibling(path, &format!(".danado-{seconds}"));
    let mut number = 1;
    // El nombre se reserva antes de renombrar, porque `rename` sustituiría lo que hubiera.
    while let Err(error) = File::create_new(&aside) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        number += 1;
        aside = sibling(path, &format!(".danado-{seconds}-{number}"));
    }
    if let Err(error) = fs::rename(path, &aside) {
        // Solo sobra la reserva; el fallo que importa es el de apartar.
        let _ = fs::remove_file(&aside);
        return Err(error);
    }
    Ok(aside)
}

/// Escribe en un temporal y lo renombra, para no dejar nunca un archivo a medias.
pub fn write_whole(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = sibling(path, &format!(".{}.tmp", std::process::id()));
    let written = File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(data)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // El fallo que importa es el de escribir, no el de limpiar.
        let _ = fs::remove_file(&temporary);
    }
    written
}

impl Settings {
    /// Lee los ajustes. Si no hay archivo, los de serie. Si no se puede leer o está dañado, los
    /// de serie, un aviso y el archivo apartado para no perderlo.
    pub fn load(path: &Path) -> (Settings, Option<String>) {
        let problem = match read(path) {
            Ok(None) => return (Settings::default(), None),
            Ok(Some(data)) => match serde_json::from_slice::<Settings>(&data) {
                Ok(settings) => {
                    return (settings.without_odd_modules().without_keyboards(), None);
                }
                Err(_) => "Los ajustes estaban dañados.".to_string(),
            },
            Err(error) => format!("No se han podido leer los ajustes: {error}."),
        };
        let mut settings = Settings::default();
        let warning = match set_aside(path) {
            Ok(aside) => format!(
                "{problem} Se usan los de serie; el archivo anterior se ha apartado como {}.",
                aside.display()
            ),
            Err(error) => {
                settings.blocked = true;
                format!(
                    "{problem} Tampoco se ha podido apartar el archivo: {error}. Se usan los de \
                     serie, y los cambios de nombres y ajustes no se guardarán hasta reiniciar la \
                     aplicación."
                )
            }
        };
        (settings, Some(warning))
    }

    /// Quita los módulos repetidos y los que no pueden ser de la RAM: el servicio rechazaría
    /// cualquier orden que los llevara.
    fn without_odd_modules(mut self) -> Self {
        let mut seen = BTreeSet::new();
        self.ram
            .retain(|m| RAM_ADDRESSES.contains(&m.module) && seen.insert(m.module));
        self
    }

    /// Olvida los teclados, que solo configuraba la 0.1.0.
    fn without_keyboards(mut self) -> Self {
        let keep = |id: &String| !id.starts_with("via:");
        self.names.retain(|id, _| keep(id));
        self.hidden.retain(keep);
        self.last_on.retain(|id, _| keep(id));
        self.unsaved.retain(keep);
        self
    }

    /// Guarda los ajustes, salvo que con eso se perdiera un archivo anterior.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if self.blocked {
            return Err(io::Error::other(
                "los ajustes no se guardan hasta reiniciar la aplicación, para no perder el \
                 archivo anterior",
            ));
        }
        let data = serde_json::to_vec_pretty(self)?;
        retry(|| write_whole(path, &data))
    }

    /// Pone nombre a una luz; uno vacío devuelve el de serie.
    pub fn rename(&mut self, id: &str, name: &str) {
        let short: String = name.trim().chars().take(NAME_LIMIT).collect();
        match short.trim_end() {
            "" => self.names.remove(id),
            name => self.names.insert(id.to_string(), name.to_string()),
        };
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::model::{Look, Rgb};
    use crate::testing::{Folder, NOTHING, READING, hold, hold_briefly};

    fn sample() -> Settings {
        let look = Look {
            effect: "static".into(),
            color: Rgb::WHITE,
            brightness: 100,
            speed: 50,
            length: 0,
        };
        Settings {
            names: [("msi:1/jrgb1".to_string(), "Tira".to_string())].into(),
            hidden: ["msi:1/jrgb2".to_string()].into(),
            last_on: [("msi:1/jrgb1".to_string(), look.clone())].into(),
            board_saved: [("msi:1/jrgb1".to_string(), look.clone())].into(),
            ram_saved: [(0x71, look.clone())].into(),
            ram: vec![RamModule { module: 0x71, look }],
            ram_checked: true,
            ram_unsure: [0x71].into(),
            ..Settings::default()
        }
    }

    #[test]
    fn ida_y_vuelta_creando_la_carpeta_y_sin_dejar_temporales() {
        let folder = Folder::new("vuelta");
        let dir = folder.0.join("nueva");
        let path = dir.join("settings.json");
        sample().save(&path).unwrap();
        sample().save(&path).unwrap();
        assert_eq!(Settings::load(&path), (sample(), None));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let json = fs::read_to_string(&path).unwrap();
        for key in [
            "lastOn",
            "boardSaved",
            "ramChecked",
            "ramUnsure",
            "ramSaved",
        ] {
            assert!(json.contains(&format!("\"{key}\"")), "{key}");
        }
    }

    #[test]
    fn si_no_se_puede_guardar_no_queda_el_temporal() {
        let folder = Folder::new("sin-guardar");
        let path = folder.0.join("settings.json");
        fs::create_dir(&path).unwrap();
        assert!(sample().save(&path).is_err());
        assert_eq!(folder.files(), ["settings.json"]);
    }

    #[test]
    fn sin_archivo_hay_valores_de_serie_y_ningun_aviso() {
        let folder = Folder::new("sin-archivo");
        let loaded = Settings::load(&folder.0.join("settings.json"));
        assert_eq!(loaded, (Settings::default(), None));
        assert!(folder.files().is_empty());
    }

    #[test]
    fn un_bloqueo_pasajero_se_reintenta() {
        let folder = Folder::new("bloqueo-pasajero");
        let path = folder.0.join("settings.json");
        sample().save(&path).unwrap();
        let release = hold_briefly(&path, NOTHING);
        assert_eq!(Settings::load(&path), (sample(), None));
        release.join().unwrap();
        assert_eq!(folder.files(), ["settings.json"]);
    }

    /// No todos los programas dejan que se sustituya lo que están leyendo.
    #[test]
    fn guardar_espera_a_quien_los_tiene_abiertos_un_momento() {
        let folder = Folder::new("guardar-pasajero");
        let path = folder.0.join("settings.json");
        Settings::default().save(&path).unwrap();
        let release = hold_briefly(&path, READING);
        sample().save(&path).unwrap();
        release.join().unwrap();
        assert_eq!(Settings::load(&path), (sample(), None));
        assert_eq!(folder.files(), ["settings.json"]);
    }

    /// Con el archivo sin poder apartarse, nada de lo que haga la app puede sustituirlo.
    fn assert_kept(test: &str, original: &[u8], share: u32) {
        let folder = Folder::new(test);
        let path = folder.0.join("settings.json");
        fs::write(&path, original).unwrap();
        let held = hold(&path, share);
        let (mut settings, warning) = Settings::load(&path);
        drop(held);
        assert!(settings.names.is_empty());
        let warning = warning.unwrap();
        assert!(warning.contains("no se guardarán"), "{warning}");
        settings.rename("a", "Otro");
        assert!(settings.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(folder.files(), ["settings.json"]);
    }

    #[test]
    fn un_archivo_que_sigue_bloqueado_no_se_sustituye() {
        assert_kept("bloqueado", br#"{"names":{"a":"Bueno"}}"#, NOTHING);
    }

    #[test]
    fn un_archivo_danado_que_no_se_puede_apartar_no_se_sustituye() {
        assert_kept("danado-bloqueado", b"{\"names\":", READING);
    }

    #[test]
    fn un_archivo_danado_se_aparta_y_se_avisa() {
        let folder = Folder::new("danado");
        let path = folder.0.join("settings.json");
        fs::write(&path, "{\"names\":").unwrap();
        let (settings, warning) = Settings::load(&path);
        assert_eq!(settings, Settings::default());
        let files = folder.files();
        assert_eq!(files.len(), 1, "{files:?}");
        let aside = &files[0];
        let seconds = aside.strip_prefix("settings.json.danado-").unwrap();
        assert!(seconds.parse::<u64>().is_ok(), "{aside}");
        assert!(warning.unwrap().contains(aside.as_str()));
        settings.save(&path).unwrap();
        let kept = fs::read_to_string(folder.0.join(aside)).unwrap();
        assert_eq!(kept, "{\"names\":");
    }

    #[test]
    fn apartar_no_pisa_lo_que_ya_habia() {
        let folder = Folder::new("sin-pisar");
        let path = folder.0.join("settings.json");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let taken: Vec<PathBuf> = (0..5)
            .map(|later| {
                let name = format!("settings.json.danado-{}", now.as_secs() + later);
                folder.0.join(name)
            })
            .collect();
        for previous in &taken {
            fs::write(previous, "previo").unwrap();
        }
        fs::write(&path, "nuevo").unwrap();
        Settings::load(&path);
        for previous in &taken {
            assert_eq!(fs::read_to_string(previous).unwrap(), "previo");
        }
        let files = folder.files();
        assert_eq!(files.len(), 6, "{files:?}");
        let added = files
            .iter()
            .map(|name| folder.0.join(name))
            .find(|file| !taken.contains(file))
            .unwrap();
        assert_eq!(fs::read_to_string(added).unwrap(), "nuevo");
    }

    #[test]
    fn los_campos_desconocidos_se_ignoran_y_los_que_faltan_son_de_serie() {
        let folder = Folder::new("desconocidos");
        let path = folder.0.join("settings.json");
        fs::write(&path, r#"{"nuevo":1,"ramChecked":true}"#).unwrap();
        let expected = Settings {
            ram_checked: true,
            ..Settings::default()
        };
        assert_eq!(Settings::load(&path), (expected, None));
    }

    /// La 0.2 no apuntaba lo guardado en la placa.
    #[test]
    fn los_ajustes_de_la_0_2_se_conservan() {
        let folder = Folder::new("de-la-0-2");
        let path = folder.0.join("settings.json");
        let mut old = serde_json::to_value(sample()).unwrap();
        assert!(old.as_object_mut().unwrap().remove("boardSaved").is_some());
        fs::write(&path, old.to_string()).unwrap();
        let expected = Settings {
            board_saved: BTreeMap::new(),
            ..sample()
        };
        assert_eq!(Settings::load(&path), (expected, None));
    }

    /// Fuera de esas direcciones hay otras cosas en el bus, y el servicio rechazaría la orden.
    #[test]
    fn un_modulo_repetido_o_con_una_direccion_ajena_se_descarta() {
        let folder = Folder::new("modulos");
        let path = folder.0.join("settings.json");
        let modules = [0x6f, 0x70, 0x71, 0x77, 0x71, 0x78];
        let look = sample().ram[0].look.clone();
        let mut settings = sample();
        settings.ram = modules
            .map(|module| RamModule {
                module,
                look: look.clone(),
            })
            .into();
        settings.ram[4].look.brightness = 10;
        settings.save(&path).unwrap();
        let (loaded, warning) = Settings::load(&path);
        assert_eq!(
            loaded.ram.iter().map(|m| m.module).collect::<Vec<_>>(),
            [0x70, 0x71, 0x77]
        );
        assert_eq!((loaded.ram[1].look.brightness, warning), (100, None));
    }

    /// Los configuraba la 0.1.0.
    #[test]
    fn olvida_los_teclados() {
        let folder = Folder::new("teclados");
        let path = folder.0.join("settings.json");
        let look = sample().ram[0].look.clone();
        let about = |ids: &[&str]| Settings {
            names: ids
                .iter()
                .map(|id| (id.to_string(), "Luz".to_string()))
                .collect(),
            hidden: ids.iter().map(ToString::to_string).collect(),
            last_on: ids
                .iter()
                .map(|id| (id.to_string(), look.clone()))
                .collect(),
            unsaved: ids.iter().map(ToString::to_string).collect(),
            ..sample()
        };
        let pc = ["msi:1/jrgb1", "ram/71"];
        let keyboards = ["via:342d:e51a/keys", "via:342d:e51a#2/underglow"];
        about(&[pc, keyboards].concat()).save(&path).unwrap();
        assert_eq!(Settings::load(&path), (about(&pc), None));
    }

    #[test]
    fn rename_recorta_corta_y_borra() {
        let mut settings = Settings::default();
        settings.rename("a", "  Tira de la mesa  ");
        assert_eq!(settings.names["a"], "Tira de la mesa");
        settings.rename("a", &"ñ".repeat(50));
        assert_eq!(settings.names["a"], "ñ".repeat(40));
        settings.rename("a", &format!("{} b", "a".repeat(39)));
        assert_eq!(settings.names["a"], "a".repeat(39));
        settings.rename("a", "   ");
        assert!(settings.names.is_empty());
    }
}
