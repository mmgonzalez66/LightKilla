//! Abre una página en el navegador del usuario.

use std::panic::resume_unwind;
use std::ptr::null;
use std::{io, thread};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Abre `url` como lo haría el Explorador, sobre la ventana `owner`. Va en un hilo propio, porque
/// necesita COM iniciado a su manera.
pub fn open_site(owner: isize, url: &str) -> io::Result<()> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (verb, url) = (wide("open"), wide(url));
    let open = move || {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            hwnd: owner as HWND,
            lpVerb: verb.as_ptr(),
            lpFile: url.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // SAFETY: este hilo es nuevo; si se inicia aquí, se cierra aquí.
        let started = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
        // SAFETY: `info` tiene su tamaño puesto y los textos, acabados en cero, siguen vivos.
        let result = match unsafe { ShellExecuteExW(&mut info) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        };
        if started {
            // SAFETY: corresponde al inicio de arriba, en el mismo hilo.
            unsafe { CoUninitialize() };
        }
        result
    };
    thread::spawn(open)
        .join()
        .unwrap_or_else(|panic| resume_unwind(panic))
}
