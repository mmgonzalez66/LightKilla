//! Acceso al bus de la RAM con PawnIO, el controlador firmado que lo permite.

use std::ffi::{CStr, c_char};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use lightkilla_core::ram::RamCause;
use lightkilla_core::windows::pawnio_library;
use windows_sys::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, E_FAIL, ERROR_FILE_NOT_FOUND, ERROR_NO_SUCH_DEVICE,
    ERROR_NOT_SUPPORTED, ERROR_PATH_NOT_FOUND, HANDLE, HMODULE, LocalFree, WAIT_ABANDONED,
    WAIT_OBJECT_0, WIN32_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexExW, MUTEX_MODIFY_STATE, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows_sys::core::HRESULT;

use crate::ene::{BusError, RamAddr, Smbus};

/// Módulo oficial de PawnIO para el bus de las placas AMD. Ver `THIRD-PARTY.md`.
pub static MODULE: &[u8] = include_bytes!("../assets/SmbusPIIX4.bin");

/// Cerrojo que comparten los programas que usan este bus, como FanControl.
const LOCK: &str = r"Global\Access_SMBUS.HTP.Method";
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// Acceso completo para todos, como lo crea LibreHardwareMonitor, la biblioteca de FanControl. Con
/// los permisos de serie de un servicio, los demás programas no podrían abrirlo.
const LOCK_ACCESS: &str = "D:(A;;GA;;;WD)";
/// Lo que se pide al abrirlo: esperar y soltarlo. Pedir más fallaría si lo creó otro programa que
/// no da acceso completo.
const LOCK_USE: u32 = SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE;

const IDENTITY: &CStr = c"ioctl_identity";
const SELECT_PORT: &CStr = c"ioctl_piix4_port_sel";
const TRANSFER: &CStr = c"ioctl_smbus_xfer";

/// Fabricante y aparato PCI del controlador del bus.
const AMD_SMBUS: (u64, u64) = (0x1022, 0x790B);
/// Puerto del controlador donde está la RAM.
const RAM_PORT: u64 = 0;

/// Tipo de operación del bus, con el número que usa el módulo.
#[derive(Clone, Copy)]
pub enum Protocol {
    /// Un byte suelto.
    Byte = 1,
    /// Un byte con orden.
    ByteData = 2,
    /// Dos bytes con orden; el menor va primero.
    Word = 3,
}

/// Los datos de entrada de una operación del bus.
pub fn pack(a: RamAddr, read: bool, cmd: u8, protocol: Protocol, data: u16) -> [u64; 9] {
    [
        u8::from(a).into(),
        read.into(),
        cmd.into(),
        protocol as u64,
        data.into(),
        0,
        0,
        0,
        0,
    ]
}

/// Un código de error de Windows, tal como lo devuelve PawnIO.
const fn hresult(code: WIN32_ERROR) -> HRESULT {
    (0x8007_0000 | code) as HRESULT
}

const FILE_NOT_FOUND: HRESULT = hresult(ERROR_FILE_NOT_FOUND);
const PATH_NOT_FOUND: HRESULT = hresult(ERROR_PATH_NOT_FOUND);
const NOT_SUPPORTED: HRESULT = hresult(ERROR_NOT_SUPPORTED);
/// Nadie ha contestado en esa dirección (`STATUS_NO_SUCH_DEVICE` en el módulo).
const NO_SUCH_DEVICE: HRESULT = hresult(ERROR_NO_SUCH_DEVICE);

/// Por qué no se ha podido preparar el bus.
fn cause(error: HRESULT) -> RamCause {
    match error {
        E_ACCESSDENIED => RamCause::AccessDenied,
        // El controlador no está en marcha.
        FILE_NOT_FOUND | PATH_NOT_FOUND => RamCause::DriverMissing,
        // El módulo no reconoce el bus de esta placa.
        NOT_SUPPORTED => RamCause::WrongDevice,
        _ => RamCause::Bus,
    }
}

fn check(result: HRESULT) -> Result<(), HRESULT> {
    if result < 0 { Err(result) } else { Ok(()) }
}

type Open = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type Execute = unsafe extern "system" fn(
    HANDLE,
    *const c_char,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> HRESULT;
type Close = unsafe extern "system" fn(HANDLE) -> HRESULT;

/// Las funciones de `PawnIOLib.dll`.
struct Library {
    open: Open,
    load: Load,
    execute: Execute,
    close: Close,
}

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

impl Library {
    /// `None` si no está o no es la que se espera. No se descarga: el programa acaba enseguida.
    fn load(dll: &Path) -> Option<Self> {
        let dll = wide(dll);
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        // SAFETY: la ruta es completa y acaba en cero.
        let module = unsafe { LoadLibraryExW(dll.as_ptr(), null_mut(), flags) };
        if module.is_null() {
            return None;
        }
        // SAFETY: `module` está cargada y los tipos son los de `PawnIOLib.h`.
        unsafe {
            Some(Self {
                open: std::mem::transmute::<Function, Open>(function(module, c"pawnio_open")?),
                load: std::mem::transmute::<Function, Load>(function(module, c"pawnio_load")?),
                execute: std::mem::transmute::<Function, Execute>(function(
                    module,
                    c"pawnio_execute",
                )?),
                close: std::mem::transmute::<Function, Close>(function(module, c"pawnio_close")?),
            })
        }
    }
}

type Function = unsafe extern "system" fn() -> isize;

/// # Safety
///
/// `module` debe ser una biblioteca cargada.
unsafe fn function(module: HMODULE, name: &CStr) -> Option<Function> {
    // SAFETY: lo garantiza quien llama; el nombre acaba en cero.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

/// Crea un cerrojo con esos permisos o, si ya existe, lo abre con los que tenga.
fn create_lock(name: &str, access: &str) -> Option<HANDLE> {
    let (name, access) = (wide(name), wide(access));
    let mut descriptor = null_mut();
    // SAFETY: el texto acaba en cero; `descriptor` se libera más abajo.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            access.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if converted == 0 {
        return None;
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: el nombre acaba en cero y el descriptor sigue vivo hasta después de usarlo.
    let handle = unsafe {
        let handle = CreateMutexExW(&attributes, name.as_ptr(), 0, LOCK_USE);
        LocalFree(descriptor);
        handle
    };
    (!handle.is_null()).then_some(handle)
}

/// Uso exclusivo del bus mientras exista.
struct BusLock(HANDLE);

impl BusLock {
    fn take(name: &str, wait: Duration) -> Result<Self, RamCause> {
        let handle = create_lock(name, LOCK_ACCESS).ok_or(RamCause::BusBusy)?;
        // SAFETY: `handle` es el cerrojo recién abierto.
        match unsafe { WaitForSingleObject(handle, wait.as_millis() as u32) } {
            // Abandonado: quien lo tenía se cerró sin soltarlo, y ahora es nuestro.
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            _ => {
                // SAFETY: se cierra una sola vez.
                unsafe { CloseHandle(handle) };
                Err(RamCause::BusBusy)
            }
        }
    }
}

impl Drop for BusLock {
    fn drop(&mut self) {
        // SAFETY: es nuestro, de este mismo hilo (no es `Send`), y se cierra una sola vez.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// El bus de la RAM, para este programa solo mientras exista.
pub struct PawnBus {
    library: Library,
    handle: HANDLE,
    previous_port: u64,
    // Se suelta lo último, después de `drop`.
    _lock: BusLock,
}

/// Prepara el bus. Hace falta permiso de administrador.
pub fn open() -> Result<PawnBus, RamCause> {
    let dll = pawnio_library().ok_or(RamCause::DriverMissing)?;
    let library = Library::load(&dll).ok_or(RamCause::DriverMissing)?;
    PawnBus::start(library, BusLock::take(LOCK, LOCK_WAIT)?)
}

impl PawnBus {
    fn start(library: Library, lock: BusLock) -> Result<Self, RamCause> {
        let mut handle = null_mut();
        // SAFETY: `handle` es válido para escribir en él.
        check(unsafe { (library.open)(&mut handle) }).map_err(cause)?;
        let mut bus = Self {
            library,
            handle,
            previous_port: RAM_PORT,
            _lock: lock,
        };
        // SAFETY: `handle` está abierto y el tamaño es el del módulo.
        check(unsafe { (bus.library.load)(bus.handle, MODULE.as_ptr(), MODULE.len()) })
            .map_err(cause)?;
        let [_, _, ids] = bus.execute(IDENTITY, &[]).map_err(cause)?;
        if (ids & 0xFFFF, ids >> 16 & 0xFFFF) != AMD_SMBUS {
            return Err(RamCause::WrongDevice);
        }
        [bus.previous_port] = bus.execute(SELECT_PORT, &[RAM_PORT]).map_err(cause)?;
        Ok(bus)
    }

    /// Llama a una función del módulo, que debe devolver `N` datos.
    fn execute<const N: usize>(&self, name: &CStr, input: &[u64]) -> Result<[u64; N], HRESULT> {
        let mut output = [0; N];
        let mut written = 0;
        // SAFETY: `handle` está abierto, el nombre acaba en cero y los tamaños son los reales.
        check(unsafe {
            (self.library.execute)(
                self.handle,
                name.as_ptr(),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                N,
                &mut written,
            )
        })?;
        if written == N {
            Ok(output)
        } else {
            Err(E_FAIL)
        }
    }

    /// El byte leído; al escribir no significa nada.
    fn transfer(&self, input: [u64; 9]) -> Result<u8, BusError> {
        match self.execute::<5>(TRANSFER, &input) {
            Ok([data, ..]) => Ok(data as u8),
            Err(NO_SUCH_DEVICE) => Err(BusError::NoAnswer),
            Err(_) => Err(BusError::Failed),
        }
    }
}

impl Drop for PawnBus {
    fn drop(&mut self) {
        // Al terminar no hay a quién contar un fallo.
        if self.previous_port != RAM_PORT {
            let _ = self.execute::<1>(SELECT_PORT, &[self.previous_port]);
        }
        // SAFETY: `handle` está abierto y se cierra una sola vez.
        let _ = unsafe { (self.library.close)(self.handle) };
    }
}

impl Smbus for PawnBus {
    fn read_byte(&mut self, a: RamAddr) -> Result<u8, BusError> {
        self.transfer(pack(a, true, 0, Protocol::Byte, 0))
    }

    fn read_data(&mut self, a: RamAddr, cmd: u8) -> Result<u8, BusError> {
        self.transfer(pack(a, true, cmd, Protocol::ByteData, 0))
    }

    fn write_data(&mut self, a: RamAddr, cmd: u8, v: u8) -> Result<(), BusError> {
        self.transfer(pack(a, false, cmd, Protocol::ByteData, v.into()))
            .map(drop)
    }

    fn write_word(&mut self, a: RamAddr, cmd: u8, v: u16) -> Result<(), BusError> {
        self.transfer(pack(a, false, cmd, Protocol::Word, v))
            .map(drop)
    }

    fn settle(&mut self, d: Duration) {
        thread::sleep(d);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ptr::dangling_mut;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_READ_CONTROL};

    use super::*;

    /// PawnIO simulado: estas pruebas no cargan `PawnIOLib.dll` ni abren el controlador.
    struct Fake {
        calls: Vec<(String, Vec<u64>)>,
        open: HRESULT,
        load: HRESULT,
        ids: u64,
        port: u64,
        transfer: Result<u64, HRESULT>,
        /// Datos de menos en cada respuesta.
        missing: usize,
    }

    thread_local! {
        static FAKE: RefCell<Fake> = const {
            RefCell::new(Fake {
                calls: Vec::new(),
                open: 0,
                load: 0,
                ids: 0x7E27_1462_790B_1022,
                port: 0,
                transfer: Ok(0),
                missing: 0,
            })
        };
    }

    fn fake<T>(f: impl FnOnce(&mut Fake) -> T) -> T {
        FAKE.with_borrow_mut(f)
    }

    fn called(name: &str, input: &[u64]) {
        fake(|f| f.calls.push((name.into(), input.to_vec())));
    }

    unsafe extern "system" fn open(handle: *mut HANDLE) -> HRESULT {
        called("open", &[]);
        // SAFETY: lo llama `PawnBus::start` con un puntero válido.
        unsafe { *handle = dangling_mut() };
        fake(|f| f.open)
    }

    unsafe extern "system" fn load(_: HANDLE, module: *const u8, len: usize) -> HRESULT {
        assert_eq!((module, len), (MODULE.as_ptr(), MODULE.len()));
        called("load", &[]);
        fake(|f| f.load)
    }

    unsafe extern "system" fn execute(
        _: HANDLE,
        name: *const c_char,
        input: *const u64,
        input_len: usize,
        output: *mut u64,
        output_len: usize,
        written: *mut usize,
    ) -> HRESULT {
        // SAFETY: los punteros y tamaños vienen de `PawnBus::execute`.
        let (name, input, output) = unsafe {
            (
                CStr::from_ptr(name).to_str().unwrap(),
                std::slice::from_raw_parts(input, input_len),
                std::slice::from_raw_parts_mut(output, output_len),
            )
        };
        called(name, input);
        match name {
            "ioctl_identity" => output.copy_from_slice(&[0, 0xB00, fake(|f| f.ids)]),
            "ioctl_piix4_port_sel" => {
                assert_eq!((input.len(), output.len()), (1, 1));
                output[0] = fake(|f| std::mem::replace(&mut f.port, input[0]));
            }
            "ioctl_smbus_xfer" => {
                assert_eq!((input.len(), output.len()), (9, 5));
                match fake(|f| f.transfer) {
                    Ok(value) => output[0] = value,
                    Err(error) => return error,
                }
            }
            _ => panic!("{name}"),
        }
        // SAFETY: igual que arriba.
        unsafe { *written = output_len - fake(|f| f.missing) };
        0
    }

    unsafe extern "system" fn close(_: HANDLE) -> HRESULT {
        called("close", &[]);
        0
    }

    fn lock_name(test: &str) -> String {
        format!(r"Local\LightKilla-{test}-{}", std::process::id())
    }

    fn start(test: &str) -> Result<PawnBus, RamCause> {
        let library = Library {
            open,
            load,
            execute,
            close,
        };
        PawnBus::start(library, BusLock::take(&lock_name(test), Duration::ZERO)?)
    }

    fn calls() -> Vec<String> {
        fake(|f| f.calls.iter().map(|c| c.0.clone()).collect())
    }

    #[test]
    fn prepara_el_bus_y_repone_el_puerto() {
        fake(|f| f.port = 2);
        let bus = start("puerto").unwrap();
        assert_eq!(fake(|f| f.port), 0);
        drop(bus);
        assert_eq!(fake(|f| f.port), 2);
        assert_eq!(
            calls(),
            [
                "open",
                "load",
                "ioctl_identity",
                "ioctl_piix4_port_sel",
                "ioctl_piix4_port_sel",
                "close"
            ]
        );
    }

    #[test]
    fn otro_controlador_no_se_usa() {
        for ids in [0, 0x790B_1002, 0x43C6_1022, 0x790B_1022_0000_0000] {
            fake(|f| f.ids = ids);
            assert_eq!(start("identidad").err(), Some(RamCause::WrongDevice));
        }
        assert!(!calls().iter().any(|c| c == "ioctl_piix4_port_sel"));
        assert_eq!(calls().iter().filter(|c| *c == "close").count(), 4);
    }

    #[test]
    fn fallos_al_abrir() {
        for (error, expected) in [
            (E_ACCESSDENIED, RamCause::AccessDenied),
            (0x8007_0002_u32 as HRESULT, RamCause::DriverMissing),
            (0x8007_0003_u32 as HRESULT, RamCause::DriverMissing),
            (E_FAIL, RamCause::Bus),
        ] {
            fake(|f| f.open = error);
            assert_eq!(start("abrir").err(), Some(expected));
        }
        assert_eq!(calls(), ["open"; 4]);
        fake(|f| (f.open, f.load) = (0, 0x8007_0032_u32 as HRESULT));
        assert_eq!(start("cargar").err(), Some(RamCause::WrongDevice));
        assert_eq!(calls()[4..], ["open", "load", "close"]);
    }

    #[test]
    fn operaciones_del_bus() {
        let mut bus = start("operaciones").unwrap();
        fake(|f| (f.transfer, f.calls) = (Ok(0xAB12), vec![]));
        let a = RamAddr::try_from(0x71).unwrap();
        assert_eq!(bus.read_byte(a), Ok(0x12));
        assert_eq!(bus.read_data(a, 0x81), Ok(0x12));
        assert_eq!(bus.write_data(a, 0x01, 0xAA), Ok(()));
        assert_eq!(bus.write_word(a, 0x00, 0x2180), Ok(()));
        let inputs: Vec<Vec<u64>> = fake(|f| f.calls.iter().map(|c| c.1.clone()).collect());
        assert_eq!(
            inputs,
            [
                [0x71, 1, 0x00, 1, 0, 0, 0, 0, 0],
                [0x71, 1, 0x81, 2, 0, 0, 0, 0, 0],
                [0x71, 0, 0x01, 2, 0xAA, 0, 0, 0, 0],
                [0x71, 0, 0x00, 3, 0x2180, 0, 0, 0, 0],
            ]
        );
    }

    #[test]
    fn solo_un_aparato_que_no_contesta_es_un_hueco() {
        let mut bus = start("hueco").unwrap();
        let a = RamAddr::try_from(0x71).unwrap();
        for (error, expected) in [
            // 433, lo que da Windows para `STATUS_NO_SUCH_DEVICE`.
            (0x8007_01B1_u32, BusError::NoAnswer),
            // Tiempo agotado, colisión, ocupado y sin permiso.
            (0x8007_0079, BusError::Failed),
            (0x8007_045D, BusError::Failed),
            (0x8007_00AA, BusError::Failed),
            (0x8007_0005, BusError::Failed),
        ] {
            fake(|f| f.transfer = Err(error as HRESULT));
            assert_eq!(bus.read_byte(a), Err(expected), "{error:#x}");
        }
        fake(|f| (f.transfer, f.missing) = (Ok(1), 1));
        assert_eq!(bus.read_byte(a), Err(BusError::Failed), "respuesta corta");
    }

    /// Lo que le pasa a otro que quiera usar el cerrojo.
    fn try_elsewhere(name: &str) -> Option<RamCause> {
        let name = name.to_string();
        let attempt = move || BusLock::take(&name, Duration::ZERO).err();
        thread::spawn(attempt).join().unwrap()
    }

    #[test]
    fn el_cerrojo_es_de_uno_en_uno() {
        let name = lock_name("cerrojo");
        let held = BusLock::take(&name, Duration::ZERO).ok();
        assert_eq!(try_elsewhere(&name), Some(RamCause::BusBusy));
        drop(held);
        assert_eq!(try_elsewhere(&name), None);
    }

    /// Los permisos de un cerrojo que existe, como los escribe Windows.
    fn access(name: &str) -> String {
        let name = wide(name);
        let (mut descriptor, mut text) = (null_mut(), null_mut());
        // SAFETY: el nombre y el texto acaban en cero, los datos que no se piden pueden ser nulos y
        // todo se libera una sola vez.
        unsafe {
            let handle = OpenMutexW(SYNCHRONIZATION_READ_CONTROL, 0, name.as_ptr());
            assert!(!handle.is_null());
            let status = GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            );
            assert_eq!(status, ERROR_SUCCESS);
            let converted = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                null_mut(),
            );
            assert_ne!(converted, 0);
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let access = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            LocalFree(descriptor);
            CloseHandle(handle);
            access
        }
    }

    #[test]
    fn otro_programa_puede_abrirlo() {
        let name = lock_name("permisos");
        let lock = BusLock::take(&name, Duration::ZERO);
        assert!(lock.is_ok());
        // `WD` es «Todos»; `0x1f0001`, el acceso completo a un cerrojo.
        assert_eq!(access(&name), "D:(A;;0x1f0001;;;WD)");
    }

    #[test]
    fn el_cerrojo_de_otro_programa_se_usa_como_esta() {
        // Solo deja lo justo para usarlo: esperar y soltarlo.
        const THEIRS: &str = "D:(A;;0x100001;;;WD)";
        let name = lock_name("ajeno");
        let theirs = create_lock(&name, THEIRS).unwrap();
        let ours = BusLock::take(&name, Duration::ZERO);
        assert_eq!(ours.as_ref().err(), None);
        assert_eq!(access(&name), THEIRS);
        assert_eq!(try_elsewhere(&name), Some(RamCause::BusBusy));
        // Sigue existiendo, así que solo queda libre si se ha soltado bien.
        drop(ours);
        assert_eq!(try_elsewhere(&name), None);
        // SAFETY: es el que se ha creado arriba y se cierra una sola vez.
        unsafe { CloseHandle(theirs) };
    }

    #[test]
    fn un_cerrojo_abandonado_vale() {
        let name = lock_name("abandonado");
        let abandon = name.clone();
        // Un programa que se cierra sin soltarlo.
        thread::spawn(move || std::mem::forget(BusLock::take(&abandon, Duration::ZERO)))
            .join()
            .unwrap();
        assert!(BusLock::take(&name, Duration::ZERO).is_ok());
    }

    #[test]
    fn sin_la_biblioteca_no_hay_controlador() {
        assert!(Library::load(Path::new(r"C:\no existe\PawnIOLib.dll")).is_none());
        // Existe, pero no es PawnIO.
        assert!(Library::load(Path::new(r"C:\Windows\System32\version.dll")).is_none());
    }
}
