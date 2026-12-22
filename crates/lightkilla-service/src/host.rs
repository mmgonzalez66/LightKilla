//! Lo que comparten los servicios: Windows los abre con unas órdenes, hacen su trabajo y se paran.

use std::ffi::OsString;
use std::panic::catch_unwind;
use std::path::PathBuf;
use std::sync::{OnceLock, mpsc};
use std::time::Duration;
use std::{env, io, thread};

use lightkilla_core::service::exit;
use lightkilla_core::windows::is_installed;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// Hace lo que se le ordena y devuelve cómo ha acabado: uno de los códigos de [`exit`].
type Job = fn(&[String]) -> u32;

/// El servicio que atiende este programa y su límite. Windows llama a `service_main` sin decirle
/// cuál es.
static SERVICE: OnceLock<(&str, Job, Duration)> = OnceLock::new();

define_windows_service!(ffi_main, service_main);

/// Atiende una petición como servicio de Windows y lo deja parado con el código que devuelva `job`.
/// Si no ha acabado en `limit`, cierra el programa y Windows da el servicio por caído. Si el
/// programa no lo ha abierto Windows como servicio, falla sin llamar a `job`.
pub fn host(name: &'static str, job: Job, limit: Duration) -> windows_service::Result<()> {
    SERVICE.get_or_init(|| (name, job, limit));
    service_dispatcher::start(name, ffi_main)
}

/// Este programa, o `None` si no es el instalado: podría haberlo cambiado cualquiera.
pub fn protected_exe() -> Option<PathBuf> {
    env::current_exe().ok().filter(|exe| is_installed(exe))
}

fn service_main(args: Vec<OsString>) {
    let served = SERVICE
        .get()
        .map(|&(name, job, limit)| serve(name, job, limit, args));
    if !matches!(served, Some(Ok(()))) {
        // Windows no se ha enterado de que ha acabado y lo daría por ocupado para siempre. Si se
        // cierra el programa, lo da por parado.
        close();
    }
}

fn serve(
    name: &str,
    job: Job,
    limit: Duration,
    args: Vec<OsString>,
) -> windows_service::Result<()> {
    let handle = service_control_handler::register(name, |control| match control {
        // A este hay que contestar siempre.
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        // Del 128 al 255 los puede mandar cualquier programa. Los demás no llegan: no se aceptan.
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    let guard = || close_after(limit, close);
    let tell = |status| handle.set_service_status(status);
    attend(name, job, args, guard, tell)
}

/// Dice que está en marcha, trabaja y dice que se ha parado. `guard` pone en marcha el vigilante
/// que cierra el programa si el trabajo no acaba, y `tell` habla con Windows.
fn attend(
    name: &str,
    job: Job,
    args: Vec<OsString>,
    guard: impl FnOnce() -> io::Result<()>,
    tell: impl Fn(ServiceStatus) -> windows_service::Result<()>,
) -> windows_service::Result<()> {
    tell(status(ServiceState::Running, exit::DONE))?;
    let code = match orders(name, args) {
        Some(orders) => match guard() {
            Ok(()) => catch_unwind(|| job(&orders)).unwrap_or(exit::FAILED),
            // Sin vigilante, un trabajo parado dejaría el servicio ocupado para siempre.
            Err(_) => exit::FAILED,
        },
        None => exit::BAD_ARGS,
    };
    tell(status(ServiceState::Stopped, code))
}

/// Las órdenes con las que se ha iniciado, o `None` si alguna no es Unicode. Windows pone delante el
/// nombre del servicio, pero su documentación no lo asegura.
fn orders(name: &str, args: Vec<OsString>) -> Option<Vec<String>> {
    let mut args = args
        .into_iter()
        .map(|arg| arg.into_string().ok())
        .collect::<Option<Vec<_>>>()?;
    if args
        .first()
        .is_some_and(|arg| arg.eq_ignore_ascii_case(name))
    {
        args.remove(0);
    }
    Some(args)
}

fn status(current_state: ServiceState, code: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        // Pararlo a medias podría dejar un aparato a medio escribir.
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: match code {
            exit::DONE => ServiceExitCode::NO_ERROR,
            code => ServiceExitCode::ServiceSpecific(code),
        },
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    }
}

/// Llama a `close` desde otro hilo cuando pase `limit`. Si el trabajo acaba antes, acaba también el
/// programa, y el hilo con él. No vuelve hasta que el hilo está en marcha: mientras se carga una
/// biblioteca, Windows no deja empezar a ninguno.
fn close_after(limit: Duration, close: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let (sender, running) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let _ = sender.send(());
        thread::sleep(limit);
        close();
    })?;
    running.recv().map_err(io::Error::other)
}

/// Cierra este programa en el acto. `process::exit` no vale: antes espera a que se acabe de cargar
/// cualquier biblioteca, y puede ser justo lo que se ha quedado parado.
fn close() {
    // SAFETY: el programa se cierra a sí mismo, y con él todo lo que podría quedar a medias.
    unsafe { TerminateProcess(GetCurrentProcess(), exit::FAILED) };
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::windows::ffi::OsStringExt;
    use std::process::{Command, Stdio};
    use std::ptr::null_mut;
    use std::time::Instant;

    use windows_service::Error;

    use super::*;

    const NAME: &str = "LightKillaPrueba";
    /// El límite del vigilante en las pruebas, y lo que se espera a que actúe.
    const SHORT: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_secs(10);

    #[derive(Debug, PartialEq)]
    enum Event {
        /// Lo que se le ha dicho a Windows.
        Told(ServiceStatus),
        /// El vigilante ya está en marcha.
        Guarded,
        /// El trabajo, con sus órdenes.
        Worked(Vec<String>),
    }

    thread_local! {
        /// Lo que ha pasado, en orden.
        static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    }

    fn happened(event: Event) {
        EVENTS.with_borrow_mut(|events| events.push(event));
    }

    /// Un trabajo que acaba con ese código.
    fn ends_with<const CODE: u32>(args: &[String]) -> u32 {
        happened(Event::Worked(args.to_vec()));
        CODE
    }

    fn told(current_state: ServiceState, exit_code: ServiceExitCode) -> Event {
        Event::Told(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code,
            checkpoint: 0,
            wait_hint: Duration::ZERO,
            process_id: None,
        })
    }

    /// Como los da Windows: con el nombre del servicio delante.
    fn from_windows(orders: &[&str]) -> Vec<OsString> {
        [NAME].iter().chain(orders).map(Into::into).collect()
    }

    fn guard() -> io::Result<()> {
        happened(Event::Guarded);
        Ok(())
    }

    fn tell(status: ServiceStatus) -> windows_service::Result<()> {
        happened(Event::Told(status));
        Ok(())
    }

    fn events(job: Job, args: Vec<OsString>) -> Vec<Event> {
        attend(NAME, job, args, guard, tell).unwrap();
        EVENTS.take()
    }

    #[test]
    fn se_declara_parado_despues_de_trabajar() {
        let jobs: [(Job, ServiceExitCode); 4] = [
            (ends_with::<0>, ServiceExitCode::Win32(0)),
            (ends_with::<1>, ServiceExitCode::ServiceSpecific(1)),
            (ends_with::<2>, ServiceExitCode::ServiceSpecific(2)),
            (ends_with::<3>, ServiceExitCode::ServiceSpecific(3)),
        ];
        for (job, exit) in jobs {
            assert_eq!(
                events(job, from_windows(&["leer", "1"])),
                [
                    told(ServiceState::Running, ServiceExitCode::Win32(0)),
                    Event::Guarded,
                    Event::Worked(vec!["leer".into(), "1".into()]),
                    told(ServiceState::Stopped, exit),
                ]
            );
        }
    }

    #[test]
    fn un_panico_cuenta_como_fallo() {
        assert_eq!(
            events(|_| panic!("a propósito"), from_windows(&["leer"])),
            [
                told(ServiceState::Running, ServiceExitCode::Win32(0)),
                Event::Guarded,
                told(ServiceState::Stopped, ServiceExitCode::ServiceSpecific(1)),
            ]
        );
    }

    /// Un texto que Windows admite y no es Unicode.
    fn odd() -> OsString {
        OsString::from_wide(&[0xD800])
    }

    #[test]
    fn unas_ordenes_ilegibles_no_llegan_al_trabajo() {
        assert_eq!(
            events(ends_with::<0>, vec![NAME.into(), "leer".into(), odd()]),
            [
                told(ServiceState::Running, ServiceExitCode::Win32(0)),
                told(ServiceState::Stopped, ServiceExitCode::ServiceSpecific(2)),
            ]
        );
    }

    #[test]
    fn si_windows_no_le_deja_empezar_no_trabaja() {
        let refuse = |_| Err(Error::LaunchArgumentsNotSupported);
        let args = from_windows(&["leer"]);
        assert!(attend(NAME, ends_with::<0>, args, guard, refuse).is_err());
        assert_eq!(EVENTS.take(), []);
    }

    #[test]
    fn sin_vigilante_no_trabaja() {
        let no_guard = || Err(io::Error::other("no hay sitio para más hilos"));
        let args = from_windows(&["leer"]);
        attend(NAME, ends_with::<0>, args, no_guard, tell).unwrap();
        assert_eq!(
            EVENTS.take(),
            [
                told(ServiceState::Running, ServiceExitCode::Win32(0)),
                told(ServiceState::Stopped, ServiceExitCode::ServiceSpecific(1)),
            ]
        );
    }

    #[test]
    fn el_vigilante_cierra_al_llegar_al_limite() {
        let (sender, closed) = mpsc::channel();
        let start = Instant::now();
        close_after(SHORT, move || sender.send(start.elapsed()).unwrap()).unwrap();
        let after = closed.recv_timeout(LONG).expect("no ha cerrado");
        assert!(after >= SHORT, "{after:?}");
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        /// Lo que toma Windows mientras carga una biblioteca.
        fn LdrLockLoaderLock(flags: u32, state: *mut u32, cookie: *mut usize) -> i32;
    }

    /// Un trabajo que se queda parado, como si otro programa retuviera la biblioteca que carga.
    fn stuck(_: &[String]) -> u32 {
        let mut cookie = 0;
        // SAFETY: solo escribe en `cookie`. No se suelta: a este proceso solo le queda cerrarse.
        unsafe { LdrLockLoaderLock(0, null_mut(), &mut cookie) };
        loop {
            thread::park();
        }
    }

    /// Lo que se cierra es otro proceso: esta misma prueba, abierta con `STUCK`.
    #[test]
    fn un_trabajo_parado_no_deja_el_programa_abierto() {
        const STUCK: &str = "LIGHTKILLA_PRUEBA_PARADA";
        if env::var_os(STUCK).is_some() {
            let guard = || close_after(SHORT, close);
            let ended = attend(NAME, stuck, vec![], guard, tell);
            panic!("ha acabado sin cerrarse: {ended:?}");
        }
        let test = "host::tests::un_trabajo_parado_no_deja_el_programa_abierto";
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", test])
            .env(STUCK, "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() && start.elapsed() < LONG {
            thread::sleep(Duration::from_millis(5));
        }
        // Si ya se ha cerrado, no hace nada.
        let _ = child.kill();
        let code = child.wait().unwrap().code();
        assert!(start.elapsed() < LONG, "sigue abierto");
        assert_eq!(code, Some(exit::FAILED as i32));
    }

    #[test]
    fn las_ordenes_van_con_o_sin_el_nombre_delante() {
        let orders = |args: &[&str]| orders(NAME, args.iter().map(Into::into).collect()).unwrap();
        for args in [
            &["leer", "1"][..],
            &["LightKillaPrueba", "leer", "1"],
            &["LIGHTKILLAPRUEBA", "leer", "1"],
        ] {
            assert_eq!(orders(args), ["leer", "1"], "{args:?}");
        }
        assert!(orders(&[]).is_empty());
        assert!(orders(&[NAME]).is_empty());
        // Solo se quita uno, y solo delante: lo demás son órdenes.
        assert_eq!(orders(&[NAME, NAME, "leer"]), [NAME, "leer"]);
        assert_eq!(orders(&["leer", NAME]), ["leer", NAME]);
    }

    #[test]
    fn una_orden_que_no_es_unicode_no_vale() {
        assert_eq!(orders(NAME, vec![NAME.into(), "leer".into(), odd()]), None);
        assert_eq!(orders(NAME, vec![odd()]), None);
    }

    /// Las pruebas no se ejecutan desde Archivos de programa.
    #[test]
    fn fuera_de_archivos_de_programa_solo_vale_para_desarrollar() {
        assert_eq!(protected_exe().is_some(), cfg!(debug_assertions));
    }

    #[test]
    fn abierto_a_mano_no_trabaja() {
        let result = host(NAME, |_| panic!("no debe llamarse"), LONG);
        // 1063: el programa no lo ha abierto Windows como servicio.
        assert!(
            matches!(&result, Err(Error::Winapi(error)) if error.raw_os_error() == Some(1063)),
            "{result:?}"
        );
    }
}
