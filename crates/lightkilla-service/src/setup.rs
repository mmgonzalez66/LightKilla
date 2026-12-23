//! Lo que LightKilla deja puesto en Windows: los dos servicios y la tarea programada que busca
//! versiones nuevas. El instalador abre este programa con `registrar` y el desinstalador, con
//! `retirar`.
//!
//! Las frases que dan solo usan palabras sin acentos ni eñes: el instalador las lee con la página de
//! códigos de cada PC.

use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use std::{fs, thread};

use lightkilla_core::service::{RAM_SERVICE, UPDATE_SERVICE};
use lightkilla_core::update::{FOLDER, UpdateStatus, read_status, write_status};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE, TASK_CREATION, TASK_LOGON_SERVICE_ACCOUNT,
    TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING};
use windows_service::service::{
    Service, ServiceAccess, ServiceErrorControl, ServiceInfo, ServiceStartType, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE,
    GetLastError, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfigW, SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, SERVICE_WIN32_OWN_PROCESS,
    SetServiceObjectSecurity,
};
use windows_sys::core::{BOOL, w};

use crate::host::protected_exe;

/// Un servicio, como tiene que quedar en Windows.
struct Entry {
    name: &'static str,
    /// Con qué orden abre Windows este programa.
    order: &'static str,
    title: &'static str,
    description: &'static str,
}

const SERVICES: [Entry; 2] = [
    Entry {
        name: RAM_SERVICE,
        order: crate::RAM,
        title: "LightKilla: luces de la RAM",
        description: "Lee y cambia las luces de la RAM cuando lo pide LightKilla. Se para al acabar.",
    },
    Entry {
        name: UPDATE_SERVICE,
        order: crate::UPDATE,
        title: "LightKilla: actualizaciones",
        description: "Busca e instala las versiones nuevas de LightKilla. Se para al acabar.",
    },
];

/// Los permisos de serie de los servicios de Windows y uno más: quien ha iniciado sesión en el PC
/// (`IU`) puede iniciarlos (`RP`). No puede cambiarlos, pararlos ni borrarlos.
const PERMISSIONS: &str = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
                           (A;;CCLCSWRPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)";

/// Windows no admite dos puntos en el nombre de una tarea.
const TASK: &str = "LightKilla - actualizaciones";
const TASK_XML: &str = include_str!("tarea.xml");
/// Los permisos de la tarea: el sistema y los administradores pueden todo, y los usuarios (`BU`), solo
/// verla. No hereda los de la carpeta (`P`) y su dueño (`OW`) no puede volver a cambiarlos. Windows solo
/// los pone al crearla: ver [`renew_task`].
const TASK_PERMISSIONS: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)(A;;FR;;;OW)";
/// Lo que contesta Windows si la tarea no existe.
const NO_TASK: u32 = 0x8007_0002;
/// Lo que contesta si no la deja cambiar.
const DENIED: u32 = 0x8007_0005;

/// Lo que se espera a que Windows acabe de borrar un servicio o deje crear la tarea.
const LIMIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(200);

/// Windows y el reloj, para poder probar los pasos sin tocar el PC. Los errores son los códigos que
/// da Windows.
trait Outside {
    /// Deja el servicio como dice `entry`, exista ya o no.
    fn set_service(&self, entry: &Entry, exe: &Path) -> Result<(), u32>;
    /// Pide borrarlo: Windows lo hace cuando se para y ningún programa lo tiene abierto.
    fn delete_service(&self, name: &str) -> Result<(), u32>;
    fn has_service(&self, name: &str) -> bool;
    /// La crea. Falla si ya hay una con ese nombre.
    fn create_task(&self, xml: &str) -> Result<(), u32>;
    fn delete_task(&self) -> Result<(), u32>;
    /// Cuánto se lleva trabajando.
    fn elapsed(&self) -> Duration;
    fn wait(&self, d: Duration);
}

/// Deja listos la tarea y los servicios, estén ya o no. Da una frase por cada cosa que no haya podido
/// hacer.
pub fn register() -> Vec<String> {
    match protected_exe() {
        Some(exe) => set_up(&Windows(Instant::now()), &exe),
        // El sistema abriría un programa que cualquiera puede cambiar.
        None => vec!["LightKilla solo se registra desde la carpeta Archivos de programa.".into()],
    }
}

/// Quita la tarea y los servicios, y espera a que no quede ninguno. Da una frase por cada cosa que no
/// haya podido hacer.
pub fn retire() -> Vec<String> {
    clear(&Windows(Instant::now()))
}

fn set_up(outside: &impl Outside, exe: &Path) -> Vec<String> {
    let mut problems = vec![];
    let downloads = exe.with_file_name(FOLDER);
    if let Err(error) = fs::create_dir_all(&downloads) {
        let code = error.raw_os_error().unwrap_or_default();
        problems.push(format!(
            "No se ha podido crear la carpeta {FOLDER} (error {code})."
        ));
    }
    forget_outcome(&downloads);
    for entry in &SERVICES {
        let name = entry.name;
        match set_service(outside, entry, exe) {
            Ok(()) => {}
            Err(ERROR_SERVICE_MARKED_FOR_DELETE) => problems.push(format!(
                "El servicio {name} de antes sigue a medio borrar. Reinicia el PC y vuelve a \
                 instalar LightKilla."
            )),
            Err(code) => problems.push(format!(
                "No se ha podido registrar el servicio {name} (error {code})."
            )),
        }
    }
    if let Err(code) = renew_task(outside) {
        problems.push(format!(
            "No se ha podido registrar la tarea programada (error {code:#x})."
        ));
    }
    problems
}

/// Olvida cómo acabó la última actualización: qué versión instaló el servicio, porque la de ahora
/// puede haberla puesto el usuario y ser anterior, y por qué falló, porque quizá la ha puesto para
/// arreglarlo. Si la ha instalado el servicio, lo apunta él cuando acaba el instalador.
fn forget_outcome(downloads: &Path) {
    let before = read_status(downloads);
    let after = UpdateStatus {
        error: None,
        installed: None,
        ..before.clone()
    };
    if after != before {
        // Si no se puede, como mucho la app enseñará algo de antes: no es un fallo.
        let _ = write_status(downloads, &after);
    }
}

/// Si Windows está acabando de borrar el de antes, lo espera.
fn set_service(outside: &impl Outside, entry: &Entry, exe: &Path) -> Result<(), u32> {
    loop {
        match outside.set_service(entry, exe) {
            Err(ERROR_SERVICE_MARKED_FOR_DELETE) if outside.elapsed() < LIMIT => outside.wait(POLL),
            set => return set,
        }
    }
}

/// Quita la que haya y crea otra. Si solo se cambiara, Windows dejaría los permisos que tenía, y quien se
/// hubiera adelantado a crearla con ese nombre podría seguir cambiándola.
///
/// Insiste, porque sin ninguna este PC ya no se actualizaría solo.
fn renew_task(outside: &impl Outside) -> Result<(), u32> {
    let renew = |xml: &str| match outside.delete_task() {
        Ok(()) | Err(NO_TASK) => outside.create_task(xml),
        failed => failed,
    };
    loop {
        match renew(TASK_XML).or_else(|_| renew(&without_network())) {
            Err(code) if code != DENIED && outside.elapsed() < LIMIT => outside.wait(POLL),
            renewed => return renewed,
        }
    }
}

/// La tarea sin el aviso de que hay red. Si a Windows le falta el registro de donde sale puede no crearla, y
/// mirar cada pocos minutos basta.
fn without_network() -> String {
    let (before, rest) = TASK_XML.split_once("<EventTrigger>").unwrap_or_default();
    let (_, after) = rest.split_once("</EventTrigger>").unwrap_or_default();
    format!("{before}{after}")
}

fn clear(outside: &impl Outside) -> Vec<String> {
    let mut problems = vec![];
    // Lo primero, porque podría volver a iniciar un servicio.
    match outside.delete_task() {
        Ok(()) | Err(NO_TASK) => {}
        Err(code) => problems.push(format!(
            "No se ha podido quitar la tarea programada (error {code:#x})."
        )),
    }
    let mut leaving = vec![];
    for Entry { name, .. } in &SERVICES {
        match outside.delete_service(name) {
            Ok(()) | Err(ERROR_SERVICE_MARKED_FOR_DELETE) => leaving.push(name),
            Err(ERROR_SERVICE_DOES_NOT_EXIST) => {}
            Err(code) => problems.push(format!(
                "No se ha podido quitar el servicio {name} (error {code})."
            )),
        }
    }
    loop {
        leaving.retain(|name| outside.has_service(name));
        if leaving.is_empty() || outside.elapsed() >= LIMIT {
            break;
        }
        outside.wait(POLL);
    }
    problems.extend(leaving.iter().map(|name| {
        format!(
            "El servicio {name} sigue en uso. Windows lo borra cuando acabe o al reiniciar el PC."
        )
    }));
    problems
}

/// Este PC, y cuándo se empezó.
struct Windows(Instant);

impl Outside for Windows {
    fn set_service(&self, entry: &Entry, exe: &Path) -> Result<(), u32> {
        let access = ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE;
        let manager = ServiceManager::local_computer(None::<&str>, access).map_err(code)?;
        let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::WRITE_DAC;
        let service = match manager.open_service(entry.name, access).map_err(code) {
            Err(ERROR_SERVICE_DOES_NOT_EXIST) => {
                let info = ServiceInfo {
                    name: entry.name.into(),
                    display_name: entry.title.into(),
                    service_type: ServiceType::OWN_PROCESS,
                    start_type: ServiceStartType::OnDemand,
                    error_control: ServiceErrorControl::Normal,
                    executable_path: exe.into(),
                    launch_arguments: vec![entry.order.into()],
                    dependencies: vec![],
                    // El sistema.
                    account_name: None,
                    account_password: None,
                };
                manager.create_service(&info, access).map_err(code)?
            }
            opened => opened?,
        };
        configure(&service, entry, exe)?;
        service.set_description(entry.description).map_err(code)?;
        let permissions = Permissions::new(PERMISSIONS)?;
        // SAFETY: el servicio está abierto y los permisos siguen vivos.
        done(unsafe {
            SetServiceObjectSecurity(
                service.raw_handle(),
                DACL_SECURITY_INFORMATION,
                permissions.0,
            )
        })
    }

    fn delete_service(&self, name: &str) -> Result<(), u32> {
        open(name, ServiceAccess::DELETE)?.delete().map_err(code)
    }

    fn has_service(&self, name: &str) -> bool {
        let opened = open(name, ServiceAccess::QUERY_STATUS);
        !matches!(opened, Err(ERROR_SERVICE_DOES_NOT_EXIST))
    }

    fn create_task(&self, xml: &str) -> Result<(), u32> {
        give_task(xml, TASK_CREATE)
    }

    fn delete_task(&self) -> Result<(), u32> {
        // SAFETY: el nombre sigue vivo mientras dura la llamada.
        let deleted = tasks().and_then(|tasks| unsafe { tasks.DeleteTask(&BSTR::from(TASK), 0) });
        deleted.map_err(|error| error.code().0 as u32)
    }

    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }

    fn wait(&self, d: Duration) {
        thread::sleep(d);
    }
}

fn open(name: &str, access: ServiceAccess) -> Result<Service, u32> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .and_then(|manager| manager.open_service(name, access))
        .map_err(code)
}

/// Pone todos los datos del servicio, aunque los hubieran cambiado. No se usa `Service::change_config`
/// porque decide por su cuenta si la ruta lleva comillas y no deja comprobarlo.
fn configure(service: &Service, entry: &Entry, exe: &Path) -> Result<(), u32> {
    let line = HSTRING::from(command_line(exe, entry.order));
    let title = HSTRING::from(entry.title);
    // SAFETY: el servicio está abierto, los textos acaban en cero y lo que es nulo no cambia.
    done(unsafe {
        ChangeServiceConfigW(
            service.raw_handle(),
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_DEMAND_START,
            SERVICE_ERROR_NORMAL,
            line.as_ptr(),
            null(),
            null_mut(),
            null(),
            w!("LocalSystem"),
            w!(""),
            title.as_ptr(),
        )
    })
}

/// Lo que ejecuta Windows. Sin las comillas probaría antes con `C:\Program.exe`.
fn command_line(exe: &Path, order: &str) -> String {
    format!("\"{}\" {order}", exe.display())
}

/// La carpeta principal del Programador de tareas.
fn tasks() -> windows::core::Result<ITaskFolder> {
    let nothing = VARIANT::default();
    // SAFETY: COM se inicia antes de usarlo y todo lo que se pasa sigue vivo mientras dura cada
    // llamada. No se cierra: el programa acaba enseguida.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&nothing, &nothing, &nothing, &nothing)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// Le da a Windows la tarea de `xml` para que haga con ella lo que diga `what`.
fn give_task(xml: &str, what: TASK_CREATION) -> Result<(), u32> {
    let nothing = VARIANT::default();
    let given = tasks().and_then(|tasks| {
        // SAFETY: todo lo que se pasa sigue vivo mientras dura la llamada.
        unsafe {
            tasks.RegisterTask(
                &BSTR::from(TASK),
                &BSTR::from(xml),
                what.0,
                &nothing,
                &nothing,
                TASK_LOGON_SERVICE_ACCOUNT,
                &VARIANT::from(TASK_PERMISSIONS),
            )
        }
    });
    match given {
        Err(error) if error.code().is_err() => Err(error.code().0 as u32),
        // Si solo se valida, Windows no da ninguna tarea y llega como un error que no lo es.
        _ => Ok(()),
    }
}

/// Unos permisos, como los entiende Windows.
struct Permissions(PSECURITY_DESCRIPTOR);

impl Permissions {
    fn new(text: &str) -> Result<Self, u32> {
        let text = HSTRING::from(text);
        let mut descriptor = null_mut();
        // SAFETY: el texto acaba en cero. Lo que reserva Windows se libera al soltarlo.
        done(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        })?;
        Ok(Self(descriptor))
    }
}

impl Drop for Permissions {
    fn drop(&mut self) {
        // SAFETY: lo reservó Windows y ya no se usa.
        unsafe { LocalFree(self.0) };
    }
}

/// Lo que ha contestado Windows a la última llamada, que da cero si falla.
fn done(answer: BOOL) -> Result<(), u32> {
    match answer {
        // SAFETY: solo lee el código del error de este hilo.
        0 => Err(unsafe { GetLastError() }),
        _ => Ok(()),
    }
}

/// El código del error de Windows. Los demás errores son de textos que no admite, y estos son fijos.
fn code(error: windows_service::Error) -> u32 {
    match error {
        windows_service::Error::Winapi(error) => error.raw_os_error().unwrap_or_default() as u32,
        _ => ERROR_INVALID_PARAMETER,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::io;
    use std::process::Command;

    use lightkilla_core::service::SERVICE_EXE;
    use lightkilla_core::testing::Folder;
    use lightkilla_core::update::Attempts;
    use windows::Win32::System::TaskScheduler::TASK_VALIDATE_ONLY;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED};
    use windows_sys::Win32::Security::{
        AccessCheck, DuplicateToken, GENERIC_MAPPING, GetTokenInformation, PRIVILEGE_SET,
        SecurityImpersonation, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Services::SERVICE_ENUMERATE_DEPENDENTS;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::*;
    use crate::update::{Order, parse};

    #[test]
    fn la_linea_de_ordenes_lleva_la_ruta_entre_comillas() {
        let exe = Path::new(r"C:\Program Files\LightKilla\lightkilla-servicio.exe");
        let lines = SERVICES.map(|entry| (entry.name, command_line(exe, entry.order)));
        let expected = [
            (
                "LightKillaRam",
                r#""C:\Program Files\LightKilla\lightkilla-servicio.exe" ram"#,
            ),
            (
                "LightKillaActualizar",
                r#""C:\Program Files\LightKilla\lightkilla-servicio.exe" actualizar"#,
            ),
        ];
        assert_eq!(lines, expected.map(|(name, line)| (name, line.to_string())));
        // También si no lleva espacios.
        let line = command_line(Path::new(r"C:\lightkilla-servicio.exe"), "ram");
        assert_eq!(line, r#""C:\lightkilla-servicio.exe" ram"#);
    }

    /// Todo lo que puede hacer quien ejecuta la prueba con lo que tenga esos permisos, o `None` si es
    /// un administrador.
    fn allowed(permissions: &Permissions) -> Option<u32> {
        // Pide «todo lo que se pueda», de `winnt.h`.
        const MAXIMUM_ALLOWED: u32 = 0x200_0000;
        let (mut token, mut client) = (null_mut(), null_mut());
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = size_of_val(&elevation) as u32;
        // Traduce los permisos genéricos, que aquí no se usan.
        let mapping = GENERIC_MAPPING::default();
        let mut privileges = PRIVILEGE_SET::default();
        let mut privileges_size = size_of_val(&privileges) as u32;
        let (mut granted, mut any) = (0, 0);
        // SAFETY: se dan los tamaños de lo que se rellena, y todo sigue vivo hasta el final.
        unsafe {
            let access = TOKEN_QUERY | TOKEN_DUPLICATE;
            assert_ne!(OpenProcessToken(GetCurrentProcess(), access, &mut token), 0);
            let data = (&raw mut elevation).cast();
            let read = GetTokenInformation(token, TokenElevation, data, size, &mut size);
            assert_ne!(read, 0);
            assert_ne!(DuplicateToken(token, SecurityImpersonation, &mut client), 0);
            let checked = AccessCheck(
                permissions.0,
                client,
                MAXIMUM_ALLOWED,
                &mapping,
                &mut privileges,
                &mut privileges_size,
                &mut granted,
                &mut any,
            );
            assert_ne!(checked, 0, "{}", io::Error::last_os_error());
            CloseHandle(client);
            CloseHandle(token);
        }
        (elevation.TokenIsElevated == 0).then_some(granted)
    }

    /// Quien no es administrador puede hacer eso y nada más. `AccessCheck` pide también el dueño y el
    /// grupo.
    fn assert_allowed(owner: &str, permissions: &str, expected: u32) {
        let permissions = format!("O:{owner}G:{owner}{permissions}");
        let Some(allowed) = allowed(&Permissions::new(&permissions).unwrap()) else {
            println!("Se salta lo que puede hacer un usuario: la prueba corre como administrador.");
            return;
        };
        assert_eq!(allowed, expected, "{allowed:#x} en vez de {expected:#x}");
    }

    #[test]
    fn permisos_de_los_servicios() {
        // Consultarlo e iniciarlo. Ni pararlo, ni borrarlo, ni cambiar su configuración, sus permisos
        // o su dueño.
        let expected = ServiceAccess::QUERY_CONFIG
            | ServiceAccess::QUERY_STATUS
            | ServiceAccess::START
            | ServiceAccess::INTERROGATE
            | ServiceAccess::USER_DEFINED_CONTROL
            | ServiceAccess::READ_CONTROL;
        // Windows pone el sistema como dueño de todos.
        let expected = expected.bits() | SERVICE_ENUMERATE_DEPENDENTS;
        assert_allowed("SY", PERMISSIONS, expected);
    }

    #[test]
    fn permisos_de_la_tarea() {
        // Verla: `FILE_GENERIC_READ`, de `winnt.h`. Ni cambiarla, ni iniciarla, ni borrarla, ni darse
        // más permisos.
        let expected = 0x12_0089;
        assert_allowed("SY", TASK_PERMISSIONS, expected);
        // Tampoco si la hubiera creado antes: aquí el dueño es un grupo suyo.
        assert_allowed("BU", TASK_PERMISSIONS, expected);
    }

    #[test]
    fn windows_acepta_la_tarea() {
        let without = without_network();
        for xml in [TASK_XML, &without] {
            assert_eq!(give_task(xml, TASK_VALIDATE_ONLY), Ok(()));
        }
        for (trigger, left) in [("Time", 2), ("Boot", 2), ("Event", 0)] {
            let trigger = format!("{trigger}Trigger>");
            assert_eq!(TASK_XML.matches(&trigger).count(), 2, "{trigger}");
            assert_eq!(without.matches(&trigger).count(), left, "{trigger}");
        }
        let wrong = TASK_XML.replace("PT5M", "5 minutos");
        assert!(give_task(&wrong, TASK_VALIDATE_ONLY).is_err());
    }

    /// Validar la tarea tampoco mira a qué está pendiente: aquí se le pregunta al visor de eventos.
    #[test]
    fn windows_entiende_el_aviso_de_la_red() {
        let query = TASK_XML.split_once("<Subscription>").unwrap().1;
        let query = query.split_once("</Subscription>").unwrap().0;
        let query = query.replace("&lt;", "<").replace("&gt;", ">");
        let folder = Folder::new("aviso-red");
        let file = folder.0.join("consulta.xml");
        let ask = |query: &str| {
            fs::write(&file, query).unwrap();
            let mut ask = Command::new("wevtutil.exe");
            ask.arg("qe").arg(&file).args(["/sq:true", "/c:1"]);
            ask.output().unwrap().status.code().unwrap()
        };
        match ask(&query) {
            0 => assert_eq!(ask(&query.replace("=10000", "==")), 15001),
            // A este PC le falta ese registro, y sin él Windows no mira cómo está escrita.
            answer => assert_eq!(answer, 15007),
        }
    }

    /// Validar la tarea no mira su nombre. Buscarla, sí.
    #[test]
    fn windows_acepta_el_nombre_de_la_tarea() {
        let find = |name: &str| {
            // SAFETY: el nombre sigue vivo mientras dura la llamada.
            let found = unsafe { tasks().unwrap().GetTask(&BSTR::from(name)) };
            found.map_or_else(|error| error.code().0 as u32, |_| 0)
        };
        let found = find(TASK);
        assert!([0, NO_TASK].contains(&found), "{found:#x}");
        let invalid_name = 0x8007_007b;
        assert_eq!(find("LightKilla: actualizaciones"), invalid_name);
    }

    #[test]
    fn la_tarea_pide_al_servicio_la_orden_programada() {
        let orders = ["programada"].map(String::from);
        assert_eq!(parse(&orders), Some(Order::Scheduled));
        let start = format!("start {UPDATE_SERVICE} {}", orders[0]);
        for (tag, value) in [
            ("Command", r"%SystemRoot%\System32\sc.exe"),
            ("Arguments", &start),
            // El sistema: no hace falta que nadie inicie sesión.
            ("UserId", "S-1-5-18"),
            ("Interval", "PT5M"),
            // Al encender el PC: si se apagó a mitad de una actualización, el servicio lo arregla.
            ("Delay", "PT2M"),
            ("RandomDelay", "PT1M"),
            // Con el Inicio rápido, encender el PC no cuenta como arrancar: se nota en la red.
            ("Delay", "PT30S"),
            ("StartWhenAvailable", "true"),
            ("RunOnlyIfNetworkAvailable", "true"),
            ("DisallowStartIfOnBatteries", "false"),
            ("StopIfGoingOnBatteries", "false"),
        ] {
            let line = format!("<{tag}>{value}</{tag}>");
            assert_eq!(TASK_XML.matches(&line).count(), 1, "{line}");
        }
    }

    /// Para siempre, en el reloj de las pruebas.
    const ALWAYS: Duration = Duration::MAX;

    /// Un Windows de mentira. Su reloj solo avanza cuando se espera.
    #[derive(Default)]
    struct Fake {
        /// Lo que falla: qué se pide, con qué código contesta y hasta cuándo.
        failures: Vec<(&'static str, u32, Duration)>,
        /// Los servicios que siguen ahí después de borrarlos, y hasta cuándo.
        lingering: Vec<(&'static str, Duration)>,
        clock: Cell<Duration>,
        /// Lo que se le ha pedido, en orden y sin lo que se repite seguido.
        asked: RefCell<Vec<String>>,
    }

    impl Fake {
        fn failing(failures: &[(&'static str, u32, Duration)]) -> Self {
            Self {
                failures: failures.into(),
                ..Self::default()
            }
        }

        fn answer(&self, what: String) -> Result<(), u32> {
            let now = self.clock.get();
            let mut failures = self.failures.iter();
            let failure = failures.find(|(name, _, until)| *name == what && now < *until);
            let mut asked = self.asked.borrow_mut();
            if asked.last() != Some(&what) {
                asked.push(what);
            }
            failure.map_or(Ok(()), |&(_, code, _)| Err(code))
        }
    }

    impl Outside for Fake {
        fn set_service(&self, entry: &Entry, exe: &Path) -> Result<(), u32> {
            assert!(exe.ends_with(SERVICE_EXE));
            self.answer(format!("poner {}", entry.name))
        }

        fn delete_service(&self, name: &str) -> Result<(), u32> {
            self.answer(format!("quitar {name}"))
        }

        fn has_service(&self, name: &str) -> bool {
            let now = self.clock.get();
            let mut lingering = self.lingering.iter();
            lingering.any(|&(service, until)| service == name && now < until)
        }

        fn create_task(&self, xml: &str) -> Result<(), u32> {
            let what = match xml.contains("EventTrigger") {
                true => "poner la tarea",
                false => WITHOUT_NETWORK,
            };
            self.answer(what.into())
        }

        fn delete_task(&self) -> Result<(), u32> {
            self.answer("quitar la tarea".into())
        }

        fn elapsed(&self) -> Duration {
            self.clock.get()
        }

        fn wait(&self, d: Duration) {
            assert!(!d.is_zero());
            self.clock.set(self.clock.get() + d);
        }
    }

    const NOTHING: [&str; 0] = [];
    const WITHOUT_NETWORK: &str = "poner la tarea sin el aviso de la red";
    const SET: [&str; 4] = [
        "poner LightKillaRam",
        "poner LightKillaActualizar",
        "quitar la tarea",
        "poner la tarea",
    ];
    const CLEARED: [&str; 3] = [
        "quitar la tarea",
        "quitar LightKillaRam",
        "quitar LightKillaActualizar",
    ];

    /// Todo lo que cuenta tiene que poder leerlo el instalador.
    fn ascii(problems: Vec<String>) -> Vec<String> {
        assert!(problems.iter().all(|text| text.is_ascii()), "{problems:?}");
        problems
    }

    /// Una carpeta del programa y lo que cuenta `registrar` en ella.
    fn set_up_in(folder: &Folder, fake: &Fake) -> Vec<String> {
        ascii(set_up(fake, &folder.0.join(SERVICE_EXE)))
    }

    #[test]
    fn registrar_deja_los_servicios_la_tarea_y_la_carpeta() {
        let folder = Folder::new("registrar");
        let fake = Fake::default();
        // Dos veces: lo que ya está se cambia.
        for _ in 0..2 {
            assert_eq!(set_up_in(&folder, &fake), NOTHING);
            assert_eq!(fake.asked.take(), SET);
            let downloads = folder.0.join(FOLDER);
            assert_eq!(fs::read_dir(downloads).unwrap().count(), 0);
        }
        assert_eq!(fake.elapsed(), Duration::ZERO);
    }

    #[test]
    fn registrar_sigue_con_lo_demas_y_cuenta_todo_lo_que_falla() {
        let folder = Folder::new("registrar-fallos");
        // La carpeta no se puede crear: hay un archivo con su nombre.
        fs::write(folder.0.join(FOLDER), "").unwrap();
        let fake = Fake::failing(&[
            ("poner LightKillaRam", ERROR_ACCESS_DENIED, ALWAYS),
            ("poner la tarea", DENIED, ALWAYS),
            (WITHOUT_NETWORK, DENIED, ALWAYS),
        ]);
        let expected = [
            "No se ha podido crear la carpeta actualizaciones (error 183).",
            "No se ha podido registrar el servicio LightKillaRam (error 5).",
            "No se ha podido registrar la tarea programada (error 0x80070005).",
        ];
        assert_eq!(set_up_in(&folder, &fake), expected);
        assert_eq!(
            fake.asked.take(),
            [&SET[..], &[SET[2], WITHOUT_NETWORK]].concat()
        );
        assert_eq!(fake.elapsed(), Duration::ZERO);
    }

    /// Ya se ha quitado la de antes: sin ninguna, el PC no volvería a actualizarse solo.
    #[test]
    fn registrar_insiste_con_la_tarea_pero_no_para_siempre() {
        let folder = Folder::new("registrar-insiste");
        let failing = |until| {
            Fake::failing(&[
                ("poner la tarea", 0x8007_00b7, until),
                (WITHOUT_NETWORK, 0x8007_00b7, until),
            ])
        };
        let fake = failing(Duration::from_secs(1));
        assert_eq!(set_up_in(&folder, &fake), NOTHING);
        let asked = fake.asked.take();
        // También se quita otra vez: alguien puede haber creado una mientras tanto.
        assert_eq!(asked[asked.len() - 2..], SET[2..]);
        assert!(asked.len() > SET.len() + 2, "{asked:?}");

        let fake = failing(ALWAYS);
        let expected = ["No se ha podido registrar la tarea programada (error 0x800700b7)."];
        assert_eq!(set_up_in(&folder, &fake), expected);
        assert!(fake.elapsed() < LIMIT + 2 * POLL, "{:?}", fake.elapsed());
    }

    /// Windows puede no admitirla si le falta el registro de donde sale ese aviso. Si por eso no se instalara, se quedaría para
    /// siempre en la versión de antes.
    #[test]
    fn si_no_puede_estar_pendiente_de_la_red_la_tarea_va_sin_eso() {
        let folder = Folder::new("registrar-sin-red");
        let fake = Fake::failing(&[("poner la tarea", 0x8007_3a9f, ALWAYS)]);
        assert_eq!(set_up_in(&folder, &fake), NOTHING);
        assert_eq!(
            fake.asked.take(),
            [&SET[..], &[SET[2], WITHOUT_NETWORK]].concat()
        );
        assert_eq!(fake.elapsed(), Duration::ZERO);
    }

    /// Los permisos de la tarea solo valen si la crea LightKilla.
    #[test]
    fn registrar_no_aprovecha_una_tarea_que_ya_estaba() {
        let folder = Folder::new("registrar-tarea");
        let fake = Fake::failing(&[("quitar la tarea", NO_TASK, ALWAYS)]);
        assert_eq!(set_up_in(&folder, &fake), NOTHING);
        assert_eq!(fake.asked.take(), SET);
        // Si no se puede quitar, no se deja como si fuera la suya.
        let fake = Fake::failing(&[("quitar la tarea", 0x8007_0005, ALWAYS)]);
        let expected = ["No se ha podido registrar la tarea programada (error 0x80070005)."];
        assert_eq!(set_up_in(&folder, &fake), expected);
        assert_eq!(fake.asked.take(), SET[..3]);
    }

    #[test]
    fn registrar_espera_al_servicio_que_se_esta_borrando() {
        let folder = Folder::new("registrar-borrando");
        let until = Duration::from_secs(20);
        let fake = Fake::failing(&[
            (
                "poner LightKillaRam",
                ERROR_SERVICE_MARKED_FOR_DELETE,
                until,
            ),
            (
                "poner LightKillaActualizar",
                ERROR_SERVICE_MARKED_FOR_DELETE,
                until,
            ),
        ]);
        assert_eq!(set_up_in(&folder, &fake), NOTHING);
        assert_eq!(fake.asked.take(), SET);
        assert!(fake.elapsed() >= until);
    }

    #[test]
    fn si_no_se_acaba_de_borrar_pide_reiniciar() {
        let folder = Folder::new("registrar-reiniciar");
        let fake = Fake::failing(&[(
            "poner LightKillaRam",
            ERROR_SERVICE_MARKED_FOR_DELETE,
            ALWAYS,
        )]);
        let expected = [
            "El servicio LightKillaRam de antes sigue a medio borrar. Reinicia el PC y \
                         vuelve a instalar LightKilla.",
        ];
        assert_eq!(set_up_in(&folder, &fake), expected);
        assert_eq!(fake.asked.take(), SET);
        // No más: el actualizador espera 5 minutos al instalador.
        assert!(fake.elapsed() < LIMIT + 2 * POLL, "{:?}", fake.elapsed());
        assert!(fake.elapsed() >= LIMIT);
    }

    #[test]
    fn registrar_olvida_como_acabo_la_ultima_actualizacion_y_nada_mas() {
        let folder = Folder::new("registrar-estado");
        let downloads = folder.0.join(FOLDER);
        for installed in [Some("0.3.0".into()), None] {
            let before = UpdateStatus {
                last_check: Some(1_766_400_000),
                latest: Some("0.3.0".into()),
                error: Some("Sin red.".into()),
                installed,
                // Con esto recupera el servicio una app que se quedara a medio copiar.
                attempts: Attempts {
                    version: "0.3.0".into(),
                    count: 1,
                    app: Some("0".repeat(64)),
                    ..Attempts::default()
                },
            };
            write_status(&downloads, &before).unwrap();
            assert_eq!(set_up_in(&folder, &Fake::default()), NOTHING);
            let after = UpdateStatus {
                error: None,
                installed: None,
                ..before
            };
            assert_eq!(read_status(&downloads), after);
        }
    }

    #[test]
    fn si_no_se_puede_cambiar_el_estado_registra_igual() {
        let folder = Folder::new("registrar-estado-fijo");
        let downloads = folder.0.join(FOLDER);
        let status = UpdateStatus {
            installed: Some("0.3.0".into()),
            ..UpdateStatus::default()
        };
        write_status(&downloads, &status).unwrap();
        let path = downloads.join("estado.json");
        let set_readonly = |readonly| {
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(readonly);
            fs::set_permissions(&path, permissions).unwrap();
        };
        set_readonly(true);
        let fake = Fake::default();
        assert_eq!(set_up_in(&folder, &fake), NOTHING);
        assert_eq!(fake.asked.take(), SET);
        assert_eq!(read_status(&downloads), status);
        set_readonly(false);
    }

    fn cleared_by(fake: &Fake) -> Vec<String> {
        ascii(clear(fake))
    }

    /// Primero la tarea, que podría volver a iniciar un servicio.
    #[test]
    fn retirar_quita_la_tarea_y_los_servicios() {
        let fake = Fake::default();
        assert_eq!(cleared_by(&fake), NOTHING);
        assert_eq!(fake.asked.take(), CLEARED);
        assert_eq!(fake.elapsed(), Duration::ZERO);
    }

    /// Si falta este programa, el desinstalador los quita por su cuenta: tiene los nombres escritos. Y el
    /// instalador abierto a mano y el servicio se buscan uno a otro en la misma carpeta.
    #[test]
    fn el_instalador_sabe_los_mismos_nombres() {
        let hooks = include_str!("../../../src-tauri/installer.nsh");
        let names = [
            ("SERVICE_EXE", SERVICE_EXE),
            ("TASK", TASK),
            ("RAM_SERVICE", RAM_SERVICE),
            ("UPDATE_SERVICE", UPDATE_SERVICE),
            ("UPDATES", FOLDER),
            // El servicio solo mira los `.exe`.
            ("TURN", "instalando.exe"),
        ];
        let orders = [
            "schtasks.exe\" /delete /f /tn \"${TASK}\"'",
            "sc.exe\" delete ${RAM_SERVICE}'",
            "sc.exe\" delete ${UPDATE_SERVICE}'",
        ];
        let names = names.map(|(name, value)| format!("!define {name} \"{value}\"\n"));
        for line in names.into_iter().chain(orders.map(String::from)) {
            assert_eq!(hooks.matches(&line).count(), 1, "{line}");
        }
    }

    #[test]
    fn retirar_no_falla_por_lo_que_ya_no_esta() {
        let fake = Fake::failing(&[
            ("quitar la tarea", NO_TASK, ALWAYS),
            ("quitar LightKillaRam", ERROR_SERVICE_DOES_NOT_EXIST, ALWAYS),
            (
                "quitar LightKillaActualizar",
                ERROR_SERVICE_MARKED_FOR_DELETE,
                ALWAYS,
            ),
        ]);
        assert_eq!(cleared_by(&fake), NOTHING);
        assert_eq!(fake.asked.take(), CLEARED);
    }

    #[test]
    fn retirar_sigue_con_lo_demas_y_cuenta_todo_lo_que_falla() {
        let mut fake = Fake::failing(&[
            ("quitar la tarea", 0x8007_0005, ALWAYS),
            ("quitar LightKillaRam", ERROR_ACCESS_DENIED, ALWAYS),
        ]);
        // El que no se ha podido borrar no se espera: no se va a ir.
        fake.lingering = vec![("LightKillaRam", ALWAYS)];
        let expected = [
            "No se ha podido quitar la tarea programada (error 0x80070005).",
            "No se ha podido quitar el servicio LightKillaRam (error 5).",
        ];
        assert_eq!(cleared_by(&fake), expected);
        assert_eq!(fake.asked.take(), CLEARED);
        assert_eq!(fake.elapsed(), Duration::ZERO);
    }

    #[test]
    fn retirar_espera_a_que_los_servicios_se_cierren() {
        let until = Duration::from_secs(20);
        let fake = Fake {
            lingering: vec![("LightKillaRam", POLL), ("LightKillaActualizar", until)],
            ..Fake::default()
        };
        assert_eq!(cleared_by(&fake), NOTHING);
        assert!(fake.elapsed() >= until);
        assert!(fake.elapsed() < until + 2 * POLL, "{:?}", fake.elapsed());
    }

    #[test]
    fn retirar_no_espera_para_siempre() {
        let fake = Fake {
            lingering: vec![("LightKillaActualizar", ALWAYS)],
            ..Fake::default()
        };
        let expected = [
            "El servicio LightKillaActualizar sigue en uso. Windows lo borra cuando \
                         acabe o al reiniciar el PC.",
        ];
        assert_eq!(cleared_by(&fake), expected);
        assert!(fake.elapsed() >= LIMIT);
        assert!(fake.elapsed() < LIMIT + 2 * POLL, "{:?}", fake.elapsed());
    }
}
