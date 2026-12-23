//! El servicio de las actualizaciones: mira qué versión hay publicada, instala las nuevas si llevan
//! la firma de LightKilla y deja dicho cómo ha ido.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, io, thread};

use lightkilla_core::service::{SERVICE_EXE, exit};
use lightkilla_core::settings::retry;
use lightkilla_core::update::{
    self, Attempts, FOLDER, STATUS_FILE, UpdateStatus, Version, load_status, write_status,
};
use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::GENERIC_WRITE;
use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_READ};

use crate::host::protected_exe;
use crate::http;

const RELEASES: &str = "https://github.com/mmgonzalez66/LightKilla/releases";
/// La clave pública de LightKilla. La secreta no está aquí: solo quien la tiene puede firmar.
const PUBLIC_KEY: &str = include_str!("../../../packaging/minisign.pub");

const TEXT_LIMIT: usize = 64 * 1024;
const INSTALLER_LIMIT: u64 = 64 * 1024 * 1024;

/// Lo que se espera al instalador.
const INSTALL_TIME: Duration = Duration::from_secs(5 * 60);
/// Lo que se espera a que los programas de antes se registren otra vez.
const REGISTER_TIME: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(100);

/// Lo que espera la tarea programada desde un intento fallido hasta el siguiente con la misma versión, en
/// segundos: primero poco, por si es algo pasajero. Después de estos, uno por semana.
const WAITS: [u64; 7] = [
    15 * 60,
    60 * 60,
    4 * 60 * 60,
    12 * 60 * 60,
    24 * 60 * 60,
    24 * 60 * 60,
    24 * 60 * 60,
];
const WEEK: u64 = 7 * 24 * 60 * 60;

/// El archivo que tiene cogido el servicio mientras ordena la carpeta.
const TIDYING: &str = "ordenando.exe";
const BUSY: &str =
    "Todavía se está instalando una versión. Espera unos minutos y vuelve a intentarlo.";

const APP_EXE: &str = "lightkilla.exe";
/// Los programas que aparta el instalador.
const PROGRAMS: [&str; 2] = [SERVICE_EXE, APP_EXE];
/// Con ellos y con lo descargado se insiste: un antivirus puede tener cogido alguno unos segundos.
const TRIES_IN_USE: u32 = 10;
const PAUSE_IN_USE: Duration = Duration::from_millis(500);

/// Lo más que puede durar una petición. La más larga son 17 minutos y cuarto: mirar qué versión hay, la
/// descarga, el instalador, volver a los programas de antes y registrarlos. La app espera algo más:
/// [`update::INSTALL_WAIT`].
pub const JOB_LIMIT: Duration = Duration::from_secs(19 * 60);

/// Lo que se le puede pedir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Mirar qué versión hay publicada.
    Check,
    /// Instalarla si es más nueva.
    Install,
    /// Elegir si las nuevas se instalan solas.
    Automatic(bool),
    /// La de la tarea programada: instalar si es automático y, si no, solo mirar.
    Scheduled,
}

pub fn parse(args: &[String]) -> Option<Order> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["buscar"] => Some(Order::Check),
        ["instalar"] => Some(Order::Install),
        ["automaticas", "si"] => Some(Order::Automatic(true)),
        ["automaticas", "no"] => Some(Order::Automatic(false)),
        ["programada"] => Some(Order::Scheduled),
        _ => None,
    }
}

/// Acaba con [`exit::DONE`] o, si no se ha podido, con [`exit::FAILED`] y el motivo en el estado.
pub fn serve(args: &[String]) -> u32 {
    let Some(order) = parse(args) else {
        return exit::BAD_ARGS;
    };
    // Fuera de ahí, cualquiera podría cambiar el instalador después de comprobarlo.
    let Some(mut folder) = protected_exe() else {
        return exit::UNPROTECTED;
    };
    folder.pop();
    let updater = Updater {
        folder,
        current: env!("CARGO_PKG_VERSION")
            .parse()
            .expect("la versión de este programa es como 1.2.3"),
        key: PUBLIC_KEY,
        outside: Windows,
    };
    updater.attend(order)
}

/// La red, el instalador y el registro de Windows, para poder probar el recorrido sin ellos.
trait Outside {
    /// Adónde manda `url`, sin ir. `None` si no se sabe.
    fn redirect(&self, url: &str) -> Result<Option<String>, String>;
    fn text(&self, url: &str, limit: usize) -> Result<Option<Vec<u8>>, String>;
    fn download(&self, url: &str, to: &Path, limit: u64) -> Result<(), String>;
    /// Ejecuta el instalador y da el código con el que acaba, o `None` si tarda demasiado.
    fn install(&self, installer: &Path) -> io::Result<Option<i32>>;
    /// Abre ese servicio para que se registre en Windows, y lo espera un poco.
    fn register(&self, service: &Path);
    fn automatic(&self) -> bool;
    fn set_automatic(&self, on: bool) -> io::Result<()>;
}

struct Windows;

impl Outside for Windows {
    fn redirect(&self, url: &str) -> Result<Option<String>, String> {
        http::redirect(url)
    }

    fn text(&self, url: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        http::text(url, limit)
    }

    fn download(&self, url: &str, to: &Path, limit: u64) -> Result<(), String> {
        http::download(url, to, limit)
    }

    fn install(&self, installer: &Path) -> io::Result<Option<i32>> {
        run(installer, INSTALL_TIME)
    }

    fn register(&self, service: &Path) {
        let mut command = Command::new(service);
        command.arg("registrar").stdout(process::Stdio::null());
        // Si no puede, queda como estaba: lo registra la próxima versión que se instale.
        if let Ok(mut child) = command.spawn() {
            wait(&mut child, REGISTER_TIME);
        }
    }

    fn automatic(&self) -> bool {
        update::automatic()
    }

    fn set_automatic(&self, on: bool) -> io::Result<()> {
        update::set_automatic(on)
    }
}

/// Ejecuta el instalador sin ventanas y lo espera como mucho `limit`. Si tarda más, lo deja en
/// marcha: pararlo a medias sería peor. Mientras copia tiene puesta una copia del servicio de
/// antes: aunque no acabe, hay quien atienda la siguiente petición, y ella arregla lo que falte.
fn run(installer: &Path, limit: Duration) -> io::Result<Option<i32>> {
    // En la carpeta temporal de Windows podría escribir cualquiera.
    let temporary = installer.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut child = Command::new(installer)
        .args(["/S", "/UPDATE"])
        .env("TEMP", temporary)
        .env("TMP", temporary)
        .spawn()?;
    Ok(wait(&mut child, limit))
}

/// El código con el que acaba, o `None` si tarda más de `limit`: entonces sigue en marcha.
fn wait(child: &mut Child, limit: Duration) -> Option<i32> {
    let start = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return status.code();
        }
        if start.elapsed() >= limit {
            return None;
        }
        thread::sleep(POLL);
    }
}

struct Updater<T> {
    /// La carpeta del programa.
    folder: PathBuf,
    /// La versión instalada.
    current: Version,
    /// La clave pública de quien firma las versiones.
    key: &'static str,
    outside: T,
}

impl<T: Outside> Updater<T> {
    /// Hace lo que se le pide y deja dicho cómo ha ido.
    fn attend(&self, order: Order) -> u32 {
        // Si alguien lo tiene cogido, no se sabe si una app tiene que volver: no se toca nada.
        let Ok(mut status) = load_status(&self.downloads()) else {
            return exit::FAILED;
        };
        let current = self.current.to_string();
        if status.attempts.from != current {
            // Ya atiende otra versión: aquel intento acabó bien, aunque nadie lo esperara.
            status.attempts = Attempts::default();
        }
        status.installed = Some(current.clone());
        let idle = self.tidy(&mut status.attempts.app);
        let service = self.in_place(SERVICE_EXE);
        let result = match order {
            // Un error es solo que no se ha podido mirar. Si es automático, la app sigue con
            // `instalar`, que no espera por los intentos de antes.
            Order::Check => self
                .newest()
                .and_then(|newest| self.check(newest, &mut status))
                .map(drop),
            Order::Install => self.update(&service, &mut status, idle),
            Order::Scheduled => self.scheduled(&service, &mut status, idle),
            Order::Automatic(on) => self.outside.set_automatic(on).map_err(|error| {
                format!("No se ha podido guardar el ajuste: {error}. Vuelve a intentarlo.")
            }),
        };
        // La tarea no lee cómo acaba, y Windows apuntaría un error en su registro cada pocos minutos.
        let done = result.is_ok() || order == Order::Scheduled;
        status.error = result.err();
        // Si hay otro servicio, él atiende ya las peticiones. Este no sabe de qué versión es.
        if status.installed == Some(current) && self.changed(&service) {
            status.installed = None;
        }
        let said = write_status(&self.downloads(), &status).is_ok();
        match said && done {
            true => exit::DONE,
            false => exit::FAILED,
        }
    }

    fn downloads(&self) -> PathBuf {
        self.folder.join(FOLDER)
    }

    /// Arregla lo que quedara a medias otra vez y borra lo que sobra. `app` es la huella de la que
    /// tiene que volver: la olvida cuando ha vuelto o ya no está. Si hay un instalador en marcha, o
    /// no se puede saber, no toca nada y da falso.
    fn tidy(&self, app: &mut Option<String>) -> bool {
        let downloads = self.downloads();
        let mine = downloads.join(TIDYING);
        // Sin él, un instalador abierto ahora a mano podría apartar los programas mientras aquí se
        // borra lo apartado.
        let turn = fs::create_dir_all(&downloads).and_then(|()| retry(|| claim_new(&mine)));
        if turn.is_err() || !self.alone(&mine) {
            return false;
        }
        // Si un intento se cortó, la que hay en su sitio puede estar a medias o ser ya la nueva.
        app.take_if(|app| match retry(|| self.put_back(APP_EXE, app)) {
            Ok(()) => true,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        });
        for program in PROGRAMS {
            let path = self.folder.join(program);
            let mut aside = retry(|| self.aside(program)).unwrap_or_default();
            if !path.exists() {
                let last = aside.pop();
                if last.is_none_or(|last| retry(|| fs::rename(&last, &path)).is_err()) {
                    continue;
                }
            }
            if app.is_some() {
                // Todavía no ha podido volver, y está entre los apartados.
                continue;
            }
            for old in aside {
                // Los que siguen en uso se quedan para la próxima vez.
                let _ = fs::remove_file(old);
            }
        }
        for path in retry(|| files_in(&downloads)).unwrap_or_default() {
            if path != mine && !path.ends_with(STATUS_FILE) {
                let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path));
            }
        }
        true
    }

    /// ¿No hay otro instalador trabajando? Mientras trabaja, ninguno deja borrar su `.exe` de la
    /// carpeta de las actualizaciones: ni el que descarga el servicio ni el que alguien abre a mano.
    ///
    /// Los dos cogen primero el suyo, que aquí es `mine`, y después miran el del otro. Así, si
    /// empiezan a la vez, siempre hay uno que ve al otro. Los que no son de nadie se borran.
    fn alone(&self, mine: &Path) -> bool {
        let is_other = |path: &&PathBuf| {
            path.extension().is_some_and(|extension| extension == "exe") && *path != mine
        };
        let gone = |path: &PathBuf| retry(|| fs::remove_file(path)).is_ok() || !path.exists();
        retry(|| files_in(&self.downloads()))
            .is_ok_and(|files| files.iter().filter(is_other).all(gone))
    }

    /// Los que ha apartado un instalador, `<programa>.<N>.viejo`, de menor a mayor N.
    fn aside(&self, program: &str) -> io::Result<Vec<PathBuf>> {
        let number = |path: &PathBuf| -> Option<u32> {
            let name = path.file_name()?.to_str()?.strip_prefix(program)?;
            let number = name.strip_prefix('.')?.strip_suffix(".viejo")?;
            number.parse().ok()
        };
        let mut aside = files_in(&self.folder)?;
        aside.retain(|path| number(path).is_some());
        aside.sort_by_key(number);
        Ok(aside)
    }

    /// La última publicada, según adónde manda GitHub: es una sola petición sin contenido. No va
    /// firmado, así que solo sirve para saber si hay que mirar más. `None` si no se sabe.
    fn newest(&self) -> Result<Option<Version>, String> {
        let url = format!("{RELEASES}/latest/download/SHA256SUMS");
        let version = |there: String| {
            let there = there.strip_prefix(RELEASES)?.strip_prefix("/download/v")?;
            there.strip_suffix("/SHA256SUMS")?.parse().ok()
        };
        Ok(self.outside.redirect(&url)?.and_then(version))
    }

    /// Lo que hace la tarea cada pocos minutos: instalar la que haya si es automático y, si no, solo
    /// mirar. Si GitHub sigue mandando a la que ya se conocía, no pide nada más.
    fn scheduled(
        &self,
        service: &io::Result<Option<String>>,
        status: &mut UpdateStatus,
        idle: bool,
    ) -> Result<(), String> {
        let newest = self.newest()?;
        if let Some(version) = newest
            && status.latest == Some(version.to_string())
        {
            status.last_check = Some(now());
            if !self.due(version, status)? {
                return Ok(());
            }
        }
        let release = self.check(newest, status)?;
        match self.due(release.version, status)? {
            true => self.bring(&release, service, status, idle),
            false => Ok(()),
        }
    }

    /// ¿Tiene que instalar la tarea esa versión? Si ha fallado hace poco da un error, que es el motivo:
    /// todavía no le toca volver a intentarlo.
    fn due(&self, version: Version, status: &UpdateStatus) -> Result<bool, String> {
        if version <= self.current || !self.outside.automatic() {
            return Ok(false);
        }
        match waits(&status.attempts, version) {
            true => Err(status.attempts.error.clone()),
            false => Ok(true),
        }
    }

    /// Mira qué versión hay publicada y la apunta. `newest` es la última, si ya se sabe.
    fn check(&self, newest: Option<Version>, status: &mut UpdateStatus) -> Result<Release, String> {
        let read = |version: Option<Version>, file: &str| {
            let from = match version {
                Some(version) => format!("download/v{version}"),
                None => "latest/download".into(),
            };
            let url = format!("{RELEASES}/{from}/{file}");
            self.outside.text(&url, TEXT_LIMIT)
        };
        let sums = read(newest, "SHA256SUMS")?.ok_or(
            "No se ha encontrado la última versión en GitHub. Vuelve a intentarlo más tarde.",
        )?;
        // Entre un archivo y otro puede publicarse otra versión: la firma se pide a la de las huellas.
        let listed = || Release::listed(str::from_utf8(&sums).ok()?);
        let version = newest.or_else(|| listed().map(|release| release.version));
        let signature = read(version, "SHA256SUMS.minisig")?.ok_or(
            "La versión publicada todavía no está completa. Vuelve a intentarlo más tarde.",
        )?;
        let release = Release::signed(&sums, &signature, self.key)?;
        status.last_check = Some(now());
        status.latest = Some(release.version.to_string());
        Ok(release)
    }

    /// Instala la versión publicada si es más nueva que esta.
    fn update(
        &self,
        service: &io::Result<Option<String>>,
        status: &mut UpdateStatus,
        idle: bool,
    ) -> Result<(), String> {
        let release = self.check(self.newest()?, status)?;
        match release.version > self.current {
            true => self.bring(&release, service, status, idle),
            false => Ok(()),
        }
    }

    /// Descarga esa versión y la instala. `service` es la huella del servicio que había al empezar.
    fn bring(
        &self,
        release: &Release,
        service: &io::Result<Option<String>>,
        status: &mut UpdateStatus,
        idle: bool,
    ) -> Result<(), String> {
        if !idle {
            return Err(BUSY.into());
        }
        // Si alguien acaba de instalar otra a mano, lo que venga después es cosa de su servicio.
        if self.changed(service) {
            return Ok(());
        }
        // La app puede leerlo mientras tanto, y todavía no ha fallado nada.
        status.error = None;
        // Lo que falle a partir de aquí cuenta como intento, también la descarga: son varios megas y, sin
        // apuntarlo, se repetiría cada pocos minutos.
        self.note(status)?;
        let installer = self.download(release.version).inspect_err(|error| {
            status.attempts = self.attempt(release.version, error.clone(), &mut status.attempts);
        })?;
        let updated = self.replace(&installer, release, service, status);
        // Si sigue en marcha no se deja: se borrará la próxima vez.
        let _ = fs::remove_file(&installer);
        updated
    }

    /// Apunta cómo va todo, para que se sepa aunque esto se corte.
    fn note(&self, status: &UpdateStatus) -> Result<(), String> {
        write_status(&self.downloads(), status).map_err(|error| {
            format!(
                "No se ha podido escribir {STATUS_FILE} y no se ha instalado nada: {error}. Vuelve a \
                 intentarlo más tarde."
            )
        })
    }

    /// Un intento más de instalar esa versión, que empieza ahora. `before` son los que van.
    fn attempt(&self, version: Version, error: String, before: &mut Attempts) -> Attempts {
        Attempts {
            version: version.to_string(),
            count: tries(before, version) + 1,
            last: now(),
            error,
            from: self.current.to_string(),
            app: before.app.take(),
        }
    }

    /// Cambia los programas por los de la versión descargada, si nadie se ha adelantado a mano.
    /// `service` es la huella del servicio que había antes de descargarla.
    fn replace(
        &self,
        installer: &Path,
        release: &Release,
        service: &io::Result<Option<String>>,
        status: &mut UpdateStatus,
    ) -> Result<(), String> {
        let version = release.version;
        // Se suelta al salir, cuando ya no queda nada que cambiar ni que deshacer.
        let turn = retry_in_use(|| claim(installer));
        if !self.alone(installer) {
            return Err(BUSY.into());
        }
        // Se mira ahora, que ya no puede empezar nadie más.
        if self.changed(service) {
            return Ok(());
        }

        let error = format!(
            "La instalación de la versión {version} se cortó antes de acabar. Vuelve a intentarlo."
        );
        let mut attempts = self.attempt(version, error, &mut status.attempts);
        let before = self.programs().map(|[service, app]| {
            // Si la app de otro intento todavía no ha podido volver, la de antes sigue siendo ella.
            attempts.app = attempts.app.take().or(app);
            [service, attempts.app.clone()]
        });
        status.attempts = attempts;
        // Se apunta antes de ejecutarlo: si se corta, cuenta igual y se sabe qué app debe volver.
        let noted = self.note(status);
        let installed = noted.and(before).and_then(|before| match &turn {
            Ok(_) => self.install(installer, release, &before),
            Err(error) => Err(not_opened(version, error)),
        });
        match &installed {
            Ok(()) => {
                status.installed = Some(version.to_string());
                status.attempts = Attempts::default();
            }
            Err(error) => status.attempts.error.clone_from(error),
        }
        installed
    }

    /// Descarga el instalador de esa versión y da dónde lo ha dejado.
    fn download(&self, version: Version) -> Result<PathBuf, String> {
        let downloads = self.downloads();
        fs::create_dir_all(&downloads).map_err(|error| {
            format!(
                "No se ha podido crear la carpeta de las actualizaciones: {error}. Vuelve a \
                 instalar LightKilla."
            )
        })?;
        let name = format!("LightKilla_{version}_x64-setup.exe");
        let url = format!("{RELEASES}/download/v{version}/{name}");
        let installer = downloads.join(name);
        self.outside.download(&url, &installer, INSTALLER_LIMIT)?;
        Ok(installer)
    }

    /// Ejecuta el instalador descargado, si es el publicado. Si falla, vuelven los dos programas de
    /// antes, los de esas huellas.
    fn install(
        &self,
        installer: &Path,
        release: &Release,
        before: &[Option<String>; 2],
    ) -> Result<(), String> {
        let version = release.version;
        if retry_in_use(|| sha256_of(installer)).ok().as_ref() != Some(&release.sha256) {
            return Err(format!(
                "La descarga de la versión {version} no coincide con la publicada y no se instala. \
                 Vuelve a intentarlo más tarde."
            ));
        }
        let ended = self.outside.install(installer);
        let why = match &ended {
            // En silencio también acaba con un 0 cuando se salta algo que no ha podido copiar.
            Ok(Some(0)) if self.replaced(before) => return Ok(()),
            Ok(Some(0)) => "el instalador no ha copiado los programas".into(),
            Ok(Some(code)) => format!("el instalador ha fallado con el código {code}"),
            Ok(None) => {
                return Err(format!(
                    "La versión {version} ha tardado más de 5 minutos en instalarse. Espera unos \
                     minutos y vuelve a intentarlo."
                ));
            }
            Err(error) => return Err(not_opened(version, error)),
        };
        let back = self.undo(before);
        // Con un 2 ha parado él antes de registrar lo suyo. Si no, puede haber dejado la tarea como la
        // entiende la nueva, o ninguna, y no habría quien volviera a intentarlo.
        if back && !matches!(ended, Ok(Some(2))) {
            self.outside.register(&self.folder.join(SERVICE_EXE));
        }
        let what_now = match back {
            true => "Sigue la de antes: vuelve a intentarlo más tarde.",
            false => "Tampoco ha podido volver la de antes: vuelve a instalar LightKilla.",
        };
        Err(format!(
            "No se ha podido instalar la versión {version}: {why}. {what_now}"
        ))
    }

    /// Las huellas de los dos programas que hay: `None` si alguno falta.
    fn programs(&self) -> Result<[Option<String>; 2], String> {
        let read = |program: &str| {
            self.in_place(program).map_err(|error| {
                format!(
                    "No se ha podido leer {program} y no se ha instalado nada: {error}. Vuelve a \
                     intentarlo más tarde."
                )
            })
        };
        Ok([read(SERVICE_EXE)?, read(APP_EXE)?])
    }

    /// La huella del programa que está en su sitio, o `None` si no hay ninguno.
    fn in_place(&self, program: &str) -> io::Result<Option<String>> {
        match retry(|| sha256_of(&self.folder.join(program))) {
            Ok(sha256) => Ok(Some(sha256)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// ¿Hay ahora otro servicio que el de esa huella? Si no se puede leer, no se sabe y da falso.
    fn changed(&self, before: &io::Result<Option<String>>) -> bool {
        matches!((before, self.in_place(SERVICE_EXE)), (Ok(before), Ok(now)) if *before != now)
    }

    /// ¿Ha copiado el instalador los dos programas? `before` son las huellas de los de antes.
    fn replaced(&self, [service, app]: &[Option<String>; 2]) -> bool {
        // El que no se puede leer no cuenta: podría ser el de antes.
        let is_new = |program: &str, before: &Option<String>| {
            let now = self.in_place(program);
            now.is_ok_and(|now| now.is_some() && now != *before)
        };
        // Recién copiado, puede estar mirándolo un antivirus. Con la app basta lo que sigue.
        insist(|| self.in_place(SERVICE_EXE).is_ok());
        // La app ya podía ser la nueva: basta con que la de antes esté apartada y haya otra. Con el
        // servicio no, porque la que hay puede ser la copia que deja el instalador mientras copia.
        let is_another = || {
            let aside = |app: &String| retry(|| self.find(APP_EXE, app)).is_ok();
            self.folder.join(APP_EXE).exists() && app.as_ref().is_some_and(aside)
        };
        is_new(SERVICE_EXE, service) && (is_new(APP_EXE, app) || is_another())
    }

    /// Vuelve a poner los dos programas de esas huellas. Falso si alguno no ha podido volver. El
    /// del servicio va primero: con él se recupera el otro en la siguiente petición.
    fn undo(&self, [service, app]: &[Option<String>; 2]) -> bool {
        // Si no había, no hay nada que devolver.
        let back = |program: &str, before: &Option<String>| {
            before
                .as_ref()
                .is_none_or(|before| self.put_back(program, before).is_ok())
        };
        insist(|| {
            let service_back = back(SERVICE_EXE, service);
            // Un servicio nuevo con la app de antes ya no vería nada que instalar y se quedarían
            // así: si él no puede volver, ella solo vuelve cuando no hay otra.
            if !service_back && self.folder.join(APP_EXE).exists() {
                return false;
            }
            let app_back = back(APP_EXE, app);
            service_back && app_back
        })
    }

    /// Vuelve a poner el programa que tenía esa huella, si no está ya. [`io::ErrorKind::NotFound`]
    /// si no está tampoco entre los apartados.
    fn put_back(&self, program: &str, before: &str) -> io::Result<()> {
        let path = self.folder.join(program);
        if sha256_of(&path).is_ok_and(|sha256| sha256 == before) {
            return Ok(());
        }
        let old = self.find(program, before)?;
        let Err(error) = fs::rename(&old, &path) else {
            return Ok(());
        };
        // Si alguien ha abierto el nuevo no se puede sustituir, pero sí llevar a otra carpeta.
        let away = self
            .downloads()
            .join(format!("{program}.{}.viejo", process::id()));
        fs::rename(&path, &away).map_err(|_| error)?;
        fs::rename(&old, &path).inspect_err(|_| {
            // Mejor el nuevo que ninguno. Si es la carpeta lo que alguien tiene abierto, no se puede
            // renombrar nada hacia ella, pero sí copiar.
            let _ = fs::rename(&away, &path).or_else(|_| fs::copy(&old, &path).map(drop));
        })
    }

    /// Dónde está apartado el programa que tenía esa huella. No se busca por su número, porque
    /// puede quedar alguno de otra vez.
    fn find(&self, program: &str, before: &str) -> io::Result<PathBuf> {
        let mut missing = io::ErrorKind::NotFound.into();
        for path in self.aside(program)? {
            match sha256_of(&path) {
                Ok(sha256) if sha256 == before => return Ok(path),
                Ok(_) => {}
                // Podría ser este.
                Err(error) => missing = error,
            }
        }
        Err(missing)
    }
}

/// Los intentos que van con esa versión.
fn tries(attempts: &Attempts, version: Version) -> u32 {
    match attempts.version == version.to_string() {
        true => attempts.count,
        false => 0,
    }
}

/// ¿Tiene que esperar todavía la tarea para volver a intentar esa versión?
fn waits(attempts: &Attempts, version: Version) -> bool {
    let Some(failed) = tries(attempts, version).checked_sub(1) else {
        return false;
    };
    let wait = *WAITS.get(failed as usize).unwrap_or(&WEEK);
    // Si alguien ha atrasado el reloj no se sabe cuánto hace, y no se espera.
    now()
        .checked_sub(attempts.last)
        .is_some_and(|since| since < wait)
}

/// Lo repite unos segundos, hasta que dé cierto.
fn insist(attempt: impl Fn() -> bool) -> bool {
    for _ in 0..TRIES_IN_USE {
        if attempt() {
            return true;
        }
        thread::sleep(PAUSE_IN_USE);
    }
    false
}

/// Como [`retry`], pero insiste unos segundos. Si no existe, tampoco espera.
fn retry_in_use<T>(attempt: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..TRIES_IN_USE {
        match attempt() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => thread::sleep(PAUSE_IN_USE),
            result => return result,
        }
    }
    attempt()
}

/// Coge el archivo: hasta que se suelte nadie puede borrarlo ni cambiarlo, pero sí ejecutarlo.
fn claim(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true).share_mode(FILE_SHARE_READ).open(path)
}

/// Crea un archivo y lo coge. Al soltarlo lo borra Windows, aunque este programa se cierre de golpe.
fn claim_new(path: &Path) -> io::Result<File> {
    File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .access_mode(GENERIC_WRITE | DELETE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
}

fn not_opened(version: Version, error: &io::Error) -> String {
    format!(
        "No se ha podido abrir el instalador de la versión {version}: {error}. Comprueba que el \
         antivirus no lo bloquea y vuelve a intentarlo."
    )
}

/// En segundos desde 1970.
fn now() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

/// Lo que hay en la carpeta. Nada, si no existe.
fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    match fs::read_dir(folder) {
        Ok(entries) => entries.map(|entry| Ok(entry?.path())).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// La huella SHA-256 de un archivo, en hexadecimal y minúsculas.
fn sha256_of(path: &Path) -> io::Result<String> {
    let hash = Sha256::digest(fs::read(path)?);
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Una versión publicada.
#[derive(Debug, PartialEq, Eq)]
struct Release {
    version: Version,
    /// La huella SHA-256 de su instalador, en hexadecimal y minúsculas.
    sha256: String,
}

impl Release {
    /// La que anuncia `sums`, el archivo `SHA256SUMS`, si lo ha firmado el dueño de `key`.
    fn signed(sums: &[u8], signature: &[u8], key: &str) -> Result<Self, String> {
        if !is_signed(sums, signature, key) {
            return Err(
                "La versión publicada no lleva la firma de LightKilla y no se instala. Vuelve a \
                 intentarlo más tarde o desde otra red."
                    .into(),
            );
        }
        str::from_utf8(sums)
            .ok()
            .and_then(Self::listed)
            .ok_or_else(|| {
                "La versión publicada no trae el instalador que necesita este PC. Vuelve a \
                 intentarlo más tarde."
                    .into()
            })
    }

    /// La del único instalador que figura en `sums`.
    fn listed(sums: &str) -> Option<Self> {
        let mut installers = sums.lines().filter_map(|line| {
            // Como lo escribe `sha256sum`: huella, espacio, otro espacio o un asterisco, y nombre.
            let (sha256, name) = line.split_once(' ')?;
            let version = name
                .strip_prefix([' ', '*'])?
                .strip_prefix("LightKilla_")?
                .strip_suffix("_x64-setup.exe")?;
            Some((sha256, version.parse().ok()?))
        });
        let (sha256, version) = installers.next()?;
        let only = installers.next().is_none();
        let valid = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        (only && valid).then(|| Self {
            version,
            sha256: sha256.to_ascii_lowercase(),
        })
    }
}

fn is_signed(data: &[u8], signature: &[u8], key: &str) -> bool {
    let signature = str::from_utf8(signature).map(Signature::decode);
    let (Ok(key), Ok(Ok(signature))) = (PublicKey::decode(key), signature) else {
        return false;
    };
    // `false`: el formato antiguo de minisign no vale.
    key.verify(data, &signature, false).is_ok()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::env;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::process::Stdio;
    use std::rc::Rc;

    use lightkilla_core::testing::{Folder, NOTHING, READING, hold, hold_briefly};
    use lightkilla_core::update::read_status;

    use super::*;

    // Firmado con minisign 0.12 y una clave de prueba. La secreta no se ha guardado.
    const SUMS: &[u8] = include_bytes!("../tests/data/SHA256SUMS");
    const SIGNATURE: &str = include_str!("../tests/data/SHA256SUMS.minisig");
    const TEST_KEY: &str = include_str!("../tests/data/prueba.pub");
    const SHA256: &str = "163ad5e87bebcec6d7ff2f73209d71a285512227a7f11475a3315f5b1304dbd2";

    /// Como las escribe minisign: primero la firma del archivo y después la del comentario.
    fn signature(of_file: &str, of_comment: &str) -> String {
        format!(
            "untrusted comment: firma de prueba\n{of_file}\ntrusted comment: LightKilla 0.3.0\n\
             {of_comment}\n"
        )
    }

    #[test]
    fn una_firma_buena_da_la_version_y_su_huella() {
        let expected = Release {
            version: Version(0, 3, 0),
            sha256: SHA256.into(),
        };
        let signed = Release::signed(SUMS, SIGNATURE.as_bytes(), TEST_KEY);
        assert_eq!(signed, Ok(expected));
    }

    #[test]
    fn si_cambia_un_byte_la_firma_no_vale() {
        for position in (0..SUMS.len()).step_by(12) {
            let mut sums = SUMS.to_vec();
            sums[position] ^= 1;
            let signed = Release::signed(&sums, SIGNATURE.as_bytes(), TEST_KEY);
            assert!(signed.is_err(), "{position}");
        }
        // El comentario también va firmado.
        let comment = SIGNATURE.replace("LightKilla 0.3.0", "LightKilla 0.4.0");
        assert!(Release::signed(SUMS, comment.as_bytes(), TEST_KEY).is_err());
    }

    /// Todas son firmas buenas, pero no para esto.
    #[test]
    fn otra_firma_no_vale() {
        let rejected = |signature: &str| {
            assert!(Release::signed(SUMS, signature.as_bytes(), TEST_KEY).is_err());
        };

        let other_key = "clave\nRWR6smA3HalQW8hCNvDB0CJgh5JOOMBeBsdvTNCjUSG6Bs02PNtPtOt4";
        let comment = "F74AG/xL9BsTkqqt4WUZi/E/4DFGkvaR2AO6oE9Q/FOPk3aSVdUwfit6rROqQyawd0Wel6bVTywhmvvnv7o8Dw==";
        let by_other = signature(
            "RUR6smA3HalQW6hdHMezgp3KZuluhHqx/txx4lZKjpCZnG/U9+Vk1EvRp6mbvYx8uzTKPUP+fieRLR+++UGEYUM6qRMW4nFHMwo=",
            comment,
        );
        assert!(is_signed(SUMS, by_other.as_bytes(), other_key));
        rejected(&by_other);
        // La misma con el identificador de la clave buena, que no va firmado.
        rejected(&signature(
            "RUSQ6aN5Ed1swahdHMezgp3KZuluhHqx/txx4lZKjpCZnG/U9+Vk1EvRp6mbvYx8uzTKPUP+fieRLR+++UGEYUM6qRMW4nFHMwo=",
            comment,
        ));

        let of_other_file = signature(
            "RUSQ6aN5Ed1swSoKPbJK2jtvFbYmj6s8lBD3x7av8ExIJpUDEH3TASJK1rqrlH8yERucBvgZ63jRD+2QmQ7vo45QXSvk+0+RWwY=",
            "m/UskFxYy2B/76CSOIe1wOwvoQwAN/hX4ojT+25n3Z6c+HMawjbgJlJ8JISY9c2RP9jDX/3oX/9/4TX+Sp7GCA==",
        );
        assert!(is_signed(
            b"otro archivo\n",
            of_other_file.as_bytes(),
            TEST_KEY
        ));
        rejected(&of_other_file);

        let old_format = signature(
            "RWSQ6aN5Ed1swUs0LEioxbkrhrRAgJiK8rmzPpRGlv8EHJDZ2GwcSVqKfg5jjsJ+iHdCIEmllZ6cEtcyuFvct4/fnQ62rGFVXgo=",
            "CofDyRo7YwPG9rSK1LhCEsNgR0i1+bA7YUlOYa2Ry0VQSmfJDc945r+zz0hvp0kHO8rHarq5Hq85vyOybhjPDw==",
        );
        let accepting_it = PublicKey::decode(TEST_KEY).unwrap().verify(
            SUMS,
            &Signature::decode(&old_format).unwrap(),
            true,
        );
        assert!(accepting_it.is_ok());
        rejected(&old_format);
    }

    /// Lo que puede dar una wifi que enseña su propia página.
    #[test]
    fn lo_que_no_es_una_firma_no_vale() {
        let page = "<html>\n<p>Inicia sesión en la wifi</p>\n</html>\n";
        for signature in [
            page.as_bytes(),
            b"",
            &[0xff; 300],
            &SIGNATURE.as_bytes()[..200],
        ] {
            assert!(Release::signed(SUMS, signature, TEST_KEY).is_err());
        }
        let error = Release::signed(page.as_bytes(), page.as_bytes(), TEST_KEY).unwrap_err();
        assert!(error.contains("no lleva la firma de LightKilla"), "{error}");
    }

    #[test]
    fn la_version_de_este_programa_se_lee() {
        assert!(env!("CARGO_PKG_VERSION").parse::<Version>().is_ok());
    }

    #[test]
    fn la_clave_del_programa_se_lee_y_no_es_la_de_prueba() {
        assert!(PublicKey::decode(PUBLIC_KEY).is_ok());
        assert!(Release::signed(SUMS, SIGNATURE.as_bytes(), PUBLIC_KEY).is_err());
    }

    #[test]
    fn el_instalador_puede_ir_con_otros_archivos() {
        let other = "0".repeat(64);
        let expected = Release {
            version: Version(1, 20, 3),
            sha256: SHA256.into(),
        };
        for name in [
            " LightKilla_1.20.3_x64-setup.exe",
            "*LightKilla_1.20.3_x64-setup.exe",
        ] {
            let sums = format!(
                "{other}  CHANGELOG.md\n{SHA256} {name}\n{other}  LightKilla_1.20.3_arm64-setup.exe\n"
            );
            assert_eq!(Release::listed(&sums).as_ref(), Some(&expected), "{name}");
            let (upper, windows) = (SHA256.to_uppercase(), sums.replace('\n', "\r\n"));
            let sums = windows.replace(SHA256, &upper);
            assert_eq!(Release::listed(&sums).as_ref(), Some(&expected), "{name}");
        }
    }

    #[test]
    fn sin_un_unico_instalador_bien_escrito_no_hay_version() {
        const NAME: &str = "LightKilla_0.3.0_x64-setup.exe";
        let (short, long) = (&SHA256[1..], format!("0{SHA256}"));
        let odd = SHA256.replacen('1', "g", 1);
        for sums in [
            String::new(),
            "\n".into(),
            "<html></html>".into(),
            format!("{SHA256}  CHANGELOG.md"),
            // Dos: no se sabría cuál vale.
            format!("{SHA256}  {NAME}\n{SHA256}  {NAME}"),
            format!("{SHA256}  {NAME}\n{SHA256}  LightKilla_0.4.0_x64-setup.exe"),
            format!("{SHA256}  {NAME}\n{short}  {NAME}"),
            // La huella.
            format!("{short}  {NAME}"),
            format!("{long}  {NAME}"),
            format!("{odd}  {NAME}"),
            format!("  {NAME}"),
            NAME.into(),
            // El nombre.
            format!("{SHA256}  ../{NAME}"),
            format!("{SHA256}  ..\\{NAME}"),
            format!("{SHA256}  C:\\{NAME}"),
            format!("{SHA256}  LightKilla_../../0.3.0_x64-setup.exe"),
            format!("{SHA256}  LightKilla_0.3.0_arm64-setup.exe"),
            format!("{SHA256}  LightKilla_0.3.0_x86-setup.exe"),
            format!("{SHA256}  LightKilla_v0.3.0_x64-setup.exe"),
            format!("{SHA256}  LightKilla_0.3_x64-setup.exe"),
            format!("{SHA256}  LightKilla__x64-setup.exe"),
            format!("{SHA256}  {NAME}.txt"),
            format!("{SHA256}  Otra_0.3.0_x64-setup.exe"),
            format!("{SHA256}    {NAME}"),
            format!("{SHA256}\t{NAME}"),
        ] {
            assert_eq!(Release::listed(&sums), None, "{sums:?}");
        }
    }

    /// El instalador al que corresponde la huella de `SUMS`.
    const SETUP: &[u8] = b"instalador de mentira\n";

    const SERVICE: &str = "lightkilla-servicio.exe";
    const APP: &str = "lightkilla.exe";

    const OLD: [&str; 2] = [
        "lightkilla-servicio.exe: servicio 0.2.0",
        "lightkilla.exe: app 0.2.0",
    ];
    const NEW: [&str; 2] = [
        "lightkilla-servicio.exe: servicio 0.3.0",
        "lightkilla.exe: app 0.3.0",
    ];

    /// Lo que hace el instalador de verdad con los programas, paso a paso. Si se corta, se queda en
    /// cualquiera.
    const STEPS: [fn(&Path); 5] = [
        |folder| drop(set_aside(folder, APP)),
        // Hasta que copia el nuevo deja una copia del de antes: siempre hay quien atienda.
        |folder| {
            fs::copy(set_aside(folder, SERVICE), folder.join(SERVICE)).unwrap();
        },
        |folder| fs::write(folder.join(APP), "app 0.").unwrap(),
        |folder| fs::write(folder.join(APP), "app 0.3.0").unwrap(),
        |folder| fs::write(folder.join(SERVICE), "servicio 0.3.0").unwrap(),
    ];

    /// Lo aparta como el instalador, con un número mayor que los que haya, y da dónde ha quedado.
    fn set_aside(folder: &Path, program: &str) -> PathBuf {
        let aside = |n: u32| folder.join(format!("{program}.{n}.viejo"));
        let last = (1..20).rev().find(|&n| aside(n).exists());
        let aside = aside(last.unwrap_or(0) + 1);
        fs::rename(folder.join(program), &aside).unwrap();
        aside
    }

    fn run_steps(folder: &Path, steps: &[fn(&Path)]) {
        steps.iter().for_each(|step| step(folder));
    }

    type Answer = Result<Option<Vec<u8>>, String>;
    /// Lo que hace el instalador, que recibe la carpeta del programa.
    type Installer = Box<dyn Fn(&Path) -> io::Result<Option<i32>>>;

    /// Una red, un instalador y un registro de Windows de mentira.
    struct Fake {
        /// Adónde manda la dirección de la última versión.
        newest: Result<Option<String>, String>,
        sums: Answer,
        signature: Answer,
        /// La que se da en la dirección de la última versión, si no es la misma.
        signature_of_latest: Option<Vec<u8>>,
        setup: Result<Vec<u8>, String>,
        installer: Installer,
        automatic: bool,
        /// Si se puede cambiar el registro.
        writable: bool,
        /// Si un antivirus mira lo que se descarga.
        scanned: bool,
        /// Lo que pasa en el PC mientras la red contesta. Recibe la dirección.
        meanwhile: Box<dyn Fn(&str)>,
        /// Lo que se le ha pedido, en orden.
        asked: RefCell<Vec<String>>,
    }

    impl Fake {
        fn note(&self, what: String) {
            self.asked.borrow_mut().push(what);
        }
    }

    impl Outside for &Fake {
        fn redirect(&self, url: &str) -> Result<Option<String>, String> {
            assert_eq!(url, format!("{RELEASES}/latest/download/SHA256SUMS"));
            (self.meanwhile)(url);
            self.newest.clone()
        }

        fn text(&self, url: &str, limit: usize) -> Answer {
            self.note(format!("{url} {limit}"));
            (self.meanwhile)(url);
            let of_latest = url
                .contains("/latest/")
                .then_some(&self.signature_of_latest);
            match (url.ends_with(".minisig"), of_latest) {
                (true, Some(Some(other))) => Ok(Some(other.clone())),
                (true, _) => self.signature.clone(),
                (false, _) => self.sums.clone(),
            }
        }

        fn download(&self, url: &str, to: &Path, limit: u64) -> Result<(), String> {
            self.note(format!("{url} {limit}"));
            fs::write(to, self.setup.clone()?).unwrap();
            if self.scanned {
                hold_briefly(to, NOTHING);
            }
            (self.meanwhile)(url);
            Ok(())
        }

        fn install(&self, installer: &Path) -> io::Result<Option<i32>> {
            let downloads = installer.parent().unwrap();
            assert_eq!(downloads.file_name().unwrap(), "actualizaciones");
            assert_eq!(fs::read(installer).unwrap(), SETUP);
            let name = installer.file_name().unwrap().to_str().unwrap();
            self.note(format!("ejecutar {name}"));
            (self.installer)(downloads.parent().unwrap())
        }

        fn register(&self, service: &Path) {
            let version = fs::read_to_string(service).unwrap();
            self.note(format!("registrar con el {version}"));
        }

        fn automatic(&self) -> bool {
            self.automatic
        }

        fn set_automatic(&self, on: bool) -> io::Result<()> {
            self.note(format!("automáticas {on}"));
            match self.writable {
                true => Ok(()),
                false => Err(io::Error::from_raw_os_error(5)),
            }
        }
    }

    /// Una 0.2.0 instalada en una carpeta temporal y una 0.3.0 publicada que se instala bien. Lo que
    /// use esa carpeta se declara después: así se suelta antes de borrarla.
    struct Scene {
        fake: Fake,
        folder: Folder,
    }

    impl Scene {
        fn new(test: &str) -> Self {
            Self::with_installer(test, |folder| {
                run_steps(folder, &STEPS);
                Ok(Some(0))
            })
        }

        fn with_installer(
            test: &str,
            installer: impl Fn(&Path) -> io::Result<Option<i32>> + 'static,
        ) -> Self {
            let fake = Fake {
                newest: Ok(Some(format!("{RELEASES}/download/v0.3.0/SHA256SUMS"))),
                sums: Ok(Some(SUMS.into())),
                signature: Ok(Some(SIGNATURE.into())),
                signature_of_latest: None,
                setup: Ok(SETUP.into()),
                installer: Box::new(installer),
                automatic: true,
                writable: true,
                scanned: false,
                meanwhile: Box::new(|_| ()),
                asked: RefCell::default(),
            };
            let folder = Folder::new(&format!("actualizar-{test}"));
            let scene = Self { fake, folder };
            scene.write(SERVICE, "servicio 0.2.0");
            scene.write(APP, "app 0.2.0");
            scene
        }

        fn path(&self, name: &str) -> PathBuf {
            self.folder.0.join(name)
        }

        fn write(&self, name: &str, content: &str) {
            let path = self.path(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        /// Lo que dejó dicho otra petición.
        fn said(&self, status: &UpdateStatus) {
            write_status(&self.path(FOLDER), status).unwrap();
        }

        /// El código con el que acaba la orden y lo que deja dicho. La atiende el servicio que haya
        /// en la carpeta, como en Windows: si no hay ninguno, o está a medias, no la atiende nadie.
        fn attend(&self, order: Order) -> (u32, UpdateStatus) {
            let service = fs::read_to_string(self.path(SERVICE)).unwrap();
            self.attend_as(service.strip_prefix("servicio ").unwrap(), order)
        }

        fn attend_as(&self, version: &str, order: Order) -> (u32, UpdateStatus) {
            let code = self.updater(version).attend(order);
            (code, read_status(&self.path(FOLDER)))
        }

        fn updater(&self, version: &str) -> Updater<&Fake> {
            Updater {
                folder: self.folder.0.clone(),
                current: version.parse().unwrap(),
                key: TEST_KEY,
                outside: &self.fake,
            }
        }

        fn asked(&self) -> Vec<String> {
            self.fake.asked.take()
        }

        /// Todo lo que hay en la carpeta del programa, menos el estado, con su contenido.
        fn files(&self) -> Vec<String> {
            let mut files = Vec::new();
            for prefix in ["", "actualizaciones/"] {
                let entries = fs::read_dir(self.path(prefix));
                for entry in entries.into_iter().flatten().flatten() {
                    let name = entry.file_name().into_string().unwrap();
                    if name == FOLDER || name == STATUS_FILE {
                        continue;
                    }
                    let content = match fs::read(entry.path()) {
                        Ok(data) if data.len() < 100 => String::from_utf8(data).unwrap(),
                        Ok(_) => "en marcha".into(),
                        Err(_) => "carpeta".into(),
                    };
                    files.push(format!("{prefix}{name}: {content}"));
                }
            }
            files.sort();
            files
        }

        /// Los programas que hay, sin contar los apartados.
        fn programs(&self) -> Vec<String> {
            let mut files = self.files();
            files.retain(|file| !file.contains(".viejo"));
            files
        }
    }

    /// Un programa en marcha: una copia del de estas pruebas, que se cierra al soltarlo.
    struct Running(Child);

    impl Running {
        fn start(path: &Path) -> Self {
            fs::copy(env::current_exe().unwrap(), path).unwrap();
            Self::open(path)
        }

        fn open(path: &Path) -> Self {
            let child = Command::new(path)
                .args(["--ignored", "--exact", "update::tests::espera"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn();
            Self(child.unwrap())
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            // También le cierra la entrada.
            self.0.wait().unwrap();
        }
    }

    #[test]
    #[ignore = "no comprueba nada: es lo que hacen los programas en marcha de otras pruebas"]
    fn espera() {
        let _ = io::stdin().read_line(&mut String::new());
    }

    #[test]
    fn solo_valen_las_ordenes_de_la_lista() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|&arg| arg.into()).collect();
            parse(&args)
        };
        for (args, order) in [
            (&["buscar"][..], Order::Check),
            (&["instalar"], Order::Install),
            (&["automaticas", "si"], Order::Automatic(true)),
            (&["automaticas", "no"], Order::Automatic(false)),
            (&["programada"], Order::Scheduled),
        ] {
            assert_eq!(parse(args), Some(order));
        }
        for args in [
            &[][..],
            &[""],
            &["BUSCAR"],
            &["buscar", ""],
            &["buscar", "https://example.com/"],
            &["instalar", "0.3.0"],
            &["instalar", "si"],
            &["automaticas"],
            &["automaticas", "sí"],
            &["automaticas", "si", "no"],
            &["automaticas si"],
            &["programada", "si"],
            &["si"],
            &["actualizar", "buscar"],
        ] {
            assert_eq!(parse(args), None, "{args:?}");
        }
    }

    /// Solo con órdenes que no valen: las demás harían cosas de verdad.
    #[test]
    fn unas_ordenes_que_no_valen_no_hacen_nada() {
        for args in [&[][..], &["basura"], &["instalar", "0.3.0"]] {
            let args: Vec<String> = args.iter().map(|&arg| arg.into()).collect();
            assert_eq!(serve(&args), 2, "{args:?}");
        }
        let downloads = env::current_exe().unwrap().with_file_name(FOLDER);
        assert!(!downloads.exists());
    }

    /// Tres intentos seguidos de instalar una versión desde la 0.2.0, el último ahora mismo.
    fn three_attempts(version: &str) -> Attempts {
        Attempts {
            version: version.into(),
            count: 3,
            last: now(),
            error: "Lo que falló.".into(),
            from: "0.2.0".into(),
            app: None,
        }
    }

    #[test]
    fn buscar_dice_que_version_hay_y_no_la_instala() {
        let scene = Scene::new("buscar");
        scene.said(&UpdateStatus {
            error: Some("Algo de antes.".into()),
            ..UpdateStatus::default()
        });
        let (code, status) = scene.attend(Order::Check);
        let ago = now() - status.last_check.unwrap();
        assert!(ago < 60, "{ago}");
        let expected = UpdateStatus {
            last_check: status.last_check,
            latest: Some("0.3.0".into()),
            installed: Some("0.2.0".into()),
            ..UpdateStatus::default()
        };
        assert_eq!((code, status), (0, expected));
        assert_eq!(
            scene.asked(),
            [
                "https://github.com/mmgonzalez66/LightKilla/releases/download/v0.3.0/SHA256SUMS 65536",
                "https://github.com/mmgonzalez66/LightKilla/releases/download/v0.3.0/SHA256SUMS.minisig 65536",
            ]
        );
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn si_no_se_puede_comprobar_se_conserva_lo_que_se_sabia() {
        let known = UpdateStatus {
            last_check: Some(7),
            latest: Some("0.2.5".into()),
            error: None,
            installed: Some("0.2.0".into()),
            attempts: three_attempts("0.2.5"),
        };
        let published = |data: &[u8]| Ok(Some(data.to_vec()));
        let offline = || Err("Sin conexión.".to_string());
        for (sums, signature, reason) in [
            (offline(), published(SIGNATURE.as_bytes()), "Sin conexión."),
            (published(SUMS), offline(), "Sin conexión."),
            // Ya hay versiones publicadas: que no esté es que algo va mal.
            (
                Ok(None),
                published(SIGNATURE.as_bytes()),
                "No se ha encontrado la última versión",
            ),
            (published(SUMS), Ok(None), "todavía no está completa"),
            (published(SUMS), published(b"nada"), "no lleva la firma"),
            (
                published(b"nada"),
                published(SIGNATURE.as_bytes()),
                "no lleva la firma",
            ),
        ] {
            for order in [Order::Check, Order::Install, Order::Scheduled] {
                let mut scene = Scene::new("sin-comprobar");
                scene.fake.sums = sums.clone();
                scene.fake.signature = signature.clone();
                scene.said(&known);
                let (code, status) = scene.attend(order);
                let error = status.error.clone().unwrap();
                assert!(error.contains(reason), "{error}");
                let expected = UpdateStatus {
                    error: Some(error),
                    ..known.clone()
                };
                let failed = u32::from(order != Order::Scheduled);
                assert_eq!((code, status), (failed, expected), "{order:?}");
                assert!(scene.asked().len() <= 2, "{order:?}");
                assert_eq!(scene.files(), OLD);
            }
        }
    }

    /// Lo que contesta GitHub si se publica otra justo mientras se mira: cada archivo de «la última» puede ser
    /// de una distinta.
    #[test]
    fn la_firma_es_de_la_misma_version_que_las_huellas() {
        for order in [Order::Check, Order::Install, Order::Scheduled] {
            for newest in [Some("0.3.0"), None] {
                let mut scene = Scene::new("se-publica-otra");
                scene.fake.newest =
                    Ok(newest.map(|version| format!("{RELEASES}/download/v{version}/SHA256SUMS")));
                scene.fake.signature_of_latest = Some("de otra versión".into());
                let (code, status) = scene.attend(order);
                assert_eq!((code, status.error), (0, None), "{order:?} {newest:?}");
                assert_eq!(status.latest.unwrap(), "0.3.0");
            }
        }
    }

    #[test]
    fn instalar_pone_la_version_nueva() {
        let mut scene = Scene::new("instalar");
        // Es lo que se pide a mano: da igual que las automáticas estén apagadas.
        scene.fake.automatic = false;
        scene.said(&UpdateStatus {
            error: Some("Algo de antes.".into()),
            ..UpdateStatus::default()
        });
        let (code, status) = scene.attend(Order::Install);
        let expected = UpdateStatus {
            last_check: status.last_check,
            latest: Some("0.3.0".into()),
            installed: Some("0.3.0".into()),
            ..UpdateStatus::default()
        };
        assert_eq!((code, &status), (0, &expected));
        assert_eq!(
            scene.asked()[2..],
            [
                "https://github.com/mmgonzalez66/LightKilla/releases/download/v0.3.0/LightKilla_0.3.0_x64-setup.exe 67108864",
                "ejecutar LightKilla_0.3.0_x64-setup.exe",
            ]
        );
        assert_eq!(
            scene.files(),
            [
                "lightkilla-servicio.exe.1.viejo: servicio 0.2.0",
                "lightkilla-servicio.exe: servicio 0.3.0",
                "lightkilla.exe.1.viejo: app 0.2.0",
                "lightkilla.exe: app 0.3.0",
            ]
        );

        // La siguiente petición la atiende ya la nueva, y borra lo apartado.
        let (code, status) = scene.attend(Order::Install);
        assert_eq!(
            (code, status.error, status.installed),
            (0, None, expected.installed)
        );
        assert_eq!(scene.asked().len(), 2);
        assert_eq!(scene.files(), NEW);
    }

    #[test]
    fn una_version_igual_o_mas_vieja_no_se_instala() {
        for current in ["0.3.0", "0.3.1", "0.10.0", "1.0.0"] {
            for order in [Order::Install, Order::Scheduled] {
                let scene = Scene::new("no-es-nueva");
                scene.write(SERVICE, &format!("servicio {current}"));
                let files = scene.files();
                let (code, status) = scene.attend(order);
                let expected = UpdateStatus {
                    last_check: status.last_check,
                    latest: Some("0.3.0".into()),
                    installed: Some(current.into()),
                    ..UpdateStatus::default()
                };
                assert_eq!((code, status), (0, expected), "{current} {order:?}");
                assert_eq!(scene.asked().len(), 2);
                assert_eq!(scene.files(), files);
            }
        }
    }

    #[test]
    fn la_programada_solo_instala_si_es_automatico() {
        for (automatic, asked, installed) in [(true, 4, "0.3.0"), (false, 2, "0.2.0")] {
            let mut scene = Scene::new("programada");
            scene.fake.automatic = automatic;
            let (code, status) = scene.attend(Order::Scheduled);
            let expected = UpdateStatus {
                last_check: status.last_check,
                latest: Some("0.3.0".into()),
                installed: Some(installed.into()),
                ..UpdateStatus::default()
            };
            assert_eq!((code, status), (0, expected));
            assert_eq!(scene.asked().len(), asked);
        }
    }

    /// Al buscar con las automáticas encendidas, la app sigue con la instalación si no hay ningún error: el
    /// de un intento de antes la pararía. Si no llega a seguir, la tarea vuelve a dejar el motivo.
    #[test]
    fn buscar_no_se_para_en_lo_que_fallo_antes() {
        // En la primera espera y en la de una semana.
        for count in [1, 8] {
            let scene = Scene::new("buscar-tras-fallar");
            let attempts = Attempts {
                count,
                ..three_attempts("0.3.0")
            };
            scene.said(&UpdateStatus {
                latest: Some("0.3.0".into()),
                error: Some(attempts.error.clone()),
                attempts: attempts.clone(),
                ..UpdateStatus::default()
            });
            let (code, status) = scene.attend(Order::Check);
            assert_eq!((code, status.error), (0, None), "{count}");
            assert_eq!(status.attempts, attempts);
            let (_, status) = scene.attend(Order::Scheduled);
            assert_eq!(status.error, Some(attempts.error), "{count}");
            assert_eq!(scene.programs(), OLD);

            let (code, status) = scene.attend(Order::Install);
            assert_eq!((code, status.error), (0, None), "{count}");
            assert_eq!(scene.programs(), NEW);
        }
    }

    #[test]
    fn automaticas_solo_cambia_el_ajuste() {
        let known = UpdateStatus {
            last_check: Some(7),
            latest: Some("0.3.0".into()),
            error: None,
            installed: Some("0.2.0".into()),
            attempts: three_attempts("0.3.0"),
        };
        for on in [true, false] {
            let mut scene = Scene::new("automaticas");
            scene.said(&known);
            assert_eq!(scene.attend(Order::Automatic(on)), (0, known.clone()));
            assert_eq!(scene.asked(), [format!("automáticas {on}")]);

            scene.fake.writable = false;
            let (code, status) = scene.attend(Order::Automatic(on));
            let error = status.error.clone().unwrap();
            assert!(error.contains("No se ha podido guardar"), "{error}");
            let expected = UpdateStatus {
                error: Some(error),
                ..known.clone()
            };
            assert_eq!((code, status), (1, expected));
        }
    }

    /// Puede haberla puesto el usuario, o un instalador al que ya no esperaba nadie.
    #[test]
    fn cada_peticion_dice_que_version_hay_instalada() {
        for known in [None, Some("0.1.0"), Some("0.3.0")] {
            for order in [Order::Check, Order::Automatic(true), Order::Scheduled] {
                let mut scene = Scene::new("instalada");
                scene.fake.automatic = false;
                scene.said(&UpdateStatus {
                    installed: known.map(Into::into),
                    ..UpdateStatus::default()
                });
                let (code, status) = scene.attend(order);
                assert_eq!(code, 0);
                assert_eq!(status.installed.unwrap(), "0.2.0", "{known:?} {order:?}");
            }
        }
    }

    #[test]
    fn lo_que_no_se_ha_descargado_bien_no_se_ejecuta() {
        for (setup, reason, attempts) in [
            (
                Err("La descarga se ha cortado.".into()),
                "La descarga se ha cortado.",
                1,
            ),
            (
                Ok(b"Instalador de mentira\n".to_vec()),
                "0.3.0 no coincide con la publicada",
                1,
            ),
            (Ok(vec![]), "0.3.0 no coincide con la publicada", 1),
        ] {
            let mut scene = Scene::new("mal-descargado");
            scene.fake.setup = setup;
            let (code, status) = scene.attend(Order::Install);
            let error = status.error.unwrap();
            assert!(error.contains(reason), "{error}");
            assert_eq!((code, status.installed.as_deref()), (1, Some("0.2.0")));
            assert_eq!(status.attempts.count, attempts);
            assert_eq!(scene.asked().len(), 3, "{reason}");
            assert_eq!(scene.files(), OLD);
        }
    }

    #[test]
    fn si_el_instalador_no_se_abre_lo_dice() {
        let blocked = |_: &Path| Err(io::Error::from_raw_os_error(225));
        let scene = Scene::with_installer("no-se-abre", blocked);
        let (code, status) = scene.attend(Order::Install);
        let error = status.error.unwrap();
        assert!(
            error.contains("No se ha podido abrir el instalador"),
            "{error}"
        );
        assert!(error.contains("225"), "{error}");
        assert_eq!((code, status.installed.as_deref()), (1, Some("0.2.0")));
        assert_eq!(scene.files(), OLD);
    }

    /// La que falla siempre no puede descargarse cada pocos minutos.
    #[test]
    fn la_programada_espera_cada_vez_mas_y_al_final_una_semana() {
        const HOUR: u64 = 60 * 60;
        const WEEK: u64 = 7 * 24 * HOUR;
        let scene = Scene::with_installer("falla-siempre", |_| Ok(Some(2)));
        let tries = |order| {
            let (code, status) = scene.attend(order);
            // Aunque no lo intente, se sabe por qué no está instalada.
            let error = status.error.unwrap();
            assert!(error.contains("código 2"), "{error}");
            assert_eq!(code == 0, order == Order::Scheduled);
            match scene.asked().len() {
                4 => true,
                // Le basta con adónde manda GitHub.
                0 => false,
                other => panic!("{other}"),
            }
        };
        let move_last = |change: &dyn Fn(u64) -> u64| {
            let mut status = read_status(&scene.path(FOLDER));
            status.attempts.last = change(status.attempts.last);
            scene.said(&status);
        };
        assert!(tries(Order::Scheduled));
        let waits = [
            HOUR / 4,
            HOUR,
            4 * HOUR,
            12 * HOUR,
            24 * HOUR,
            24 * HOUR,
            24 * HOUR,
            WEEK,
            WEEK,
        ];
        for wait in waits {
            assert!(!tries(Order::Scheduled), "{wait}");
            move_last(&|last| last - wait + 60);
            assert!(!tries(Order::Scheduled), "{wait}");
            move_last(&|last| last - 60);
            assert!(tries(Order::Scheduled), "{wait}");
        }

        // Quien lo pide a mano no espera. Y la semana cuenta desde el último intento.
        move_last(&|last| last - WEEK + 60);
        assert!(tries(Order::Install));
        assert!(!tries(Order::Scheduled));

        // Alguien ha atrasado el reloj: el último intento queda en el futuro.
        move_last(&|last| last + 60 * 60);
        assert!(tries(Order::Scheduled));
        assert!(!tries(Order::Scheduled));
    }

    /// Deja la versión como si el último intento hubiera sido hace una semana.
    fn a_week_later(scene: &Scene) {
        let mut status = read_status(&scene.path(FOLDER));
        status.attempts.last -= WEEK;
        scene.said(&status);
    }

    /// Una descarga que se corta siempre no puede repetirse cada pocos minutos: son varios megas.
    #[test]
    fn una_descarga_cortada_cuenta_y_no_poder_mirar_no() {
        let mut scene = Scene::with_installer("corte-de-red", |_| Ok(Some(2)));
        let attend = |scene: &Scene, reason: &str, count: u32, asked: usize| {
            let (_, status) = scene.attend(Order::Scheduled);
            let error = status.error.unwrap();
            assert!(error.contains(reason), "{error}");
            assert_eq!(status.attempts.count, count);
            assert_eq!(scene.asked().len(), asked);
        };
        attend(&scene, "código 2", 1, 4);
        a_week_later(&scene);
        scene.fake.setup = Err("La descarga se ha cortado.".into());
        attend(&scene, "La descarga se ha cortado.", 2, 3);
        attend(&scene, "La descarga se ha cortado.", 2, 0);
        a_week_later(&scene);
        scene.fake.newest = Err("Respuesta 429.".into());
        attend(&scene, "Respuesta 429.", 2, 0);
        scene.fake.newest = Ok(None);
        scene.fake.sums = Err("Sin conexión.".into());
        attend(&scene, "Sin conexión.", 2, 1);
        scene.fake.sums = Ok(Some(SUMS.into()));
        scene.fake.setup = Ok(SETUP.into());
        attend(&scene, "código 2", 3, 4);
    }

    /// Es lo que pasa casi siempre: la tarea hace una sola petición.
    #[test]
    fn si_github_manda_a_la_que_ya_se_conocia_no_se_pide_nada_mas() {
        for (current, automatic) in [("0.3.0", true), ("0.4.0", true), ("0.2.0", false)] {
            let mut scene = Scene::new("ya-se-conocia");
            scene.fake.automatic = automatic;
            scene.write(SERVICE, &format!("servicio {current}"));
            scene.said(&UpdateStatus {
                last_check: Some(7),
                latest: Some("0.3.0".into()),
                error: Some("Sin conexión.".into()),
                ..UpdateStatus::default()
            });
            let (code, status) = scene.attend(Order::Scheduled);
            assert_eq!((code, &status.error), (0, &None), "{current}");
            assert!(now() - status.last_check.unwrap() < 60);
            assert_eq!(scene.asked(), [""; 0], "{current}");
            // Quien lo pide a mano lo mira todo.
            scene.attend(Order::Check);
            assert_eq!(scene.asked().len(), 2);
        }
    }

    /// Adónde manda no va firmado: solo adelanta trabajo, y manda lo que diga la firma.
    #[test]
    fn si_no_se_entiende_adonde_manda_o_ha_cambiado_se_mira_todo() {
        let to = |path: &str| Some(format!("{RELEASES}{path}"));
        for there in [
            None,
            to("/tag/v0.2.0"),
            to("/download/v0.2/SHA256SUMS"),
            to("/download/v0.2.0/otro"),
            Some("https://example.com/download/v0.2.0/SHA256SUMS".into()),
            // Han retirado la que se conocía.
            to("/download/v0.1.0/SHA256SUMS"),
        ] {
            let mut scene = Scene::new("no-se-entiende");
            scene.said(&UpdateStatus {
                latest: Some("0.2.0".into()),
                ..UpdateStatus::default()
            });
            scene.fake.newest = Ok(there.clone());
            let (code, status) = scene.attend(Order::Scheduled);
            assert_eq!((code, status.error), (0, None), "{there:?}");
            assert_eq!(status.installed.unwrap(), "0.3.0", "{there:?}");
        }
    }

    /// La app lo lee en cuanto ve que hay una nueva, y la descarga puede durar minutos.
    #[test]
    fn mientras_se_descarga_no_queda_el_fallo_de_antes() {
        for order in [Order::Install, Order::Scheduled] {
            let mut scene = Scene::new("apuntado-al-descargar");
            scene.said(&UpdateStatus {
                latest: Some("0.2.0".into()),
                error: Some("Sin conexión.".into()),
                ..UpdateStatus::default()
            });
            let seen = Rc::new(RefCell::new(None));
            let (read, downloads) = (seen.clone(), scene.path(FOLDER));
            scene.fake.meanwhile = Box::new(move |url| {
                if url.ends_with(".exe") {
                    read.replace(Some(read_status(&downloads)));
                }
            });
            assert_eq!(scene.attend(order).0, 0);
            let status = seen.take().unwrap();
            let expected = UpdateStatus {
                last_check: status.last_check,
                latest: Some("0.3.0".into()),
                installed: Some("0.2.0".into()),
                ..UpdateStatus::default()
            };
            assert_eq!(status, expected, "{order:?}");
        }
    }

    /// Si no, uno que corta el servicio cada vez se repetiría sin fin.
    #[test]
    fn el_intento_se_apunta_antes_de_ejecutar_el_instalador() {
        let scene = Scene::with_installer("se-corta-siempre", |_| panic!("se cierra"));
        scene.said(&UpdateStatus {
            error: Some("Algo de antes.".into()),
            ..UpdateStatus::default()
        });
        for count in 1..=3 {
            if count > 1 {
                a_week_later(&scene);
            }
            let closed = catch_unwind(AssertUnwindSafe(|| scene.attend(Order::Scheduled)));
            assert!(closed.is_err());
            let status = read_status(&scene.path(FOLDER));
            // La app puede leerlo mientras se instala: todavía no ha fallado nada.
            assert_eq!(status.error, None);
            let attempts = status.attempts;
            assert_eq!((&*attempts.version, attempts.count), ("0.3.0", count));
            assert!(now() - attempts.last < 60);
        }
        let (code, status) = scene.attend(Order::Scheduled);
        let error = status.error.unwrap();
        assert!(error.contains("se cortó"), "{error}");
        assert_eq!(code, 0);
    }

    #[test]
    fn otra_version_empieza_de_cero() {
        for (version, from, count) in [
            ("0.3.0", "0.2.0", 3),
            // La publicada.
            ("0.2.9", "0.2.0", 1),
            // La instalada.
            ("0.3.0", "0.1.0", 1),
        ] {
            let scene = Scene::with_installer("intentos", |_| Ok(Some(2)));
            scene.said(&UpdateStatus {
                attempts: Attempts {
                    from: from.into(),
                    ..three_attempts(version)
                },
                ..UpdateStatus::default()
            });
            let (code, status) = scene.attend(Order::Scheduled);
            assert_eq!(code, 0);
            assert!(status.error.is_some());
            let attempts = status.attempts;
            assert_eq!((&*attempts.version, attempts.count), ("0.3.0", count));
        }
    }

    #[test]
    fn una_instalacion_buena_borra_los_intentos() {
        let scene = Scene::new("borra-intentos");
        scene.said(&UpdateStatus {
            attempts: three_attempts("0.3.0"),
            ..UpdateStatus::default()
        });
        let (code, status) = scene.attend(Order::Install);
        assert_eq!((code, status.attempts), (0, Attempts::default()));
        assert_eq!(scene.programs(), NEW);
    }

    /// Hasta dónde llega el instalador con un programa.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Reached {
        Nothing,
        Aside,
        /// Apartado y con una copia en su sitio.
        Kept,
        Copied,
    }

    /// En silencio, el instalador puede acabar con un 0 sin haber copiado todo. Si se diera por
    /// instalada, la app se reiniciaría una y otra vez para estrenar una versión que no está.
    #[test]
    fn si_el_instalador_falla_quedan_los_dos_programas_de_antes() {
        use Reached::*;
        for service in [Nothing, Aside, Kept, Copied] {
            for app in [Nothing, Aside, Copied] {
                for code in [0, 2] {
                    if (service, app, code) == (Copied, Copied, 0) {
                        continue; // Ha ido bien.
                    }
                    let scene = Scene::with_installer("falla", move |folder| {
                        for (reached, program) in [(service, SERVICE), (app, APP)] {
                            if reached == Nothing {
                                continue;
                            }
                            let (old, path) = (set_aside(folder, program), folder.join(program));
                            match reached {
                                Kept => drop(fs::copy(old, path).unwrap()),
                                Copied => fs::write(path, "nuevo").unwrap(),
                                _ => {}
                            }
                        }
                        Ok(Some(code))
                    });
                    let (exit, status) = scene.attend(Order::Install);
                    let case = format!("servicio {service:?}, app {app:?}, código {code}");
                    assert_eq!(scene.programs(), OLD, "{case}");
                    assert_eq!(status.installed.unwrap(), "0.2.0", "{case}");
                    let error = status.error.unwrap();
                    assert!(error.contains("Sigue la de antes"), "{case}: {error}");
                    assert_eq!(error.contains("código 2"), code == 2, "{case}: {error}");
                    assert_eq!(exit, 1, "{case}");

                    assert_eq!(scene.attend(Order::Check).0, 0, "{case}");
                    assert_eq!(scene.files(), OLD, "{case}");
                }
            }
        }
    }

    /// Queda así si se corta la vuelta atrás. Darla por mala la repetiría una y otra vez.
    #[test]
    fn si_la_app_ya_era_la_nueva_tambien_se_instala() {
        let scene = Scene::new("app-nueva");
        scene.write(APP, "app 0.3.0");
        let (code, status) = scene.attend(Order::Scheduled);
        assert_eq!((code, status.error), (0, None));
        assert_eq!(status.installed.unwrap(), "0.3.0");
        assert_eq!(scene.programs(), NEW);
        assert_eq!(scene.asked().len(), 4);
        assert_eq!(scene.attend(Order::Scheduled).0, 0);
        assert_eq!(scene.asked().len(), 0);
        assert_eq!(scene.files(), NEW);
    }

    /// Puede haberla borrado un antivirus.
    #[test]
    fn que_no_hubiera_app_no_impide_instalarla() {
        for (steps, code, left) in [(&STEPS[1..], 0, &NEW[..]), (&STEPS[1..2], 2, &OLD[..1])] {
            let scene = Scene::with_installer("sin-app", move |folder| {
                run_steps(folder, steps);
                Ok(Some(code))
            });
            fs::remove_file(scene.path(APP)).unwrap();
            let (exit, status) = scene.attend(Order::Install);
            assert_eq!(exit == 0, code == 0);
            let back = status
                .error
                .map(|error| error.contains("Sigue la de antes"));
            assert_eq!(back, (code != 0).then_some(true));
            assert_eq!(scene.programs(), left);
        }
    }

    /// Sin sus huellas no se sabría cuáles tienen que volver, ni si se ha copiado algo.
    #[test]
    fn si_no_se_puede_leer_un_programa_no_se_ejecuta_el_instalador() {
        for program in [SERVICE, APP] {
            let scene = Scene::new("no-se-lee");
            let held = hold(&scene.path(program), NOTHING);
            let (code, status) = scene.attend_as("0.2.0", Order::Install);
            drop(held);
            let error = status.error.unwrap();
            let expected = format!("No se ha podido leer {program}");
            assert!(error.contains(&expected), "{error}");
            assert_eq!(code, 1);
            // Dos textos y la descarga.
            assert_eq!(scene.asked().len(), 3);
            assert_eq!(scene.files(), OLD);
        }
    }

    /// Como el de un antivirus que lo está mirando.
    #[test]
    fn un_bloqueo_pasajero_no_impide_instalarla() {
        let mut scene = Scene::new("bloqueo-descarga");
        scene.fake.scanned = true;
        let (code, status) = scene.attend(Order::Install);
        assert_eq!((code, status.error), (0, None));

        for program in [SERVICE, APP] {
            // Los de antes.
            let scene = Scene::new("bloqueo-antes");
            let release = hold_briefly(&scene.path(program), NOTHING);
            let (code, status) = scene.attend_as("0.2.0", Order::Install);
            release.join().unwrap();
            assert_eq!((code, status.error), (0, None), "{program}");
            assert_eq!(scene.programs(), NEW);

            // Los nuevos.
            let scene = Scene::with_installer("bloqueo-despues", move |folder| {
                run_steps(folder, &STEPS);
                hold_briefly(&folder.join(program), NOTHING);
                Ok(Some(0))
            });
            let (code, status) = scene.attend(Order::Install);
            assert_eq!((code, status.error), (0, None), "{program}");
            assert_eq!(scene.programs(), NEW);
        }
    }

    /// Es un `.exe` nuevo: un antivirus puede tardar más que con otros archivos.
    #[test]
    fn espera_a_que_suelten_el_instalador_recien_descargado() {
        let mut scene = Scene::new("recien-descargado");
        let downloaded = scene.path(DOWNLOADED);
        scene.fake.meanwhile = Box::new(move |url| {
            if url.ends_with(".exe") {
                let held = hold(&downloaded, NOTHING);
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(1));
                    drop(held);
                });
            }
        });
        let (code, status) = scene.attend(Order::Install);
        assert_eq!((code, status.error), (0, None));
        assert_eq!(status.attempts, Attempts::default());
        assert_eq!(scene.programs(), NEW);
    }

    /// Si se diera por malo, se desharía una instalación buena.
    #[test]
    fn espera_a_que_suelten_el_servicio_recien_copiado() {
        let scene = Scene::with_installer("recien-copiado", |folder| {
            run_steps(folder, &STEPS);
            let held = hold(&folder.join(SERVICE), NOTHING);
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(1));
                drop(held);
            });
            Ok(Some(0))
        });
        let (code, status) = scene.attend(Order::Install);
        assert_eq!((code, status.error), (0, None));
        assert_eq!(status.installed.unwrap(), "0.3.0");
        assert_eq!(scene.programs(), NEW);
    }

    /// Lo que no se puede leer puede ser la copia del de antes.
    #[test]
    fn un_servicio_que_no_se_puede_leer_no_cuenta_como_copiado() {
        let held = Rc::new(RefCell::new(None));
        let service = held.clone();
        let scene = Scene::with_installer("copia-ilegible", move |folder| {
            run_steps(folder, &STEPS[..4]);
            service.replace(Some(hold(&folder.join(SERVICE), NOTHING)));
            Ok(Some(0))
        });
        let (code, status) = scene.attend(Order::Install);
        let error = status.error.unwrap();
        assert!(error.contains("no ha copiado los programas"), "{error}");
        assert_eq!((code, status.installed.as_deref()), (1, Some("0.2.0")));

        held.take();
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn vuelve_el_de_antes_aunque_haya_otro_apartado_con_un_numero_mayor() {
        for closed in [false, true] {
            let scene = Scene::with_installer("otra-vez", move |folder| {
                let aside = folder.join("lightkilla.exe.1.viejo");
                fs::rename(folder.join(APP), aside).unwrap();
                match closed {
                    true => panic!("se cierra"),
                    false => Ok(Some(2)),
                }
            });
            scene.write("lightkilla.exe.7.viejo", "app 0.1.0");
            let _in_use = hold(&scene.path("lightkilla.exe.7.viejo"), READING);
            let ended = catch_unwind(AssertUnwindSafe(|| scene.attend(Order::Install).0));
            if closed {
                let release = hold_briefly(&scene.path("lightkilla.exe.1.viejo"), READING);
                assert_eq!(scene.attend(Order::Check).0, 0);
                release.join().unwrap();
            } else {
                assert_eq!(ended.unwrap(), 1);
            }
            assert_eq!(
                scene.files(),
                [OLD[0], "lightkilla.exe.7.viejo: app 0.1.0", OLD[1]]
            );
        }
    }

    #[test]
    fn si_alguien_ha_abierto_el_nuevo_se_aparta() {
        let opened = Rc::new(RefCell::new(None));
        let app = opened.clone();
        let scene = Scene::with_installer("nuevo-abierto", move |folder| {
            run_steps(folder, &STEPS[..2]);
            app.replace(Some(Running::start(&folder.join(APP))));
            Ok(Some(2))
        });
        let (code, status) = scene.attend(Order::Install);
        let error = status.error.unwrap();
        assert!(error.contains("Sigue la de antes"), "{error}");
        assert_eq!(code, 1);
        assert_eq!(scene.programs(), OLD);

        // Mientras siga abierto se queda en la otra carpeta, y no estorba.
        assert_eq!(scene.attend(Order::Check).0, 0);
        let files = scene.files();
        assert_eq!(files[1..], OLD);
        assert!(
            files[0].starts_with("actualizaciones/lightkilla.exe."),
            "{files:?}"
        );
        assert!(files[0].ends_with(": en marcha"), "{files:?}");
        opened.take();
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    /// Quien tiene abierta la carpeta puede no dejar renombrar nada hacia ella, pero sí sacarlo.
    #[test]
    fn con_la_carpeta_cogida_vuelven_los_de_antes() {
        let held = Rc::new(RefCell::new(None));
        let taken = held.clone();
        let scene = Scene::with_installer("carpeta-cogida", move |folder| {
            run_steps(folder, &STEPS);
            taken.replace(Some(hold(folder, READING)));
            Ok(Some(3))
        });
        let (code, status) = scene.attend(Order::Install);
        held.take();
        assert_eq!(code, 1);
        assert!(status.error.unwrap().contains("Sigue la de antes"));
        assert_eq!(scene.programs(), OLD);
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn un_bloqueo_pasajero_no_impide_que_vuelvan() {
        for program in [SERVICE, APP] {
            let scene = Scene::with_installer("bloqueo", move |folder| {
                run_steps(folder, &STEPS);
                hold_briefly(&folder.join(format!("{program}.1.viejo")), READING);
                Ok(Some(3))
            });
            let (code, status) = scene.attend(Order::Install);
            assert!(status.error.unwrap().contains("Sigue la de antes"));
            assert_eq!(code, 1);
            assert_eq!(scene.files(), OLD);
        }
    }

    /// Copia los dos, no puede registrarlos y alguien tiene cogido el de antes de `program`.
    fn half_undone(test: &str, program: &'static str) -> (Scene, Rc<RefCell<Option<File>>>) {
        let held = Rc::new(RefCell::new(None));
        let old = held.clone();
        let scene = Scene::with_installer(test, move |folder| {
            run_steps(folder, &STEPS);
            let path = folder.join(format!("{program}.1.viejo"));
            old.replace(Some(hold(&path, READING)));
            Ok(Some(3))
        });
        let (code, status) = scene.attend(Order::Install);
        let error = status.error.unwrap();
        assert!(error.contains("código 3"), "{error}");
        assert!(error.contains("vuelve a instalar LightKilla"), "{error}");
        // Si el servicio que queda es otro, este no sabe cuál es.
        let known = (program == APP).then_some("0.2.0");
        assert_eq!((code, status.installed.as_deref()), (1, known));
        (scene, held)
    }

    /// El instalador ya ha puesto lo suyo en Windows, y puede haberse quedado sin tarea: nadie volvería a
    /// intentarlo.
    #[test]
    fn si_vuelven_los_de_antes_se_registran_otra_vez() {
        let install = "ejecutar LightKilla_0.3.0_x64-setup.exe";
        let register = "registrar con el servicio 0.2.0";
        for (steps, code, expected) in [
            // No ha podido registrarlos, se ha cerrado de golpe o no ha copiado los dos.
            (STEPS.len(), Some(3), &[install, register][..]),
            (STEPS.len(), Some(-1), &[install, register]),
            (4, Some(0), &[install, register]),
            // Ha parado antes, ha ido bien o sigue en marcha.
            (2, Some(2), &[install]),
            (STEPS.len(), Some(0), &[install]),
            (2, None, &[install]),
        ] {
            let scene = Scene::with_installer("registra-otra-vez", move |folder| {
                run_steps(folder, &STEPS[..steps]);
                Ok(code)
            });
            scene.attend(Order::Install);
            assert_eq!(scene.asked()[3..], *expected, "{steps} {code:?}");
        }
        // Con el nuevo en su sitio, lo que ha registrado el instalador es lo suyo.
        let (scene, held) = half_undone("no-registra", SERVICE);
        assert_eq!(scene.asked().last().unwrap(), install);
        held.take();
    }

    /// Con el servicio nuevo y la app de antes no habría salida: ese servicio no ve nada más nuevo.
    #[test]
    fn si_el_servicio_no_puede_volver_quedan_los_dos_nuevos() {
        let (scene, held) = half_undone("no-vuelve-servicio", SERVICE);
        assert_eq!(scene.programs(), NEW);
        let (code, status) = scene.attend(Order::Scheduled);
        assert_eq!((code, status.error), (0, None));
        assert_eq!(status.attempts, Attempts::default());
        assert_eq!(status.installed.unwrap(), "0.3.0");
        assert_eq!(
            scene.files(),
            [
                "lightkilla-servicio.exe.1.viejo: servicio 0.2.0",
                NEW[0],
                NEW[1]
            ]
        );
        held.take();
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), NEW);
    }

    /// Mejor la vieja que ninguna.
    #[test]
    fn si_no_ha_quedado_ninguna_app_vuelve_la_de_antes() {
        let held = Rc::new(RefCell::new(None));
        let old = held.clone();
        let scene = Scene::with_installer("no-queda-app", move |folder| {
            run_steps(folder, &STEPS);
            fs::remove_file(folder.join(APP)).unwrap();
            let service = folder.join("lightkilla-servicio.exe.1.viejo");
            old.replace(Some(hold(&service, READING)));
            Ok(Some(2))
        });
        assert_eq!(scene.attend(Order::Install).0, 1);
        assert_eq!(scene.programs(), [NEW[0], OLD[1]]);
        // Mientras esté cogido no se puede borrar la carpeta de la prueba.
        held.take();
    }

    #[test]
    fn si_la_app_no_puede_volver_lo_hace_en_la_siguiente_peticion() {
        let (scene, held) = half_undone("no-vuelve-app", APP);
        let waiting = [OLD[0], "lightkilla.exe.1.viejo: app 0.2.0", NEW[1]];
        assert_eq!(scene.files(), waiting);
        // Si sigue cogida, se guarda para la siguiente.
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), waiting);
        held.take();
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn se_puede_instalar_aunque_la_app_no_haya_podido_volver() {
        let (mut scene, held) = half_undone("repite", APP);
        scene.fake.installer = Box::new(|folder| {
            run_steps(folder, &STEPS);
            Ok(Some(0))
        });
        let (code, status) = scene.attend(Order::Install);
        assert_eq!((code, status.error), (0, None));
        assert_eq!(status.installed.unwrap(), "0.3.0");
        held.take();
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), NEW);
    }

    #[test]
    fn un_instalador_que_no_acaba_se_deja_en_paz() {
        for ends_well in [true, false] {
            let running = Rc::new(RefCell::new(None));
            let setup = running.clone();
            let scene = Scene::with_installer("no-acaba", move |folder| {
                run_steps(folder, &STEPS[..2]);
                let downloads = folder.join(FOLDER);
                fs::create_dir(downloads.join("nsa1.tmp")).unwrap();
                // Hace del descargado, que el servicio no deja cambiar.
                let installer = downloads.join("instalador.exe");
                setup.replace(Some(Running::start(&installer)));
                Ok(None)
            });
            let half_way = [
                "actualizaciones/instalador.exe: en marcha",
                "actualizaciones/nsa1.tmp: carpeta",
                "lightkilla-servicio.exe.1.viejo: servicio 0.2.0",
                "lightkilla-servicio.exe: servicio 0.2.0",
                "lightkilla.exe.1.viejo: app 0.2.0",
            ];
            let (code, status) = scene.attend(Order::Install);
            let error = status.error.unwrap();
            assert!(error.contains("más de 5 minutos"), "{error}");
            assert_eq!((code, status.installed.as_deref()), (1, Some("0.2.0")));
            assert_eq!(scene.files(), half_way);
            scene.asked();

            // Mientras siga en marcha no se toca nada ni se instala otra vez.
            for (order, code) in [
                (Order::Check, 0),
                (Order::Automatic(true), 0),
                (Order::Install, 1),
                (Order::Scheduled, 0),
            ] {
                let (exit, status) = scene.attend(order);
                assert_eq!(exit, code, "{order:?}: {status:?}");
                let said = status
                    .error
                    .is_some_and(|error| error.contains("Todavía se está instalando"));
                assert_eq!(said, code == 1, "{order:?}");
                assert!(scene.asked().len() <= 2, "{order:?}");
                assert_eq!(scene.files(), half_way, "{order:?}");
            }

            // Ni aunque no se pueda ver si lo está.
            let held = hold(&scene.path(FOLDER), NOTHING);
            scene.attend(Order::Check);
            drop(held);
            assert_eq!(scene.files(), half_way);

            // Después acaba bien, o se corta.
            let (left, version) = match ends_well {
                true => (NEW, "0.3.0"),
                false => (OLD, "0.2.0"),
            };
            if ends_well {
                run_steps(&scene.folder.0, &STEPS[2..]);
            }
            running.take();
            let (code, status) = scene.attend(Order::Check);
            assert_eq!((code, status.error), (0, None));
            assert_eq!(status.installed.unwrap(), version);
            assert_eq!(status.attempts == Attempts::default(), ends_well);
            assert_eq!(scene.files(), left);
        }
    }

    /// El instalador que descarga el servicio.
    const DOWNLOADED: &str = "actualizaciones/LightKilla_0.3.0_x64-setup.exe";
    /// El archivo que tiene cogido mientras trabaja el que alguien abre a mano.
    const BY_HAND: &str = "actualizaciones/instalando.exe";

    /// Como el instalador abierto a mano: coge su archivo y espera a que nadie use los demás. Da el
    /// archivo, que hay que soltar cuando acabe.
    fn take_turn(folder: &Path) -> File {
        let mine = folder.join(BY_HAND);
        fs::write(&mine, "").unwrap();
        let held = hold(&mine, READING);
        let in_use = |path: &PathBuf| {
            let other = path.extension().is_some_and(|extension| extension == "exe");
            other && *path != mine && fs::remove_file(path).is_err() && path.exists()
        };
        while files_in(&folder.join(FOLDER)).unwrap().iter().any(in_use) {
            thread::sleep(Duration::from_millis(1));
        }
        held
    }

    /// Lo que hace después, si acaba bien.
    fn install_by_hand(folder: &Path) {
        run_steps(folder, &STEPS);
        for program in PROGRAMS {
            fs::remove_file(folder.join(format!("{program}.1.viejo"))).unwrap();
        }
        // Al registrar los servicios olvida qué versión había.
        write_status(&folder.join(FOLDER), &UpdateStatus::default()).unwrap();
    }

    /// Los programas que ha apartado son los únicos enteros mientras copia los nuevos.
    #[test]
    fn mientras_alguien_instala_a_mano_no_se_toca_nada() {
        for done in 0..=STEPS.len() {
            let scene = Scene::new("a-mano");
            scene.write(BY_HAND, "");
            let _held = hold(&scene.path(BY_HAND), READING);
            run_steps(&scene.folder.0, &STEPS[..done]);
            let files = scene.files();
            for (order, code) in [
                (Order::Check, 0),
                (Order::Automatic(true), 0),
                (Order::Install, 1),
                (Order::Scheduled, 0),
            ] {
                let (exit, status) = scene.attend_as("0.2.0", order);
                assert_eq!(exit, code, "{order:?}: {status:?}");
                let said = status
                    .error
                    .is_some_and(|error| error.contains("Todavía se está instalando"));
                let expected = matches!(order, Order::Install | Order::Scheduled);
                assert_eq!(said, expected, "{order:?}");
                assert_eq!(status.attempts, Attempts::default(), "{order:?}");
                assert_eq!(scene.files(), files, "paso {done}, {order:?}");
            }
        }
    }

    /// Al ordenar se borra lo apartado: si alguien empezara a instalar entonces, se quedaría sin los
    /// programas de antes.
    #[test]
    fn quien_instala_a_mano_espera_a_que_se_acabe_de_ordenar() {
        let scene = Scene::new("espera-orden");
        let release = hold_briefly(&set_aside(&scene.folder.0, APP), READING);
        scene.write(DOWNLOADED, "de otra vez");
        let (folder, leftover) = (scene.folder.0.clone(), scene.path(DOWNLOADED));
        let by_hand = thread::spawn(move || {
            // Empieza cuando el servicio ya ha mirado si había alguien, y todavía no ha acabado.
            while leftover.exists() {
                thread::yield_now();
            }
            let _held = take_turn(&folder);
            folder.join(APP).exists()
        });
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert!(by_hand.join().unwrap(), "ha empezado antes de tiempo");
        release.join().unwrap();
    }

    /// Quien empezara a instalar a mano no sabría que está ordenando.
    #[test]
    fn si_no_puede_coger_su_archivo_no_ordena() {
        let scene = Scene::new("sin-turno");
        let mine = format!("{FOLDER}/{TIDYING}");
        scene.write(&mine, "");
        let held = hold(&scene.path(&mine), READING);
        run_steps(&scene.folder.0, &STEPS[..1]);
        let files = scene.files();
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), files);
        drop(held);
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    /// Mientras se descarga no se ha tocado nada todavía: gana quien instala a mano.
    #[test]
    fn si_alguien_instala_a_mano_mientras_se_descarga_no_se_instala() {
        // Puede haber llegado a borrar lo descargado.
        for deleted in [false, true] {
            let held = Rc::new(RefCell::new(None));
            let mut scene = Scene::new("a-mano-descarga");
            let (by_hand, folder) = (held.clone(), scene.folder.0.clone());
            scene.fake.meanwhile = Box::new(move |url| {
                if url.ends_with(".exe") {
                    let mine = folder.join(BY_HAND);
                    fs::write(&mine, "").unwrap();
                    by_hand.replace(Some(hold(&mine, READING)));
                    if deleted {
                        fs::remove_file(folder.join(DOWNLOADED)).unwrap();
                    }
                }
            });
            let (code, status) = scene.attend(Order::Scheduled);
            let error = status.error.unwrap();
            assert!(error.contains("Todavía se está instalando"), "{error}");
            // No cuenta como intento.
            assert_eq!((code, status.attempts), (0, Attempts::default()));
            assert_eq!(status.installed.unwrap(), "0.2.0");
            assert_eq!(scene.asked().len(), 3);
            let by_hand = format!("{BY_HAND}: ");
            assert_eq!(scene.files(), [&*by_hand, OLD[0], OLD[1]]);
            held.take();
        }
    }

    /// La nueva ya la atiende su servicio. Darlo por un fallo diría que no se ha podido instalar.
    #[test]
    fn si_alguien_acaba_de_instalar_a_mano_no_se_instala_ni_es_un_fallo() {
        // Si ya se sabe antes de descargarla, tampoco se descarga.
        for (meanwhile, asked) in [("SHA256SUMS", 2), (".minisig", 2), (".exe", 3)] {
            let mut scene = Scene::new("a-mano-antes");
            let folder = scene.folder.0.clone();
            scene.fake.meanwhile = Box::new(move |url| {
                if url.ends_with(meanwhile) {
                    let held = take_turn(&folder);
                    install_by_hand(&folder);
                    drop(held);
                    fs::remove_file(folder.join(BY_HAND)).unwrap();
                }
            });
            let (code, status) = scene.attend(Order::Scheduled);
            let expected = UpdateStatus {
                last_check: status.last_check,
                latest: Some("0.3.0".into()),
                // La que hay no es la de este servicio.
                installed: None,
                ..UpdateStatus::default()
            };
            assert_eq!((code, status), (0, expected), "{meanwhile}");
            assert_eq!(scene.asked().len(), asked, "{meanwhile}");
            assert_eq!(scene.files(), NEW, "{meanwhile}");

            scene.fake.meanwhile = Box::new(|_| ());
            let (code, status) = scene.attend(Order::Scheduled);
            assert_eq!((code, status.error), (0, None));
            assert_eq!(status.installed.unwrap(), "0.3.0");
        }
    }

    /// Puede ser una anterior. Si se quedara apuntada esta, la app diría que ya está instalada.
    #[test]
    fn si_alguien_instala_otra_a_mano_mientras_se_mira_no_se_apunta_esta() {
        for order in [Order::Check, Order::Install, Order::Scheduled] {
            // Mientras contesta a la primera petición o a la última.
            for (automatic, last) in [
                (true, "SHA256SUMS"),
                (true, ".minisig"),
                (false, "SHA256SUMS"),
            ] {
                let mut scene = Scene::new("a-mano-anterior");
                scene.fake.automatic = automatic;
                let folder = scene.folder.0.clone();
                scene.write(SERVICE, "servicio 0.3.0");
                scene.write(APP, "app 0.3.0");
                scene.said(&UpdateStatus {
                    latest: last.starts_with("SHA").then(|| "0.3.0".into()),
                    ..UpdateStatus::default()
                });
                scene.fake.meanwhile = Box::new(move |url| {
                    if url.ends_with(last) {
                        drop(take_turn(&folder));
                        fs::remove_file(folder.join(BY_HAND)).unwrap();
                        fs::write(folder.join(SERVICE), "servicio 0.2.0").unwrap();
                        fs::write(folder.join(APP), "app 0.2.0").unwrap();
                        write_status(&folder.join(FOLDER), &UpdateStatus::default()).unwrap();
                    }
                });
                let (code, status) = scene.attend(order);
                assert_eq!((code, status.error), (0, None), "{order:?} {last}");
                assert_eq!(status.installed, None, "{order:?} {last}");
                assert_eq!(scene.files(), OLD, "{order:?} {last}");
            }
        }
    }

    #[test]
    fn si_quien_instala_a_mano_lo_deja_se_instala_igual() {
        let mut scene = Scene::new("a-mano-lo-deja");
        let folder = scene.folder.0.clone();
        scene.fake.meanwhile = Box::new(move |url| {
            if url.ends_with(".minisig") {
                drop(take_turn(&folder));
            }
        });
        let (code, status) = scene.attend(Order::Install);
        assert_eq!((code, status.error), (0, None));
        assert_eq!(scene.programs(), NEW);
    }

    /// Puede quitarla un antivirus. Cuenta como intento: si no, se descargaría cada pocos minutos.
    #[test]
    fn si_la_descarga_desaparece_lo_dice_y_cuenta() {
        let mut scene = Scene::new("desaparece");
        let downloaded = scene.path(DOWNLOADED);
        scene.fake.meanwhile = Box::new(move |url| {
            if url.ends_with(".exe") {
                fs::remove_file(&downloaded).unwrap();
            }
        });
        let (code, status) = scene.attend(Order::Install);
        let error = status.error.unwrap();
        assert!(
            error.contains("No se ha podido abrir el instalador"),
            "{error}"
        );
        assert_eq!((code, status.attempts.count), (1, 1));
        assert_eq!(status.attempts.error, error);
        assert_eq!(scene.asked().len(), 3);
        assert_eq!(scene.files(), OLD);
    }

    /// Así, quien instala a mano espera. También mientras se vuelve atrás.
    #[test]
    fn hasta_que_acaba_nadie_puede_borrar_el_instalador_descargado() {
        let by_hand = Rc::new(RefCell::new(None));
        let started = by_hand.clone();
        let scene = Scene::with_installer("cogido", move |folder| {
            run_steps(folder, &STEPS);
            hold_briefly(&folder.join("lightkilla-servicio.exe.1.viejo"), READING);
            let folder = folder.to_owned();
            started.replace(Some(thread::spawn(move || {
                let _held = take_turn(&folder);
                PROGRAMS.map(|program| fs::read_to_string(folder.join(program)).unwrap())
            })));
            Ok(Some(3))
        });
        assert_eq!(scene.attend(Order::Install).0, 1);
        let found = by_hand.take().unwrap().join().unwrap();
        assert_eq!(found, ["servicio 0.2.0", "app 0.2.0"]);
    }

    /// Lo tiene cogido el servicio mientras se ejecuta.
    #[test]
    fn un_programa_cogido_para_que_no_se_borre_se_puede_ejecutar() {
        let folder = Folder::new("actualizar-cogido");
        let installer = folder.0.join("instalador.exe");
        fs::copy(env::current_exe().unwrap(), &installer).unwrap();
        let held = claim(&installer).unwrap();
        assert!(fs::remove_file(&installer).is_err());
        let running = Running::open(&installer);
        // En marcha tampoco se puede borrar, aunque el servicio ya no lo tenga cogido.
        drop(held);
        assert!(fs::remove_file(&installer).is_err());
        drop(running);
        fs::remove_file(&installer).unwrap();
    }

    /// Si no, el vigilante cerraría el programa con una instalación a medias, o la app dejaría de
    /// esperar antes de tiempo.
    #[test]
    fn cada_peticion_cabe_en_lo_que_se_la_espera() {
        let check = http::REDIRECT_TIME + 2 * http::TEXT_TIME;
        // Se insiste al coger lo descargado, al leerlo, al mirar si se ha copiado y al volver atrás.
        let in_use = 4 * TRIES_IN_USE * PAUSE_IN_USE;
        let longest = check + http::DOWNLOAD_TIME + INSTALL_TIME + in_use + REGISTER_TIME;
        let (second, minute) = (Duration::from_secs(1), Duration::from_secs(60));
        assert!(longest + minute <= JOB_LIMIT, "{longest:?}");
        assert!(check + 5 * second <= update::CHECK_WAIT, "{check:?}");
        assert!(JOB_LIMIT + minute <= update::INSTALL_WAIT, "{JOB_LIMIT:?}");
    }

    /// Puede cortarse el servicio, si lo cierra el vigilante o se apaga el PC, o un instalador que
    /// ya nadie esperaba. Los dos programas tienen que quedar enteros y de la misma versión, también
    /// si no hay red para volver a instalar.
    #[test]
    fn lo_que_se_corta_a_medias_lo_arregla_la_siguiente_peticion() {
        // Después de instalar, la vuelta atrás: vuelve el servicio y se aparta la app nueva.
        const UNDO: [fn(&Path); 2] = [
            |folder| {
                let old = folder.join("lightkilla-servicio.exe.1.viejo");
                fs::rename(old, folder.join(SERVICE)).unwrap();
            },
            |folder| {
                let away = folder.join(FOLDER).join("lightkilla.exe.123.viejo");
                fs::rename(folder.join(APP), away).unwrap();
            },
        ];
        let steps = [&STEPS[..], &UNDO].concat();
        for reached in 0..=steps.len() {
            for closed in [true, false] {
                let done = steps[..reached].to_vec();
                let mut scene = Scene::with_installer("a-medias", move |folder| {
                    run_steps(folder, &done);
                    let downloads = folder.join(FOLDER);
                    fs::create_dir(downloads.join("nsa1.tmp")).unwrap();
                    fs::write(downloads.join("estado.json.123.tmp"), "{").unwrap();
                    // Lo borra al registrar los servicios, y puede hacerlo la copia del de antes.
                    let status = UpdateStatus {
                        installed: None,
                        ..read_status(&downloads)
                    };
                    write_status(&downloads, &status).unwrap();
                    match closed {
                        true => panic!("se cierra"),
                        false => Ok(None),
                    }
                });
                let ended = catch_unwind(AssertUnwindSafe(|| scene.attend(Order::Install)));
                assert_eq!(ended.is_err(), closed);

                scene.fake.automatic = false;
                scene.fake.newest = Ok(None);
                scene.fake.sums = Err("Sin conexión.".into());
                let (left, version) = match reached == STEPS.len() {
                    true => (NEW, "0.3.0"),
                    false => (OLD, "0.2.0"),
                };
                let (_, status) = scene.attend(Order::Scheduled);
                let case = format!("paso {reached}, cerrado {closed}");
                assert_eq!(scene.files(), left, "{case}");
                assert_eq!(status.installed.unwrap(), version, "{case}");
                assert_eq!(status.error.unwrap(), "Sin conexión.", "{case}");
            }
        }
    }

    /// Si se diera por buena la que hay a medias, se borraría la única entera.
    #[test]
    fn la_app_que_tiene_que_volver_no_se_olvida_en_otro_intento() {
        let mut scene = Scene::with_installer("no-se-olvida", |folder| {
            run_steps(folder, &STEPS[..3]);
            panic!("se cierra");
        });
        let closed = catch_unwind(AssertUnwindSafe(|| scene.attend(Order::Install)));
        assert!(closed.is_err());
        let held = hold(&scene.path("lightkilla.exe.1.viejo"), READING);
        scene.fake.installer = Box::new(|_| Ok(Some(2)));
        let (code, status) = scene.attend(Order::Install);
        let error = status.error.unwrap();
        assert!(error.contains("vuelve a instalar LightKilla"), "{error}");
        assert_eq!(code, 1);
        drop(held);
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn cualquier_orden_recupera_antes_la_app_que_falta() {
        for order in [
            Order::Check,
            Order::Install,
            Order::Automatic(true),
            Order::Scheduled,
        ] {
            let scene = Scene::new("recupera");
            scene.write(SERVICE, "servicio 0.3.0");
            scene.write("lightkilla.exe.2.viejo", "app 0.1.2");
            scene.write("lightkilla.exe.9.viejo", "app 0.1.9");
            // Queda con el 10, que es más que 9: se ordenan como números.
            set_aside(&scene.folder.0, APP);
            assert_eq!(scene.attend(order).0, 0);
            assert_eq!(scene.files(), [NEW[0], OLD[1]], "{order:?}");
        }
    }

    /// La siguiente petición puede tardar horas, y hasta entonces no habría app.
    #[test]
    fn un_bloqueo_pasajero_no_impide_recuperarla() {
        let setup = "actualizaciones/LightKilla_0.3.0_x64-setup.exe";
        for held in ["lightkilla.exe.1.viejo", setup] {
            let scene = Scene::new("recupera-bloqueo");
            set_aside(&scene.folder.0, APP);
            scene.write(setup, "de otra vez");
            let release = hold_briefly(&scene.path(held), READING);
            assert_eq!(scene.attend(Order::Check).0, 0);
            assert_eq!(scene.files(), OLD, "{held}");
            release.join().unwrap();
        }
    }

    #[test]
    fn si_no_puede_recuperarla_guarda_sus_copias() {
        let scene = Scene::new("no-recupera");
        scene.write("lightkilla.exe.2.viejo", "app 0.1.0");
        let held = hold(&set_aside(&scene.folder.0, APP), READING);
        let copies = [
            OLD[0],
            "lightkilla.exe.2.viejo: app 0.1.0",
            "lightkilla.exe.3.viejo: app 0.2.0",
        ];
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), copies);
        drop(held);
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    /// La que hay en su sitio está a medias: se borraría la única entera.
    #[test]
    fn mientras_la_app_no_pueda_volver_se_guarda() {
        // Si no se puede mirar la carpeta, no se sabe si está. Si no se puede leer la apartada, no
        // se sabe si es la buena. Si no se puede quitar la que hay, no cabe.
        for (held, share) in [
            (".", NOTHING),
            ("lightkilla.exe.1.viejo", NOTHING),
            (APP, READING),
        ] {
            let scene = Scene::with_installer("se-guarda", |folder| {
                run_steps(folder, &STEPS[..3]);
                panic!("se cierra");
            });
            let closed = catch_unwind(AssertUnwindSafe(|| scene.attend(Order::Install)));
            assert!(closed.is_err());
            let file = hold(&scene.path(held), share);
            assert_eq!(scene.attend(Order::Check).0, 0);
            drop(file);
            assert_eq!(scene.attend(Order::Check).0, 0);
            assert_eq!(scene.files(), OLD, "{held}");
        }
    }

    /// Puede haberla borrado un antivirus, o haber puesto otra el usuario.
    #[test]
    fn si_la_app_que_tenia_que_volver_ya_no_esta_vale_la_que_hay() {
        let scene = Scene::new("ya-no-esta");
        scene.write("lightkilla.exe.1.viejo", "app 0.1.0");
        let attempts = three_attempts("0.3.0");
        scene.said(&UpdateStatus {
            attempts: Attempts {
                app: Some("0".repeat(64)),
                ..attempts.clone()
            },
            ..UpdateStatus::default()
        });
        let (code, status) = scene.attend(Order::Check);
        assert_eq!((code, status.attempts), (0, attempts));
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn lo_que_sobra_se_borra_cuando_deja_de_usarse() {
        let scene = Scene::new("sobra");
        scene.write("lightkilla.exe.1.viejo", "app 0.1.0");
        scene.write("lightkilla-servicio.exe.12.viejo", "servicio 0.1.0");
        scene.write("actualizaciones/LightKilla_0.2.0_x64-setup.exe", "0.2.0");
        scene.write("actualizaciones/estado.json.123.tmp", "a medias");
        scene.write("actualizaciones/nsa1.tmp/System.dll", "del instalador");
        // Lo demás no se toca.
        scene.write("LICENSE", "MIT");

        let running = Running::start(&scene.path("lightkilla.exe.2.viejo"));
        assert_eq!(scene.attend(Order::Automatic(true)).0, 0);
        let in_use = "lightkilla.exe.2.viejo: en marcha";
        assert_eq!(scene.files(), ["LICENSE: MIT", OLD[0], in_use, OLD[1]]);

        drop(running);
        assert_eq!(scene.attend(Order::Automatic(true)).0, 0);
        assert_eq!(scene.files(), ["LICENSE: MIT", OLD[0], OLD[1]]);
    }

    /// La app lo lee mientras se descarga, y si se corta entonces hace falta después.
    #[test]
    fn al_recoger_no_se_borra_lo_apuntado() {
        let scene = Scene::new("recoge");
        let known = UpdateStatus {
            latest: Some("0.2.5".into()),
            attempts: three_attempts("0.2.5"),
            ..UpdateStatus::default()
        };
        scene.said(&known);
        assert!(scene.updater("0.2.0").tidy(&mut None));
        assert_eq!(read_status(&scene.path(FOLDER)), known);
    }

    /// Puede estar apuntada una app que tiene que volver: si se diera por olvidada, se borraría.
    #[test]
    fn si_no_se_puede_leer_lo_apuntado_no_se_toca_nada() {
        let scene = Scene::with_installer("apuntado-cogido", |folder| {
            run_steps(folder, &STEPS[..3]);
            panic!("se cierra");
        });
        let closed = catch_unwind(AssertUnwindSafe(|| scene.attend(Order::Install)));
        assert!(closed.is_err());
        scene.asked();
        let files = scene.files();
        let held = hold(&scene.path(FOLDER).join(STATUS_FILE), NOTHING);
        for order in [Order::Check, Order::Install, Order::Automatic(true)] {
            assert_eq!(scene.attend(order).0, 1, "{order:?}");
            assert_eq!(scene.files(), files, "{order:?}");
            assert!(scene.asked().is_empty(), "{order:?}");
        }
        drop(held);
        assert_eq!(scene.attend(Order::Check).0, 0);
        assert_eq!(scene.files(), OLD);
    }

    #[test]
    fn si_no_puede_dejarlo_dicho_cuenta_como_fallo() {
        let scene = Scene::new("sin-estado");
        scene.said(&UpdateStatus::default());
        // Se puede leer, pero no cambiar.
        let held = hold(&scene.path(FOLDER).join(STATUS_FILE), READING);
        assert_eq!(scene.attend(Order::Check).0, 1);
        scene.asked();
        // Si se cortara, la app se quedaría a medias y nadie lo sabría: no la instala. Tampoco la descarga,
        // porque sin apuntar los intentos se repetiría cada pocos minutos.
        for order in [Order::Install, Order::Scheduled] {
            assert_eq!(scene.attend(order).0, 1);
            assert_eq!(scene.asked().len(), 2, "{order:?}");
            assert_eq!(scene.files(), OLD);
        }
        drop(held);
        assert_eq!(scene.attend(Order::Install).0, 0);
        assert_eq!(scene.programs(), NEW);
    }

    #[test]
    fn el_instalador_se_ejecuta_en_silencio_y_con_su_propia_carpeta_temporal() {
        let folder = Folder::new("actualizar-ejecuta");
        let installer = folder.0.join("instalador.cmd");
        let script = "@(echo %*& echo %TEMP%& echo %TMP%)>\"%~dp0dicho.txt\"\r\n@exit /b 7\r\n";
        fs::write(&installer, script).unwrap();
        assert_eq!(run(&installer, Duration::from_secs(30)).unwrap(), Some(7));
        let said = fs::read_to_string(folder.0.join("dicho.txt")).unwrap();
        let here = folder.0.to_str().unwrap();
        assert_eq!(said.lines().collect::<Vec<_>>(), ["/S /UPDATE", here, here]);
        assert!(run(&folder.0.join("no-existe.exe"), Duration::from_secs(30)).is_err());
    }

    #[test]
    fn si_el_instalador_tarda_demasiado_no_se_para() {
        let folder = Folder::new("actualizar-tarda");
        let installer = folder.0.join("instalador.cmd");
        let script = "@ping -n 5 127.0.0.1 >nul\r\n@echo fin>\"%~dp0dicho.txt\"\r\n";
        fs::write(&installer, script).unwrap();
        assert_eq!(run(&installer, Duration::from_millis(200)).unwrap(), None);
        let said = folder.0.join("dicho.txt");
        assert!(!said.exists());
        let start = Instant::now();
        while !said.exists() && start.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(said.exists());
        // Que acabe de cerrarse antes de borrar su carpeta.
        thread::sleep(Duration::from_millis(200));
    }
}
