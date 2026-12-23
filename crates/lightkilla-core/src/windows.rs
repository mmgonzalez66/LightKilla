//! Lo que hay que preguntarle a Windows: placa, bus de la RAM, juegos abiertos, avisos de
//! conexión y carpeta de programas.

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_GETIDLIST_FILTER_ENUMERATOR,
    CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW,
    CM_Get_Device_Interface_PropertyW, CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification, CM_Unregister_Notification,
    CONFIGRET, CR_BUFFER_SMALL, CR_SUCCESS, HCMNOTIFICATION,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    DEVPKEY_DeviceInterface_HID_ProductId, DEVPKEY_DeviceInterface_HID_UsagePage,
    DEVPKEY_DeviceInterface_HID_VendorId, GUID_DEVINTERFACE_HID,
};
use windows_sys::Win32::Devices::Properties::DEVPROP_TYPE_UINT16;
use windows_sys::Win32::Foundation::{
    CloseHandle, DEVPROPKEY, ERROR_NO_MORE_FILES, ERROR_SUCCESS, GetLastError, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};

use crate::detect::HidEntry;

/// Ejecutable en minúsculas y nombre del juego. Con ellos abiertos no se toca la RAM.
const GAMES: [(&str, &str); 11] = [
    ("valorant.exe", "VALORANT"),
    ("valorant-win64-shipping.exe", "VALORANT"),
    ("league of legends.exe", "League of Legends"),
    ("leagueclient.exe", "League of Legends"),
    ("leagueclientux.exe", "League of Legends"),
    ("tftclient.exe", "Teamfight Tactics"),
    ("tftclient-win64-shipping.exe", "Teamfight Tactics"),
    ("lion.exe", "2XKO"),
    ("cs2.exe", "CS2"),
    ("faceit.exe", "FACEIT"),
    ("faceitclient.exe", "FACEIT"),
];
/// Controlador SMBus de las placas AMD.
const AMD_SMBUS: &str = r"PCI\VEN_1022&DEV_790B";

/// En UTF-16 y acabado en cero, como lo piden las funciones de Windows.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// El texto hasta el primer cero.
pub(crate) fn from_wide(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|&c| c == 0).next().unwrap_or_default())
}

fn bios_value(name: &str) -> Option<String> {
    let key = wide(r"HARDWARE\DESCRIPTION\System\BIOS");
    let name = wide(name);
    let mut text = [0u16; 256];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: las cadenas acaban en cero y `size` es el tamaño en bytes de `text`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then(|| from_wide(&text))
}

/// El dato sin espacios alrededor, o nada si es el relleno de una BIOS sin rellenar.
fn filled(value: &str) -> &str {
    let value = value.trim();
    let blank = [
        "To Be Filled By O.E.M.",
        "Default string",
        "System manufacturer",
        "Not Applicable",
    ];
    match blank.iter().any(|b| value.eq_ignore_ascii_case(b)) {
        true => "",
        false => value,
    }
}

/// «MSI PRO B650M-P» a partir de lo que declara la BIOS.
fn short_board_name(maker: &str, product: &str) -> String {
    // El código interno entre paréntesis, como «(MS-7E27)», no dice nada a nadie.
    let product = match filled(product).rsplit_once(" (") {
        Some((name, code)) if code.ends_with(')') => name,
        _ => filled(product),
    };
    if product.is_empty() {
        return "Placa base".into();
    }
    let maker = match filled(maker).split_whitespace().next() {
        Some("Micro-Star") => "MSI",
        Some("ASUSTeK") => "ASUS",
        first => first.unwrap_or_default(),
    };
    format!("{maker} {product}").trim_start().to_string()
}

/// Nombre de la placa base.
pub fn board_name() -> String {
    let value = |name| bios_value(name).unwrap_or_default();
    short_board_name(&value("BaseBoardManufacturer"), &value("BaseBoardProduct"))
}

/// Una lista de textos de Windows, cada uno acabado en cero: `size` da los caracteres que ocupa y
/// `fill` los escribe.
fn text_list(
    size: impl Fn(&mut u32) -> CONFIGRET,
    fill: impl Fn(&mut [u16]) -> CONFIGRET,
) -> Option<Vec<u16>> {
    loop {
        let mut len = 0;
        if size(&mut len) != CR_SUCCESS {
            return None;
        }
        let mut list = vec![0u16; len as usize];
        match fill(&mut list) {
            CR_SUCCESS => return Some(list),
            // Ha aparecido un aparato entre las dos llamadas.
            CR_BUFFER_SMALL => {}
            _ => return None,
        }
    }
}

/// Identificadores de los aparatos PCI presentes, cada uno acabado en cero.
fn pci_ids() -> Option<Vec<u16>> {
    let pci = wide("PCI");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    text_list(
        // SAFETY: el filtro acaba en cero.
        |len| unsafe { CM_Get_Device_ID_List_SizeW(len, pci.as_ptr(), flags) },
        // SAFETY: el filtro acaba en cero y se da el sitio que hay en `ids`.
        |ids| unsafe {
            CM_Get_Device_ID_ListW(pci.as_ptr(), ids.as_mut_ptr(), ids.len() as u32, flags)
        },
    )
}

fn hid_entry(path: &str) -> Option<HidEntry> {
    let interface = wide(path);
    let number = |key: &DEVPROPKEY| {
        let mut data = [0; 2];
        let (mut found, mut len) = (0, data.len() as u32);
        // SAFETY: la ruta acaba en cero y `len` es el tamaño de `data`.
        let status = unsafe {
            let data = data.as_mut_ptr();
            CM_Get_Device_Interface_PropertyW(
                interface.as_ptr(),
                key,
                &mut found,
                data,
                &mut len,
                0,
            )
        };
        let valid = status == CR_SUCCESS && found == DEVPROP_TYPE_UINT16;
        valid.then(|| u16::from_ne_bytes(data))
    };
    Some(HidEntry {
        path: path.into(),
        vendor: number(&DEVPKEY_DeviceInterface_HID_VendorId)?,
        product: number(&DEVPKEY_DeviceInterface_HID_ProductId)?,
        usage_page: number(&DEVPKEY_DeviceInterface_HID_UsagePage)?,
    })
}

/// Las interfaces USB conectadas, según lo que Windows ya sabe de ellas: no abre ningún aparato,
/// así que uno que no contesta no la detiene. `None` si Windows no da la lista.
pub fn hid_entries() -> Option<Vec<HidEntry>> {
    let (guid, flags) = (&GUID_DEVINTERFACE_HID, CM_GET_DEVICE_INTERFACE_LIST_PRESENT);
    let paths = text_list(
        // SAFETY: sin aparato concreto, que puede ser nulo.
        |len| unsafe { CM_Get_Device_Interface_List_SizeW(len, guid, null(), flags) },
        // SAFETY: igual, y se da el sitio que hay en `list`.
        |list| unsafe {
            let len = list.len() as u32;
            CM_Get_Device_Interface_ListW(guid, null(), list.as_mut_ptr(), len, flags)
        },
    )?;
    let paths = paths.split(|&c| c == 0).filter(|path| !path.is_empty());
    Some(
        paths
            .filter_map(|path| hid_entry(&from_wide(path)))
            .collect(),
    )
}

/// ¿Es una placa AMD, con el bus donde está la RAM? No necesita permisos.
pub fn amd_smbus_present() -> bool {
    pci_ids().is_some_and(|ids| {
        ids.split(|&c| c == 0)
            .any(|id| from_wide(id).to_ascii_uppercase().starts_with(AMD_SMBUS))
    })
}

/// El primer juego con antitrampas que haya entre esos ejecutables.
pub fn blocking_game<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    names.into_iter().find_map(|name| {
        GAMES
            .iter()
            .find(|(exe, _)| name.eq_ignore_ascii_case(exe))
            .map(|&(_, game)| game)
    })
}

/// Nombres de los ejecutables en marcha, o `None` si Windows no da la lista entera. Solo mira la
/// lista: no abre ningún proceso.
fn process_names() -> Option<Vec<String>> {
    // SAFETY: pide una foto de la lista de procesos.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: es una estructura de números y texto; a cero es válida.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut names = Vec::new();
    // SAFETY: `snapshot` es válido y `entry` tiene su tamaño puesto.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
    while more != 0 {
        names.push(from_wide(&entry.szExeFile));
        // SAFETY: igual que arriba.
        more = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    // Cualquier otro final deja la lista a medias. Se mira antes de cerrar, que lo cambiaría.
    // SAFETY: solo lee el último error de este hilo.
    let complete = unsafe { GetLastError() } == ERROR_NO_MORE_FILES;
    // SAFETY: `snapshot` se cierra una sola vez.
    unsafe { CloseHandle(snapshot) };
    (complete && !names.is_empty()).then_some(names)
}

/// Sin la lista no se sabe si hay un juego abierto: se responde como si lo hubiera.
fn game_among(processes: Option<Vec<String>>) -> Option<&'static str> {
    match processes {
        Some(names) => blocking_game(names.iter().map(String::as_str)),
        None => Some("Un programa sin identificar"),
    }
}

/// El juego con antitrampas que está abierto, si lo hay. Ante la duda, dice que hay algo.
pub fn running_game() -> Option<&'static str> {
    game_among(process_names())
}

type OnChange = Box<dyn Fn() + Send + Sync>;

/// Aviso de Windows activo mientras exista. No se puede soltar desde dentro del propio aviso.
pub struct HidWatch {
    handle: HCMNOTIFICATION,
    context: *mut OnChange,
}

// SAFETY: el identificador se puede dar de baja desde cualquier hilo y la función es
// `Send + Sync`.
unsafe impl Send for HidWatch {}
// SAFETY: no hay nada que se pueda hacer con una referencia compartida.
unsafe impl Sync for HidWatch {}

unsafe extern "system" fn notify(
    _: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if matches!(
        action,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL | CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
    ) {
        // SAFETY: `context` vive hasta que la baja del aviso termina.
        let on_change = unsafe { &*context.cast::<OnChange>() };
        on_change();
    }
    ERROR_SUCCESS
}

/// Llama a `on_change` cada vez que se conecta o desconecta un aparato USB de interfaz humana.
/// Se llama desde un hilo de Windows: debe limitarse a avisar a otro y volver enseguida.
pub fn watch_hid(on_change: impl Fn() + Send + Sync + 'static) -> Option<HidWatch> {
    let mut filter = CM_NOTIFY_FILTER {
        cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
        FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        ..Default::default()
    };
    filter.u.DeviceInterface.ClassGuid = GUID_DEVINTERFACE_HID;
    let context: *mut OnChange = Box::into_raw(Box::new(Box::new(on_change)));
    let mut handle = null_mut();
    // SAFETY: `filter` está completo y `context` sigue vivo mientras el aviso exista.
    let status = unsafe {
        CM_Register_Notification(
            &filter,
            context.cast_const().cast(),
            Some(notify),
            &mut handle,
        )
    };
    if status != CR_SUCCESS {
        // SAFETY: Windows no se ha quedado con `context`.
        drop(unsafe { Box::from_raw(context) });
        return None;
    }
    Some(HidWatch { handle, context })
}

impl Drop for HidWatch {
    fn drop(&mut self) {
        // La baja espera a que terminen los avisos en curso. Si fallara, el contexto se deja
        // sin liberar antes que arriesgarse a que un aviso lo use.
        // SAFETY: `handle` viene de un alta correcta y solo se da de baja aquí.
        if unsafe { CM_Unregister_Notification(self.handle) } == CR_SUCCESS {
            // SAFETY: ya no puede llegar ningún aviso.
            drop(unsafe { Box::from_raw(self.context) });
        }
    }
}

/// La carpeta «Archivos de programa» según Windows, no según las variables de entorno.
pub fn program_files() -> Option<PathBuf> {
    let mut text = null_mut();
    // SAFETY: `text` recibe una cadena que hay que liberar con `CoTaskMemFree`.
    let status = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut text) };
    let path = (status >= 0 && !text.is_null()).then(|| {
        let mut len = 0;
        // SAFETY: la cadena acaba en cero.
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: son los `len` caracteres recién contados.
        let chars = unsafe { std::slice::from_raw_parts(text, len) };
        PathBuf::from(OsString::from_wide(chars))
    });
    // SAFETY: se libera lo que ha reservado Windows; nulo también vale.
    unsafe { CoTaskMemFree(text.cast_const().cast()) };
    path
}

/// Dónde instala PawnIO la biblioteca que da acceso al bus de la RAM. Puede no existir.
pub fn pawnio_library() -> Option<PathBuf> {
    Some(program_files()?.join("PawnIO").join("PawnIOLib.dll"))
}

/// ¿Es `exe` el programa instalado y no otra copia? Lo es si está donde solo un administrador puede
/// cambiarlo. Compilado para desarrollar vale en cualquier sitio.
pub fn is_installed(exe: &Path) -> bool {
    cfg!(debug_assertions) || program_files().is_some_and(|folder| is_protected(exe, &folder))
}

/// ¿Está `exe` dentro de `program_files`, donde solo un administrador puede cambiarlo? Ante la
/// duda, no.
fn is_protected(exe: &Path, program_files: &Path) -> bool {
    if exe.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    let mut inside = exe.components();
    let under = program_files.components().all(|want| {
        inside
            .next()
            .is_some_and(|got| got.as_os_str().eq_ignore_ascii_case(want.as_os_str()))
    });
    program_files.is_absolute() && under && inside.next().is_some()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn juegos_que_bloquean_la_ram() {
        for (name, game) in [
            ("VALORANT.exe", "VALORANT"),
            ("VALORANT-Win64-Shipping.exe", "VALORANT"),
            ("League of Legends.exe", "League of Legends"),
            ("LeagueClient.exe", "League of Legends"),
            ("LeagueClientUx.exe", "League of Legends"),
            ("TFTClient.exe", "Teamfight Tactics"),
            ("TFTClient-Win64-Shipping.exe", "Teamfight Tactics"),
            ("Lion.exe", "2XKO"),
            ("cs2.exe", "CS2"),
            ("FACEIT.exe", "FACEIT"),
            ("faceitclient.exe", "FACEIT"),
        ] {
            assert_eq!(blocking_game(["explorer.exe", name]), Some(game), "{name}");
            let upper = name.to_uppercase();
            assert_eq!(blocking_game([upper.as_str()]), Some(game), "{upper}");
        }
    }

    #[test]
    fn lo_que_esta_siempre_abierto_no_bloquea() {
        let names = ["vgtray.exe", "vgc.exe", "RiotClientServices.exe"];
        assert_eq!(blocking_game(names), None);
    }

    #[test]
    fn sin_la_lista_de_procesos_la_ram_no_se_toca() {
        assert_eq!(game_among(None), Some("Un programa sin identificar"));
        let names = |name: &str| Some(vec!["explorer.exe".to_string(), name.to_string()]);
        assert_eq!(game_among(names("cs2.exe")), Some("CS2"));
        assert_eq!(game_among(names("vgc.exe")), None);
    }

    #[test]
    fn windows_da_la_lista_de_procesos() {
        let names = process_names().unwrap();
        assert!(names.iter().any(|n| n.ends_with(".exe")), "{names:?}");
    }

    #[test]
    fn protegido_solo_dentro_de_archivos_de_programa() {
        let protected = |exe: &str| is_protected(Path::new(exe), Path::new(r"C:\Program Files"));
        assert!(protected(r"C:\Program Files\LightKilla\x.exe"));
        assert!(protected(r"c:\PROGRAM FILES\lightkilla\X.EXE"));
        for outside in [
            r"C:\Program Files Falso\x.exe",
            r"C:\Program Files\..\Temp\x.exe",
            r"D:\Program Files\x.exe",
            r"C:\Program Files",
            r"Program Files\x.exe",
        ] {
            assert!(!protected(outside), "{outside}");
        }
    }

    #[test]
    fn el_aviso_de_windows_se_da_de_alta_y_de_baja() {
        let watch = watch_hid(|| {});
        assert!(watch.is_some());
        drop(watch);
    }

    #[test]
    fn archivos_de_programa_es_una_ruta_completa() {
        let folder = program_files().unwrap();
        assert!(folder.is_absolute() && folder.is_dir(), "{folder:?}");
        let exe = folder.join("LightKilla").join("x.exe");
        assert!(is_protected(&exe, &folder));
    }

    /// Las pruebas no se ejecutan desde Archivos de programa.
    #[test]
    fn otra_copia_solo_vale_para_desarrollar() {
        let installed = program_files().unwrap().join("LightKilla").join("x.exe");
        assert!(is_installed(&installed));
        let this = std::env::current_exe().unwrap();
        assert_eq!(is_installed(&this), cfg!(debug_assertions), "{this:?}");
    }

    #[test]
    fn windows_da_las_interfaces_sin_abrir_nada() {
        let entries = hid_entries().unwrap();
        for entry in &entries {
            assert!(entry.path.starts_with(r"\\?\"), "{entry:?}");
            assert!(entry.usage_page != 0, "{entry:?}");
        }
    }

    #[test]
    fn nombre_corto_de_la_placa() {
        let name = |maker: &str, product: &str| short_board_name(maker, product);
        assert_eq!(
            name(
                "Micro-Star International Co., Ltd.",
                "PRO B650M-P (MS-7E27)"
            ),
            "MSI PRO B650M-P"
        );
        assert_eq!(
            name("Gigabyte Technology Co., Ltd.", "B650 EAGLE"),
            "Gigabyte B650 EAGLE"
        );
        assert_eq!(name("", "PRO B650M-P"), "PRO B650M-P");
        assert_eq!(
            name("Micro-Star International Co., Ltd.", "  "),
            "Placa base"
        );
        assert_eq!(name("", ""), "Placa base");
        assert_eq!(
            name("ASUSTeK COMPUTER INC.", "TUF GAMING B650-PLUS"),
            "ASUS TUF GAMING B650-PLUS"
        );
        // Lo que dejan escrito las BIOS sin rellenar no es un nombre.
        let blank = "To be filled by O.E.M.";
        assert_eq!(name(blank, blank), "Placa base");
        assert_eq!(name("Default string", "X570 Taichi"), "X570 Taichi");
    }
}
