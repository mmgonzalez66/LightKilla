//! Lo que comparten las pruebas de todos los programas.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{env, fs, process};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};

/// Carpeta vacía propia de cada prueba, que se borra al terminar.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(test: &str) -> Self {
        let name = format!("lightkilla-{test}-{}", process::id());
        let folder = env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Los nombres de lo que hay dentro, en orden.
    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Lo que deja hacer a los demás quien tiene cogido un archivo.
pub const NOTHING: u32 = 0;
/// Leerlo, pero no borrarlo ni cambiarle el nombre.
pub const READING: u32 = 1;

/// Coge el archivo, o la carpeta, hasta que se suelte lo que devuelve.
pub fn hold(path: &Path, share: u32) -> File {
    // Sin esto Windows no abre carpetas.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let mut options = File::options();
    options.read(true).share_mode(share);
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    options.open(path).unwrap()
}

/// Lo coge un momento, como un antivirus que lo está mirando.
pub fn hold_briefly(path: &Path, share: u32) -> JoinHandle<()> {
    let path = path.to_owned();
    let (taken, wait) = mpsc::channel();
    let release = thread::spawn(move || {
        // Si no, con el PC muy cargado lo soltaría cuando ya nadie insiste.
        // SAFETY: es este hilo.
        let set = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
        assert_ne!(set, 0);
        let held = hold(&path, share);
        taken.send(()).unwrap();
        thread::sleep(Duration::from_millis(60));
        drop(held);
    });
    wait.recv().unwrap();
    release
}
