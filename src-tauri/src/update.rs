//! Las actualizaciones. Las busca y las instala un servicio de Windows: aquí se le piden, se cuenta lo
//! que deja dicho y se vigila si sale o se instala una versión nueva con la app abierta.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use lightkilla_core::service::{self, ServiceError, UPDATE_SERVICE, exit};
use lightkilla_core::update::{FOLDER, UpdateStatus, Version, automatic, read_status};
use lightkilla_core::windows::is_installed;
use serde::Serialize;
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

use crate::exe;

/// Lo que se sabe de las actualizaciones, como lo recibe la interfaz.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// La versión abierta.
    current: String,
    /// La última publicada, si se conoce alguna.
    latest: Option<String>,
    /// `latest` es más nueva que `current`, también si ya está instalada.
    available: bool,
    /// Se instalan solas.
    automatic: bool,
    /// En segundos desde 1970.
    last_check: Option<u64>,
    error: Option<String>,
    /// La que hay instalada, si es más nueva que `current`: falta reiniciar.
    installed: Option<String>,
}

impl UpdateInfo {
    fn new(status: UpdateStatus, automatic: bool, current: Version) -> Self {
        Self {
            current: current.to_string(),
            available: newer(status.latest.as_deref(), current).is_some(),
            latest: status.latest,
            automatic,
            last_check: status.last_check,
            error: status.error,
            installed: newer(status.installed.as_deref(), current).map(|v| v.to_string()),
        }
    }
}

/// La versión que dice ese texto, si se entiende y es más nueva que `current`.
fn newer(version: Option<&str>, current: Version) -> Option<Version> {
    version?.parse().ok().filter(|version| *version > current)
}

/// La versión de esta app.
fn current() -> Version {
    env!("CARGO_PKG_VERSION")
        .parse()
        .expect("la versión de este programa es como 1.2.3")
}

/// Lo que se sabe ahora.
pub fn info() -> Result<UpdateInfo, String> {
    let status = read_status(&exe()?.with_file_name(FOLDER));
    Ok(UpdateInfo::new(status, automatic(), current()))
}

/// Lo que se le puede pedir al servicio.
#[derive(Clone, Copy, Debug)]
pub enum Order {
    /// Mirar qué versión hay publicada.
    Check,
    /// Instalarla si es más nueva.
    Install,
    /// Elegir si las nuevas se instalan solas.
    Automatic(bool),
    /// Lo que hace la tarea de Windows: instalar si es automático y, si no, solo mirar.
    Scheduled,
}

impl Order {
    /// Cómo se le pide y lo que se espera a que acabe.
    fn request(self) -> (&'static [&'static str], Duration) {
        use lightkilla_core::update::{AUTOMATIC_WAIT, CHECK_WAIT, INSTALL_WAIT};
        match self {
            Self::Check => (&["buscar"], CHECK_WAIT),
            Self::Install => (&["instalar"], INSTALL_WAIT),
            Self::Automatic(true) => (&["automaticas", "si"], AUTOMATIC_WAIT),
            Self::Automatic(false) => (&["automaticas", "no"], AUTOMATIC_WAIT),
            Self::Scheduled => (&["programada"], INSTALL_WAIT),
        }
    }
}

/// Se lo pide al servicio, espera a que acabe y devuelve lo que se sabe entonces. El motivo de un
/// fallo suyo va dentro; un error es que no ha hecho nada o que no se sabe.
pub fn ask(order: Order) -> Result<UpdateInfo, String> {
    // Una copia de la app en otra carpeta no vería lo que el servicio deja junto a su programa.
    let ended = if is_installed(&exe()?) {
        let (args, limit) = order.request();
        service::run(UPDATE_SERVICE, args, limit)
    } else {
        Ok(exit::UNPROTECTED)
    };
    outcome(order, ended, info()?)
}

/// Lo que se contesta según cómo ha acabado el servicio. `info`: lo que se sabe después.
fn outcome(
    order: Order,
    ended: Result<u32, ServiceError>,
    mut info: UpdateInfo,
) -> Result<UpdateInfo, String> {
    // Al buscar y al instalar siempre apunta cuándo ha mirado o por qué no: si no está, no se ha podido
    // leer. Con la orden de la tarea acaba bien aunque no haya podido mirar.
    let unread =
        info.last_check.is_none() && info.error.is_none() && !matches!(order, Order::Automatic(_));
    match ended {
        Ok(exit::DONE) if unread => Err(ServiceError::Lost.to_string()),
        Ok(exit::DONE) => Ok(info),
        Ok(exit::FAILED) => {
            // Si tampoco ha podido dejar dicho el motivo, no puede parecer que ha ido bien.
            info.error
                .get_or_insert_with(|| ServiceError::Lost.to_string());
            Ok(info)
        }
        Ok(exit::UNPROTECTED) => Err(
            "LightKilla solo se puede actualizar si está instalada: usa el instalador y ábrela \
             desde el menú Inicio."
                .into(),
        ),
        // Con `BAD_ARGS` contesta a otro programa: las órdenes de [`Order`] siempre valen.
        Ok(_) => Err(ServiceError::Lost.to_string()),
        Err(error) => Err(error.to_string()),
    }
}

/// Llama a `tell` cada vez que se publica, falla o se instala una versión más nueva que esta con la app
/// abierta. No vuelve, salvo que no haya nada que vigilar.
pub fn watch(tell: impl Fn()) {
    if let Ok(exe) = exe() {
        watch_folder(&exe.with_file_name(FOLDER), current(), tell);
    }
}

/// Mira al empezar y después cuando Windows avisa de un cambio en la carpeta, sin sondeos. Acaba si la
/// carpeta no está: la crea el instalador, así que al desarrollar no la hay.
fn watch_folder(folder: &Path, current: Version, tell: impl Fn()) {
    let Some(changes) = Changes::of(folder) else {
        return;
    };
    let mut told = (None, None, None);
    loop {
        let status = read_status(folder);
        let latest = newer(status.latest.as_deref(), current);
        let news = (
            latest,
            newer(status.installed.as_deref(), current),
            // Se apunta la versión antes de descargarla: si después falla, hay que volver a contarlo.
            latest.and(status.error),
        );
        // La tarea escribe cada pocos minutos: solo cuenta lo que cambia.
        if news != (None, None, None) && news != told {
            tell();
            told = news;
        }
        if !changes.wait() {
            return;
        }
    }
}

/// Los avisos de Windows de que algo ha cambiado en una carpeta.
struct Changes(HANDLE);

impl Changes {
    /// `None` si la carpeta no se puede vigilar.
    fn of(folder: &Path) -> Option<Self> {
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        // Cuentan los nombres porque el estado se escribe en otro archivo, que después lo sustituye.
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: la ruta acaba en cero.
        let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, what) };
        (handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }

    /// Espera a que cambie algo y pide el siguiente aviso. Lo que cambie mientras tanto no se pierde:
    /// Windows lo apunta. `false` si no puede haber más, porque se ha borrado la carpeta.
    fn wait(&self) -> bool {
        // SAFETY: el aviso sigue abierto mientras exista `self`.
        unsafe {
            WaitForSingleObject(self.0, INFINITE) == WAIT_OBJECT_0
                && FindNextChangeNotification(self.0) != 0
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: se cierra una sola vez.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};
    use std::thread::{self, JoinHandle};
    use std::time::Instant;

    use lightkilla_core::update::{STATUS_FILE, write_status};

    use super::*;

    const THIS: Version = Version(0, 2, 0);
    /// Lo que se espera a un aviso que tiene que llegar, y lo que se mira que no llegue ninguno.
    const LONG: Duration = Duration::from_secs(10);
    const SHORT: Duration = Duration::from_millis(150);

    fn info(status: UpdateStatus) -> UpdateInfo {
        UpdateInfo::new(status, true, THIS)
    }

    #[test]
    fn hay_una_disponible_solo_si_es_mas_nueva() {
        for (latest, available) in [
            (Some("0.2.1"), true),
            (Some("0.10.0"), true),
            (Some("0.2.0"), false),
            (Some("0.1.9"), false),
            // Ilegible: no se sabe si es más nueva.
            (Some("0.3"), false),
            (Some("v0.3.0"), false),
            (Some(""), false),
            (None, false),
        ] {
            let info = info(UpdateStatus {
                latest: latest.map(Into::into),
                ..UpdateStatus::default()
            });
            assert_eq!(info.available, available, "{latest:?}");
            assert_eq!(info.latest.as_deref(), latest);
        }
    }

    #[test]
    fn instalada_solo_si_es_mas_nueva_que_la_abierta() {
        for (installed, expected) in [
            (Some("0.3.0"), Some("0.3.0")),
            // Es la que está abierta, u otra que se instaló antes que ella.
            (Some("0.2.0"), None),
            (Some("0.1.0"), None),
            (Some("nueva"), None),
            (None, None),
        ] {
            let info = info(UpdateStatus {
                installed: installed.map(Into::into),
                ..UpdateStatus::default()
            });
            assert_eq!(info.installed.as_deref(), expected, "{installed:?}");
        }
    }

    /// Lo que hay entre las llaves de una interfaz de `types.ts`, sin los comentarios.
    fn fields(types: &str, interface: &str) -> Vec<String> {
        let start = format!("export interface {interface} {{");
        let body = types.split_once(&start).expect(interface).1;
        let mut fields: Vec<String> = body
            .lines()
            .map(str::trim)
            .take_while(|line| *line != "}")
            .filter(|line| !line.starts_with(['/', '*']))
            .filter_map(|line| Some(line.split_once(':')?.0.into()))
            .collect();
        fields.sort();
        fields
    }

    #[test]
    fn en_json_lleva_los_nombres_de_la_interfaz() {
        let status = UpdateStatus {
            last_check: Some(1_766_400_000),
            latest: Some("0.4.0".into()),
            installed: Some("0.3.0".into()),
            ..UpdateStatus::default()
        };
        let json = serde_json::to_value(UpdateInfo::new(status, false, THIS)).unwrap();
        let expected = serde_json::json!({
            "current": "0.2.0",
            "latest": "0.4.0",
            "available": true,
            "automatic": false,
            "lastCheck": 1_766_400_000,
            "error": null,
            "installed": "0.3.0",
        });
        assert_eq!(json, expected);
        // El motivo de un fallo llega tal cual: la interfaz lo enseña.
        let failed = info(UpdateStatus {
            error: Some("Sin conexión.".into()),
            ..UpdateStatus::default()
        });
        assert_eq!(
            serde_json::to_value(failed).unwrap()["error"],
            "Sin conexión."
        );
        // Lo que no se sabe va como `null`, no se omite.
        let empty = serde_json::to_value(info(UpdateStatus::default())).unwrap();
        for json in [json, empty] {
            let mut names: Vec<&String> = json.as_object().unwrap().keys().collect();
            names.sort();
            let types = include_str!("../../src/lib/types.ts");
            assert_eq!(
                names,
                fields(types, "UpdateInfo").iter().collect::<Vec<_>>()
            );
        }
    }

    /// Las entiende el servicio, que está en otro programa.
    #[test]
    fn las_ordenes_son_las_del_servicio() {
        let service = include_str!("../../crates/lightkilla-service/src/update.rs");
        for (order, name, seconds) in [
            (Order::Check, "Check", 90),
            (Order::Install, "Install", 20 * 60),
            (Order::Automatic(true), "Automatic(true)", 30),
            (Order::Automatic(false), "Automatic(false)", 30),
            (Order::Scheduled, "Scheduled", 20 * 60),
        ] {
            let (args, limit) = order.request();
            let accepted = format!("{args:?} => Some(Order::{name}),");
            assert!(service.contains(&accepted), "{accepted}");
            assert_eq!(limit, Duration::from_secs(seconds), "{order:?}");
        }
    }

    #[test]
    fn la_version_de_esta_app_se_lee() {
        assert_eq!(current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    const ORDERS: [Order; 5] = [
        Order::Scheduled,
        Order::Check,
        Order::Install,
        Order::Automatic(true),
        Order::Automatic(false),
    ];

    #[test]
    fn un_fallo_del_servicio_no_es_un_rechazo() {
        let said = |error: Option<&str>| {
            info(UpdateStatus {
                last_check: Some(1),
                latest: Some("0.3.0".into()),
                error: error.map(Into::into),
                ..UpdateStatus::default()
            })
        };
        let failed = said(Some("No hay conexión."));
        let unknown = "El servicio de LightKilla no ha dicho cómo ha acabado. Vuelve a intentarlo.";
        for order in ORDERS {
            assert_eq!(outcome(order, Ok(0), said(None)), Ok(said(None)));
            assert_eq!(outcome(order, Ok(1), failed.clone()), Ok(failed.clone()));
            // Sin el motivo, no puede parecer que ha ido bien.
            assert_eq!(outcome(order, Ok(1), said(None)), Ok(said(Some(unknown))));
        }
    }

    /// Al buscar y al instalar se apunta cuándo se ha mirado: si no está, no se ha podido leer.
    #[test]
    fn si_no_se_lee_lo_que_ha_hecho_no_parece_que_ha_ido_bien() {
        let nothing = || info(UpdateStatus::default());
        let unknown = Err(ServiceError::Lost.to_string());
        assert_eq!(outcome(Order::Check, Ok(0), nothing()), unknown);
        assert_eq!(outcome(Order::Install, Ok(0), nothing()), unknown);
        assert_eq!(outcome(Order::Scheduled, Ok(0), nothing()), unknown);
        // La orden de la tarea acaba bien aunque no haya internet: el motivo tiene que llegar.
        let offline = info(UpdateStatus {
            error: Some("Sin conexión.".into()),
            ..UpdateStatus::default()
        });
        assert_eq!(
            outcome(Order::Scheduled, Ok(0), offline.clone()),
            Ok(offline)
        );
        // El ajuste no está ahí, y puede cambiarse antes de haber buscado nunca.
        for order in [Order::Automatic(true), Order::Automatic(false)] {
            assert_eq!(outcome(order, Ok(0), nothing()), Ok(nothing()), "{order:?}");
        }
    }

    /// Lo que contesta el servicio nuevo si a este lado sigue abierta la app de antes: no tiene nada que
    /// instalar, pero dice cuál es la suya.
    #[test]
    fn si_el_servicio_ya_es_el_nuevo_se_sabe_que_falta_reiniciar() {
        let status = UpdateStatus {
            last_check: Some(1),
            latest: Some("0.3.0".into()),
            installed: Some("0.3.0".into()),
            ..UpdateStatus::default()
        };
        for order in ORDERS {
            let answer = outcome(order, Ok(0), info(status.clone())).unwrap();
            assert_eq!(answer.installed.as_deref(), Some("0.3.0"), "{order:?}");
            assert_eq!(answer.error, None);
        }
    }

    #[test]
    fn si_no_ha_hecho_nada_o_no_se_sabe_se_rechaza() {
        let unknown = ServiceError::Lost.to_string();
        let protected = "LightKilla solo se puede actualizar si está instalada: usa el instalador y \
                         ábrela desde el menú Inicio.";
        for (ended, text) in [
            // Las órdenes siempre valen: contesta a otro programa.
            (Ok(2), unknown.clone()),
            (Ok(3), protected.to_string()),
            (Ok(4), unknown),
            (
                Err(ServiceError::Missing),
                "Falta un servicio de LightKilla. Vuelve a instalar LightKilla.".into(),
            ),
            (Err(ServiceError::Busy), ServiceError::Busy.to_string()),
            (
                Err(ServiceError::Timeout),
                ServiceError::Timeout.to_string(),
            ),
        ] {
            for order in ORDERS {
                let info = info(UpdateStatus::default());
                assert_eq!(outcome(order, ended, info), Err(text.clone()), "{ended:?}");
            }
        }
    }

    /// La carpeta de las actualizaciones de una app de mentira, que se borra al terminar.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            let name = format!("lightkilla-vigilante-{test}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join(FOLDER)).unwrap();
            Self(folder)
        }

        fn updates(&self) -> PathBuf {
            self.0.join(FOLDER)
        }

        /// Lo que deja dicho el servicio, como lo escribe él.
        fn says(&self, installed: Option<&str>, last_check: u64) {
            let status = UpdateStatus {
                last_check: Some(last_check),
                installed: installed.map(Into::into),
                ..UpdateStatus::default()
            };
            write_status(&self.updates(), &status).unwrap();
        }

        /// El vigilante, en otro hilo, y lo que avisa.
        fn watch(&self) -> (JoinHandle<()>, Receiver<()>) {
            let folder = self.updates();
            let (sender, told) = mpsc::channel();
            let watcher = thread::spawn(move || {
                watch_folder(&folder, THIS, || sender.send(()).unwrap());
            });
            (watcher, told)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Comprueba que el vigilante acaba, y sin un pánico.
    fn ends(watcher: JoinHandle<()>) {
        let start = Instant::now();
        while !watcher.is_finished() {
            assert!(start.elapsed() < LONG, "sigue esperando");
            thread::sleep(Duration::from_millis(5));
        }
        watcher.join().unwrap();
    }

    #[test]
    fn avisa_una_vez_de_cada_version_nueva() {
        let folder = Folder::new("avisa");
        folder.says(None, 1);
        let (_, told) = folder.watch();
        assert!(told.recv_timeout(SHORT).is_err(), "sin nada instalado");
        // Es la abierta, u otra más vieja: no hay nada que estrenar.
        for installed in ["0.2.0", "0.1.0"] {
            folder.says(Some(installed), 2);
            assert!(told.recv_timeout(SHORT).is_err(), "{installed}");
        }
        for version in [Version(0, 3, 0), Version(0, 4, 0)] {
            let installed = version.to_string();
            folder.says(Some(&installed), 3);
            assert_eq!(told.recv_timeout(LONG), Ok(()));
            // Otra petición, con la misma ya instalada.
            folder.says(Some(&installed), 4);
            // Lo que se descarga también cae en la carpeta.
            fs::write(folder.updates().join("setup.exe"), "instalador").unwrap();
            assert!(told.recv_timeout(SHORT).is_err(), "repite {version}");
        }
    }

    /// Con las automáticas apagadas, el aviso sale sin tener que volver a abrir la app.
    #[test]
    fn avisa_una_vez_de_la_que_se_publica() {
        let folder = Folder::new("publicada");
        folder.says(None, 1);
        let (_, told) = folder.watch();
        for last_check in 2..4 {
            let status = UpdateStatus {
                last_check: Some(last_check),
                latest: Some("0.3.0".into()),
                ..UpdateStatus::default()
            };
            write_status(&folder.updates(), &status).unwrap();
            let expected = if last_check == 2 { LONG } else { SHORT };
            assert_eq!(told.recv_timeout(expected).is_ok(), last_check == 2);
        }
        // Y otra vez cuando se instala.
        folder.says(Some("0.3.0"), 4);
        assert!(told.recv_timeout(LONG).is_ok());
    }

    /// Lo que se apunta antes de descargarla no dice todavía si va a ir bien.
    #[test]
    fn avisa_si_la_nueva_no_se_puede_instalar() {
        let folder = Folder::new("falla");
        folder.says(None, 1);
        let (_, told) = folder.watch();
        for (latest, error, tells) in [
            // Sin ninguna nueva no hay nada que contar arriba.
            ("0.2.0", Some("Sin conexión."), false),
            ("0.3.0", None, true),
            ("0.3.0", Some("La descarga se ha cortado."), true),
            // La tarea lo repite en cada pasada.
            ("0.3.0", Some("La descarga se ha cortado."), false),
        ] {
            let status = UpdateStatus {
                latest: Some(latest.into()),
                error: error.map(Into::into),
                ..UpdateStatus::default()
            };
            write_status(&folder.updates(), &status).unwrap();
            let expected = if tells { LONG } else { SHORT };
            let told = told.recv_timeout(expected).is_ok();
            assert_eq!(told, tells, "{latest} {error:?}");
        }
    }

    #[test]
    fn mira_una_vez_al_empezar() {
        let folder = Folder::new("empezar");
        folder.says(Some("0.3.0"), 1);
        let (_, told) = folder.watch();
        assert_eq!(told.recv_timeout(LONG), Ok(()));
        assert!(told.recv_timeout(SHORT).is_err());
    }

    #[test]
    fn un_estado_que_no_se_entiende_no_detiene_al_vigilante() {
        let folder = Folder::new("ilegible");
        let (watcher, told) = folder.watch();
        fs::write(folder.updates().join(STATUS_FILE), "{\"installed\":").unwrap();
        assert!(told.recv_timeout(SHORT).is_err());
        assert!(!watcher.is_finished());
        folder.says(Some("0.3.0"), 1);
        assert_eq!(told.recv_timeout(LONG), Ok(()));
    }

    #[test]
    fn sin_carpeta_no_hay_nada_que_vigilar() {
        let folder = Folder::new("sin-carpeta");
        fs::remove_dir(folder.updates()).unwrap();
        let (watcher, told) = folder.watch();
        ends(watcher);
        assert!(told.recv().is_err());
        assert!(!folder.updates().exists(), "la crea el instalador");
    }

    #[test]
    fn si_se_borra_la_carpeta_el_vigilante_acaba() {
        let folder = Folder::new("borrada");
        folder.says(Some("0.3.0"), 1);
        let (watcher, told) = folder.watch();
        assert!(told.recv_timeout(LONG).is_ok());
        fs::remove_dir_all(folder.updates()).unwrap();
        ends(watcher);
    }
}
