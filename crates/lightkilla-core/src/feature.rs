//! Informes de característica de un aparato USB. Se abre solo ese: otro que no conteste no puede
//! detener la app.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetPreparsedData,
    HidD_GetSerialNumberString, HidD_SetFeature, HidP_GetCaps,
};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::model::LightError;
use crate::port::HidPort;
use crate::windows::from_wide;

/// Leer un informe de característica: `HID_OUT_CTL_CODE(100)` en `hidclass.h`.
const IOCTL_HID_GET_FEATURE: u32 = 0x000b_0192;
/// Los demás programas pueden seguir usándolo.
const SHARE_READ_WRITE: u32 = 3;

pub struct FeaturePort {
    file: File,
    /// Tamaño con el que Windows quiere los envíos: el del informe más largo.
    report_len: usize,
}

impl FeaturePort {
    pub fn open(path: &str) -> io::Result<Self> {
        let open = |access| {
            OpenOptions::new()
                .access_mode(access)
                .share_mode(SHARE_READ_WRITE)
                .open(path)
        };
        // Los informes de característica también van sin permiso de lectura ni escritura.
        let file = open(GENERIC_READ | GENERIC_WRITE).or_else(|_| open(0))?;
        let report_len = report_len(file.as_raw_handle())?;
        Ok(Self { file, report_len })
    }

    pub fn serial(&self) -> io::Result<String> {
        let mut text = [0u16; 256];
        // SAFETY: el archivo está abierto y se da el tamaño de `text` en bytes.
        let read = unsafe {
            let size = size_of_val(&text) as u32;
            HidD_GetSerialNumberString(self.file.as_raw_handle(), text.as_mut_ptr().cast(), size)
        };
        match read {
            true => Ok(from_wide(&text)),
            false => Err(io::Error::last_os_error()),
        }
    }
}

fn report_len(handle: HANDLE) -> io::Result<usize> {
    let mut data = 0;
    // SAFETY: `handle` está abierto; `data` se libera más abajo.
    if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
        return Err(io::Error::last_os_error());
    }
    let mut caps = HIDP_CAPS::default();
    // SAFETY: `data` es lo que acaba de dar Windows y se libera una sola vez.
    let status = unsafe {
        let status = HidP_GetCaps(data, &mut caps);
        HidD_FreePreparsedData(data);
        status
    };
    match status {
        HIDP_STATUS_SUCCESS => Ok(caps.FeatureReportByteLength.into()),
        _ => Err(io::Error::other("Windows no describe los informes")),
    }
}

/// Lo que se envía, con ceros hasta el tamaño que pide Windows.
fn padded(data: &[u8], len: usize) -> Vec<u8> {
    let mut report = data.to_vec();
    report.resize(len.max(data.len()), 0);
    report
}

impl HidPort for FeaturePort {
    fn get_feature(&mut self, id: u8, buf: &mut [u8]) -> Result<usize, LightError> {
        let Some(first) = buf.first_mut() else {
            return Err(LightError::Io("no hay sitio para el informe".into()));
        };
        *first = id;
        let (data, size) = (buf.as_mut_ptr().cast::<c_void>(), buf.len() as u32);
        let mut len = 0;
        // Con `HidD_GetFeature` no se sabría cuántos bytes ha dado.
        // SAFETY: `data` y `size` son los de `buf`, que sirve de entrada y de salida.
        let read = unsafe {
            DeviceIoControl(
                self.file.as_raw_handle(),
                IOCTL_HID_GET_FEATURE,
                data,
                size,
                data,
                size,
                &mut len,
                null_mut(),
            )
        };
        match read {
            0 => Err(io::Error::last_os_error().into()),
            _ => Ok(len as usize),
        }
    }

    fn send_feature(&mut self, data: &[u8]) -> Result<(), LightError> {
        let report = padded(data, self.report_len);
        // SAFETY: se da el puntero y el tamaño de `report`.
        let sent = unsafe {
            let handle = self.file.as_raw_handle();
            HidD_SetFeature(handle, report.as_ptr().cast(), report.len() as u32)
        };
        match sent {
            true => Ok(()),
            false => Err(io::Error::last_os_error().into()),
        }
    }

    fn settle(&mut self, d: Duration) {
        thread::sleep(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_envios_llevan_el_tamano_que_pide_windows() {
        assert_eq!(padded(&[1, 2], 4), [1, 2, 0, 0]);
        assert_eq!(padded(&[1, 2], 2), [1, 2]);
        assert_eq!(padded(&[1, 2], 0), [1, 2]);
    }

    #[test]
    fn un_aparato_que_no_esta_es_un_fallo() {
        assert!(FeaturePort::open(r"\\?\hid#no-existe").is_err());
    }
}
