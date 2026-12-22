//! Cliente de los servicios de LightKilla: los inicia con sus órdenes y espera a que acaben.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::{Condvar, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};
use std::{fmt, thread};

use windows_service::service::{Service, ServiceAccess, ServiceExitCode};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_DISABLED, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_REQUEST_TIMEOUT,
};
use windows_sys::Win32::System::Services::{
    QueryServiceStatusEx, SC_STATUS_PROCESS_INFO, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
};

/// Habla con la RAM.
pub const RAM_SERVICE: &str = "LightKillaRam";
/// Busca e instala versiones nuevas.
pub const UPDATE_SERVICE: &str = "LightKillaActualizar";
/// El programa de los dos servicios, en la misma carpeta que la app.
pub const SERVICE_EXE: &str = "lightkilla-servicio.exe";

/// Tiempo entre una consulta y la siguiente.
const POLL: Duration = Duration::from_millis(20);

/// Códigos con los que acaban los servicios.
pub mod exit {
    pub const DONE: u32 = 0;
    /// No se ha podido. El motivo, si se sabe, está en el resultado del servicio.
    pub const FAILED: u32 = 1;
    /// Las órdenes no valen: no se ha hecho nada.
    pub const BAD_ARGS: u32 = 2;
    /// El programa no está en Archivos de programa: no se ha hecho nada.
    pub const UNPROTECTED: u32 = 3;
}

/// Por qué no se sabe cómo ha acabado una petición a un servicio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    /// No está instalado.
    Missing,
    Disabled,
    /// Este usuario no puede iniciarlo.
    Denied,
    /// No se ha llegado a iniciar: ha estado con otras peticiones hasta agotar el tiempo, o Windows
    /// no ha contestado al abrirlo.
    Busy,
    /// Windows no ha podido iniciarlo, con el código del error.
    NotStarted(u32),
    /// No ha acabado a tiempo.
    Timeout,
    /// Ha acabado, pero no se ha llegado a ver cómo.
    Lost,
    /// Su programa se ha cerrado de golpe, con el código que da Windows.
    Crashed(u32),
}

impl ServiceError {
    /// ¿Puede haber hecho algo el servicio? Con los demás errores es seguro que no.
    pub fn may_have_run(&self) -> bool {
        match self {
            Self::Timeout | Self::Lost | Self::Crashed(_) => true,
            // Windows puede haber abierto el programa sin tener respuesta a tiempo, y llegaría a
            // trabajar después. También lo dice si otro servicio lo tenía ocupado.
            Self::NotStarted(code) => *code == ERROR_SERVICE_REQUEST_TIMEOUT,
            Self::Missing | Self::Disabled | Self::Denied | Self::Busy => false,
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => {
                f.write_str("Falta un servicio de LightKilla. Vuelve a instalar LightKilla.")
            }
            Self::Disabled => f.write_str(
                "Un servicio de LightKilla está desactivado. Vuelve a instalar LightKilla para \
                 activarlo.",
            ),
            Self::Denied => f.write_str(
                "Windows no deja usar el servicio de LightKilla. Vuelve a instalar LightKilla.",
            ),
            Self::Busy => f.write_str(
                "El servicio de LightKilla está ocupado. Espera unos segundos y vuelve a \
                 intentarlo.",
            ),
            // Puede haber empezado: reiniciar el PC cortaría lo que esté haciendo.
            Self::NotStarted(ERROR_SERVICE_REQUEST_TIMEOUT) => f.write_str(
                "Windows no ha dicho si el servicio de LightKilla ha empezado. Espera un minuto y \
                 vuelve a intentarlo.",
            ),
            Self::NotStarted(code) => write!(
                f,
                "El servicio de LightKilla no ha podido empezar (error {code}). Reinicia el PC y, \
                 si sigue igual, vuelve a instalar LightKilla."
            ),
            Self::Timeout | Self::Lost | Self::Crashed(_) => f.write_str(
                "El servicio de LightKilla no ha dicho cómo ha acabado. Vuelve a intentarlo.",
            ),
        }
    }
}

impl std::error::Error for ServiceError {}

/// Cómo está un servicio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    /// Empezando o en marcha, con el número de su proceso si Windows lo da.
    Active(Option<NonZeroU32>),
    Stopped(ServiceExitCode),
}

/// Un servicio abierto y el reloj, para poder probar la espera sin ellos.
trait Target {
    /// Inicia el servicio, o da el código del error de Windows.
    fn start(&mut self, args: &[String]) -> Result<(), u32>;
    /// `None` si Windows no lo dice.
    fn status(&mut self) -> Option<Status>;
    /// Cuánto lleva la llamada.
    fn elapsed(&self) -> Duration;
    fn wait(&mut self, d: Duration);
}

/// `tell` le dice a quien espera si el inicio está pedido, y contesta si sigue esperando.
fn call(
    target: &mut dyn Target,
    args: &[String],
    limit: Duration,
    tell: &dyn Fn(bool) -> bool,
) -> Result<u32, ServiceError> {
    loop {
        if target.elapsed() >= limit || !tell(true) {
            return Err(ServiceError::Busy);
        }
        match target.start(args) {
            Ok(()) => break,
            Err(ERROR_SERVICE_ALREADY_RUNNING) => tell(false),
            Err(code) => return Err(not_started(code)),
        };
        target.wait(POLL);
    }
    let mut ours = None;
    loop {
        match target.status() {
            Some(Status::Stopped(code)) => return ended(code),
            Some(Status::Active(process)) if ours.is_none() || ours == process => ours = process,
            // Con otro proceso, lo nuestro ya acabó y alguien lo ha vuelto a iniciar: lo que diga a
            // partir de ahora es de esa otra petición.
            Some(Status::Active(_)) | None => return Err(ServiceError::Lost),
        }
        if target.elapsed() >= limit {
            return Err(ServiceError::Timeout);
        }
        target.wait(POLL);
    }
}

/// Por qué no ha empezado, según el código del error de Windows.
fn not_started(code: u32) -> ServiceError {
    match code {
        ERROR_SERVICE_DOES_NOT_EXIST => ServiceError::Missing,
        ERROR_SERVICE_DISABLED => ServiceError::Disabled,
        ERROR_ACCESS_DENIED => ServiceError::Denied,
        _ => ServiceError::NotStarted(code),
    }
}

/// Con qué código se ha parado.
fn ended(code: ServiceExitCode) -> Result<u32, ServiceError> {
    match code {
        ServiceExitCode::NO_ERROR => Ok(exit::DONE),
        ServiceExitCode::ServiceSpecific(code) => Ok(code),
        // No lo ha puesto el servicio, sino Windows.
        ServiceExitCode::Win32(code) => Err(ServiceError::Crashed(code)),
    }
}

/// Los servicios que está usando este programa.
static IN_USE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static FREED: Condvar = Condvar::new();

/// El turno para usar un servicio, mientras exista. Solo ordena las llamadas de este programa: sin
/// él, una podría iniciarlo antes de que la anterior viera cómo ha acabado la suya.
struct Turn(String);

impl Turn {
    /// `None` si no le toca antes de `limit`.
    fn take(service: &str, limit: Duration) -> Option<Self> {
        let in_use = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut in_use, wait) = FREED
            .wait_timeout_while(in_use, limit, |in_use| in_use.contains(service))
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() {
            return None;
        }
        in_use.insert(service.into());
        Some(Self(service.into()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut in_use = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        in_use.remove(&self.0);
        drop(in_use);
        FREED.notify_all();
    }
}

/// Un servicio de Windows, desde que se pidió usarlo.
struct Opened {
    service: Service,
    start: Instant,
}

impl Opened {
    fn new(service: &str, start: Instant) -> Result<Self, ServiceError> {
        let access = ServiceAccess::START | ServiceAccess::QUERY_STATUS;
        let service = open(service, access).map_err(|error| not_started(os_code(&error)))?;
        Ok(Self { service, start })
    }
}

impl Target for Opened {
    fn start(&mut self, args: &[String]) -> Result<(), u32> {
        self.service.start(args).map_err(|error| os_code(&error))
    }

    fn status(&mut self) -> Option<Status> {
        status(&self.service)
    }

    fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    fn wait(&mut self, d: Duration) {
        thread::sleep(d);
    }
}

fn open(service: &str, access: ServiceAccess) -> windows_service::Result<Service> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?
        .open_service(service, access)
}

/// `Service::query_status` solo da el proceso de un servicio en marcha. Aquí hace falta desde que
/// empieza, para no confundirlo con el siguiente. Windows avisa de que mientras empieza puede no
/// valer; en los arranques vistos da 0 y después el definitivo. Si diera otro, la petición acabaría
/// en [`ServiceError::Lost`], nunca en un éxito falso.
fn status(service: &Service) -> Option<Status> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: el servicio está abierto y se da el tamaño de `status`.
    let read = unsafe {
        QueryServiceStatusEx(
            service.raw_handle(),
            SC_STATUS_PROCESS_INFO,
            (&raw mut status).cast(),
            size_of_val(&status) as u32,
            &mut needed,
        )
    };
    match (read, status.dwCurrentState) {
        (0, _) => None,
        (_, SERVICE_STOPPED) => Some(Status::Stopped(ServiceExitCode::from(&status))),
        _ => Some(Status::Active(NonZeroU32::new(status.dwProcessId))),
    }
}

/// El código del error de Windows. Los demás errores son de texto que no se le puede pasar.
fn os_code(error: &windows_service::Error) -> u32 {
    let code = match error {
        windows_service::Error::Winapi(error) => error.raw_os_error(),
        _ => None,
    };
    code.map_or(ERROR_INVALID_PARAMETER, |code| code as u32)
}

/// Lo que el hilo que habla con Windows cuenta a quien espera.
enum Progress {
    /// Si el inicio está pedido: desde ese momento, el servicio puede llegar a hacer algo.
    Asked(bool),
    Ended(Result<u32, ServiceError>),
}

/// Inicia el servicio con esas órdenes, espera a que se pare y devuelve su código, uno de los de
/// [`exit`]. Si ya está en marcha, espera su turno. Nunca tarda más que `limit`, aunque Windows
/// retenga el inicio: puede hacerlo durante minutos, según su ajuste `ServicesPipeTimeout`.
pub fn run(service: &str, args: &[&str], limit: Duration) -> Result<u32, ServiceError> {
    run_on(service, args, limit, Opened::new)
}

/// Con Windows habla otro hilo, porque cualquier paso puede quedarse parado: en `limit` se le deja
/// de esperar. También abre él el servicio, que no puede pasar de un hilo a otro.
fn run_on<T: Target>(
    service: &str,
    args: &[&str],
    limit: Duration,
    open: impl FnOnce(&str, Instant) -> Result<T, ServiceError> + Send + 'static,
) -> Result<u32, ServiceError> {
    let start = Instant::now();
    let service = service.to_string();
    let args: Vec<String> = args.iter().map(|&arg| arg.into()).collect();
    // Sin sitio para guardar mensajes, `send` solo va bien si el otro lado lo ha recibido. Así,
    // quien deja de esperar sabe si el inicio está pedido, y después ya no se puede pedir.
    let (sender, receiver) = mpsc::sync_channel(0);
    // Si Windows no puede crear el hilo, se suelta `sender` y se contesta `Busy`.
    let _ = thread::Builder::new().spawn(move || {
        let talk = || {
            // Lo conserva hasta que Windows contesta, aunque ya no espere nadie.
            let _turn = Turn::take(&service, limit).ok_or(ServiceError::Busy)?;
            let tell = |asked| sender.send(Progress::Asked(asked)).is_ok();
            call(&mut open(&service, start)?, &args, limit, &tell)
        };
        let ended = talk();
        let _ = sender.send(Progress::Ended(ended));
    });
    let mut asked = false;
    loop {
        match receiver.recv_timeout(limit.saturating_sub(start.elapsed())) {
            Ok(Progress::Asked(now)) => asked = now,
            Ok(Progress::Ended(ended)) => return ended,
            Err(_) if asked => return Err(ServiceError::Timeout),
            Err(_) => return Err(ServiceError::Busy),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(1);
    /// Con el reloj de verdad: lo que se espera a quien no va a contestar, y a quien sí.
    const SHORT: Duration = Duration::from_millis(200);
    const LONG: Duration = Duration::from_secs(60);
    /// En marcha, pero Windows todavía no dice con qué proceso.
    const STARTING: Status = Status::Active(None);
    const ABORTED: Status = Status::Stopped(ServiceExitCode::Win32(1067));

    fn active(process: u32) -> Status {
        Status::Active(NonZeroU32::new(process))
    }

    /// Como deja Windows un servicio de LightKilla que acaba con ese código.
    fn stopped(code: u32) -> Status {
        Status::Stopped(match code {
            0 => ServiceExitCode::Win32(0),
            code => ServiceExitCode::ServiceSpecific(code),
        })
    }

    /// Un servicio de mentira: da sus respuestas en orden y repite la última. Su reloj solo avanza
    /// cuando se espera.
    struct Fake {
        starts: Vec<Result<(), u32>>,
        statuses: Vec<Option<Status>>,
        clock: Duration,
        /// Las órdenes con las que ha empezado cada vez.
        started: Vec<Vec<String>>,
    }

    fn fake(starts: &[Result<(), u32>], statuses: &[Status]) -> Fake {
        Fake {
            starts: starts.to_vec(),
            statuses: statuses.iter().copied().map(Some).collect(),
            clock: Duration::ZERO,
            started: vec![],
        }
    }

    fn next<T: Copy>(answers: &mut Vec<T>) -> T {
        match answers[..] {
            [last] => last,
            _ => answers.remove(0),
        }
    }

    impl Target for Fake {
        fn start(&mut self, args: &[String]) -> Result<(), u32> {
            next(&mut self.starts)?;
            self.started.push(args.to_vec());
            Ok(())
        }

        fn status(&mut self) -> Option<Status> {
            assert_eq!(self.started.len(), 1, "solo se mira tras iniciarlo");
            next(&mut self.statuses)
        }

        fn elapsed(&self) -> Duration {
            self.clock
        }

        fn wait(&mut self, d: Duration) {
            self.clock += d;
        }
    }

    impl Fake {
        fn call(&mut self) -> Result<u32, ServiceError> {
            self.call_telling(&|_| true)
        }

        fn call_telling(&mut self, tell: &dyn Fn(bool) -> bool) -> Result<u32, ServiceError> {
            let args = ["leer", "00000000000000ff"].map(String::from);
            call(self, &args, LIMIT, tell)
        }
    }

    #[test]
    fn devuelve_el_codigo_de_salida() {
        for code in [0, 1, 2, 3] {
            let mut service = fake(&[Ok(())], &[STARTING, active(100), stopped(code)]);
            assert_eq!(service.call(), Ok(code));
            assert_eq!(service.started, [["leer", "00000000000000ff"]]);
            assert_eq!(service.clock, 2 * POLL);
        }
    }

    #[test]
    fn si_ya_ha_acabado_no_espera() {
        let mut service = fake(&[Ok(())], &[stopped(2)]);
        assert_eq!(service.call(), Ok(2));
        assert_eq!(service.clock, Duration::ZERO);
    }

    #[test]
    fn espera_su_turno_si_ya_esta_en_marcha() {
        let mut service = fake(&[Err(1056), Err(1056), Ok(())], &[active(100), stopped(0)]);
        assert_eq!(service.call(), Ok(0));
        assert_eq!(service.started.len(), 1);
        assert_eq!(service.clock, 3 * POLL);
    }

    #[test]
    fn ocupado_hasta_el_limite() {
        let mut service = fake(&[Err(1056)], &[active(100)]);
        assert_eq!(service.call(), Err(ServiceError::Busy));
        assert!(service.started.is_empty());
        assert_eq!(service.clock, LIMIT);
    }

    #[test]
    fn el_limite_es_para_todo_junto() {
        let half = (LIMIT.as_millis() / POLL.as_millis() / 2) as usize;
        let mut starts = vec![Err(1056); half];
        starts.push(Ok(()));
        let mut service = fake(&starts, &[active(100)]);
        assert_eq!(service.call(), Err(ServiceError::Timeout));
        assert_eq!(service.clock, LIMIT);
    }

    #[test]
    fn otro_lo_inicia_justo_despues() {
        for statuses in [
            &[active(100), active(200), stopped(0)][..],
            &[STARTING, active(100), active(200), stopped(0)],
            // Sin saber con qué proceso, pero ya no puede ser el de antes.
            &[active(100), STARTING, stopped(2)],
        ] {
            let mut service = fake(&[Ok(())], statuses);
            assert_eq!(service.call(), Err(ServiceError::Lost), "{statuses:?}");
        }
    }

    #[test]
    fn no_acaba() {
        let mut service = fake(&[Ok(())], &[active(100)]);
        assert_eq!(service.call(), Err(ServiceError::Timeout));
        assert_eq!(service.clock, LIMIT);
    }

    #[test]
    fn sin_tiempo_no_se_inicia() {
        let mut service = fake(&[Ok(())], &[stopped(0)]);
        service.clock = LIMIT;
        assert_eq!(service.call(), Err(ServiceError::Busy));
        assert!(service.started.is_empty());
    }

    #[test]
    fn avisa_de_si_el_inicio_esta_pedido() {
        let told = RefCell::new(vec![]);
        let tell = |asked| {
            told.borrow_mut().push(asked);
            true
        };
        let mut service = fake(&[Err(1056), Err(1056), Ok(())], &[stopped(0)]);
        assert_eq!(service.call_telling(&tell), Ok(0));
        assert_eq!(told.take(), [true, false, true, false, true]);
    }

    #[test]
    fn si_nadie_espera_no_se_inicia() {
        let mut service = fake(&[Ok(())], &[stopped(0)]);
        assert_eq!(service.call_telling(&|_| false), Err(ServiceError::Busy));
        assert!(service.started.is_empty());
    }

    /// Un servicio de mentira que hace lo que diga la prueba al iniciarlo y al esperar. Al mirarlo,
    /// ya ha acabado. Su reloj está parado: solo cuenta el de verdad.
    struct Scripted<S, W> {
        on_start: S,
        on_wait: W,
    }

    impl<S: FnMut() -> Result<(), u32>, W: FnMut()> Target for Scripted<S, W> {
        fn start(&mut self, _: &[String]) -> Result<(), u32> {
            (self.on_start)()
        }

        fn status(&mut self) -> Option<Status> {
            Some(stopped(0))
        }

        fn elapsed(&self) -> Duration {
            Duration::ZERO
        }

        fn wait(&mut self, _: Duration) {
            (self.on_wait)();
        }
    }

    /// Lo intenta cada vez con el doble de tiempo, hasta que dé cierto: con el PC muy cargado, el hilo
    /// que habla con Windows puede no llegar antes al punto que se quiere probar.
    fn with_enough_time(attempt: impl Fn(Duration) -> bool) {
        let mut limit = SHORT;
        while !attempt(limit) {
            limit *= 2;
            assert!(limit < LONG, "no llega nunca");
        }
    }

    /// Windows puede retener el inicio más de lo que se quiere esperar.
    #[test]
    fn si_windows_no_contesta_se_deja_de_esperar() {
        const SERVICE: &str = "LightKillaNoExiste-parado";
        with_enough_time(|limit| {
            let (answer, answered) = mpsc::channel::<()>();
            let stuck = move |_: &str, _| {
                let on_start = move || {
                    let _ = answered.recv_timeout(LONG);
                    Ok(())
                };
                let on_wait = || {};
                Ok(Scripted { on_start, on_wait })
            };
            let start = Instant::now();
            let ended = run_on(SERVICE, &[], limit, stuck);
            assert!(start.elapsed() < LONG, "{:?}", start.elapsed());
            if ended == Err(ServiceError::Busy) {
                // No ha llegado a pedir el inicio.
                return false;
            }
            assert_eq!(ended, Err(ServiceError::Timeout));
            // Conserva el turno: su petición sigue en manos de Windows.
            let missing = |_: &str, _| Err::<Opened, _>(ServiceError::Missing);
            let ended = run_on(SERVICE, &[], SHORT, missing);
            assert_eq!(ended, Err(ServiceError::Busy));
            // Lo suelta cuando Windows contesta.
            answer.send(()).unwrap();
            assert!(Turn::take(SERVICE, LONG).is_some());
            true
        });
    }

    /// `Busy` asegura que no se ha hecho nada, y tampoco puede hacerse después.
    #[test]
    fn si_se_deja_de_esperar_ya_no_se_inicia() {
        const SERVICE: &str = "LightKillaNoExiste-ocupado";
        with_enough_time(|limit| {
            let starts = Arc::new(AtomicU32::new(0));
            let (resume, resumed) = mpsc::channel::<()>();
            let counted = starts.clone();
            let busy = move |_: &str, _| {
                // La primera vez está con otra petición; la segunda ya empezaría.
                let on_start = move || match counted.fetch_add(1, Ordering::Relaxed) {
                    0 => Err(ERROR_SERVICE_ALREADY_RUNNING),
                    _ => Ok(()),
                };
                let on_wait = move || {
                    let _ = resumed.recv_timeout(LONG);
                };
                Ok(Scripted { on_start, on_wait })
            };
            let ended = run_on(SERVICE, &[], limit, busy);
            // Si no ha llegado a esperar, ya no hay quien lo reciba.
            let _ = resume.send(());
            assert!(Turn::take(SERVICE, LONG).is_some());
            let starts = starts.load(Ordering::Relaxed);
            assert!(starts < 2, "se ha iniciado cuando ya no esperaba nadie");
            (ended, starts) == (Err(ServiceError::Busy), 1)
        });
    }

    #[test]
    fn se_cae() {
        let mut service = fake(&[Ok(())], &[active(100), ABORTED]);
        assert_eq!(service.call(), Err(ServiceError::Crashed(1067)));
    }

    #[test]
    fn windows_no_dice_como_esta() {
        let mut service = fake(&[Ok(())], &[]);
        service.statuses = vec![Some(active(100)), None];
        assert_eq!(service.call(), Err(ServiceError::Lost));
    }

    #[test]
    fn errores_al_abrir() {
        for (code, expected) in [
            (1060, ServiceError::Missing),
            (1058, ServiceError::Disabled),
            (5, ServiceError::Denied),
            (1053, ServiceError::NotStarted(1053)),
        ] {
            let mut service = fake(&[Err(code)], &[stopped(0)]);
            assert_eq!(service.call(), Err(expected), "{code}");
            assert!(service.started.is_empty());
        }
    }

    #[test]
    fn un_servicio_que_no_existe() {
        assert_eq!(
            run("LightKillaNoExiste", &["leer"], LONG),
            Err(ServiceError::Missing)
        );
    }

    /// Solo pregunta por uno de Windows que está siempre en marcha.
    #[test]
    fn windows_dice_el_proceso_de_un_servicio() {
        let service = open("RpcSs", ServiceAccess::QUERY_STATUS).unwrap();
        assert!(matches!(status(&service), Some(Status::Active(Some(_)))));
    }

    #[test]
    fn las_llamadas_al_mismo_servicio_van_en_fila() {
        const SERVICE: &str = "LightKillaNoExiste-fila";
        let turn = Turn::take(SERVICE, Duration::ZERO).unwrap();
        // Sin el turno, ni siquiera se mira si existe.
        assert_eq!(run(SERVICE, &[], SHORT), Err(ServiceError::Busy));
        assert_eq!(
            run("LightKillaNoExiste-otro", &[], LONG),
            Err(ServiceError::Missing)
        );
        let waiting = thread::spawn(|| run(SERVICE, &[], LONG));
        thread::sleep(SHORT);
        assert!(!waiting.is_finished());
        drop(turn);
        assert_eq!(waiting.join().unwrap(), Err(ServiceError::Missing));
    }

    #[test]
    fn cada_error_dice_que_hacer() {
        const UNKNOWN: &str =
            "El servicio de LightKilla no ha dicho cómo ha acabado. Vuelve a intentarlo.";
        for (error, text, may_have_run) in [
            (
                ServiceError::Missing,
                "Falta un servicio de LightKilla. Vuelve a instalar LightKilla.",
                false,
            ),
            (
                ServiceError::Disabled,
                "Un servicio de LightKilla está desactivado. Vuelve a instalar LightKilla para activarlo.",
                false,
            ),
            (
                ServiceError::Denied,
                "Windows no deja usar el servicio de LightKilla. Vuelve a instalar LightKilla.",
                false,
            ),
            (
                ServiceError::Busy,
                "El servicio de LightKilla está ocupado. Espera unos segundos y vuelve a intentarlo.",
                false,
            ),
            (
                ServiceError::NotStarted(1069),
                "El servicio de LightKilla no ha podido empezar (error 1069). Reinicia el PC y, si sigue igual, vuelve a instalar LightKilla.",
                false,
            ),
            // Windows puede haber abierto el programa, aunque no le haya contestado a tiempo.
            (
                ServiceError::NotStarted(1053),
                "Windows no ha dicho si el servicio de LightKilla ha empezado. Espera un minuto y vuelve a intentarlo.",
                true,
            ),
            (ServiceError::Timeout, UNKNOWN, true),
            (ServiceError::Lost, UNKNOWN, true),
            (ServiceError::Crashed(1067), UNKNOWN, true),
        ] {
            assert_eq!(error.to_string(), text);
            assert_eq!(error.may_have_run(), may_have_run, "{error:?}");
        }
    }
}
