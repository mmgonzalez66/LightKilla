//! La aplicación: ventana, órdenes para la interfaz y avisos de conexión.

mod engine;
mod ram;
mod site;
mod update;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use std::{env, thread};

use lightkilla_core::LightError;
use lightkilla_core::detect::{self, Scan};
use lightkilla_core::ram::{RamReport, RamRequest};
use lightkilla_core::windows::{amd_smbus_present, pawnio_library, running_game, watch_hid};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

use engine::{ApplyResult, Change, Close, Engine, Hardware, RamHost, State};
use update::{Order, UpdateInfo};

const DRIVER_SITE: &str = "https://pawnio.eu";
/// Se ha conectado o desconectado un aparato, o ha acabado una lectura automática de la RAM: la
/// interfaz debe volver a pedir el estado.
const DEVICES_CHANGED: &str = "devices-changed";
/// Se ha pedido cerrar durante un cambio: la ventana se cierra sola cuando termine, si no falla.
const CLOSING: &str = "closing";
/// Se ha publicado o instalado una versión más nueva con la app abierta: la interfaz debe leer cuál.
const APP_UPDATED: &str = "app-updated";
/// Un aparato da varios avisos seguidos y tarda un poco en estar listo.
const QUIET: Duration = Duration::from_millis(400);
/// Lo que se espera a un cambio al cerrar: los 60 s que puede tardar el servicio de la RAM y un
/// margen para los aparatos USB. Solo se agota si uno no contesta nunca.
const CLOSE_LIMIT: Duration = Duration::from_secs(90);

/// El programa de la app. Los servicios están con él, y al lado dejan dicho cómo ha ido.
fn exe() -> Result<PathBuf, String> {
    env::current_exe().map_err(|error| {
        format!("No se sabe dónde está instalada LightKilla ({error}). Vuelve a instalarla.")
    })
}

/// El PC de verdad.
struct Pc;

impl Hardware for Pc {
    fn scan(&self) -> Scan {
        detect::scan()
    }

    fn ram_host(&self) -> RamHost {
        if !amd_smbus_present() {
            RamHost::None
        } else if pawnio_library().is_some_and(|library| library.is_file()) {
            RamHost::Ready
        } else {
            RamHost::DriverMissing
        }
    }

    fn ram(&self, req: &RamRequest) -> Result<RamReport, LightError> {
        ram::call(req)
    }

    fn game(&self) -> Option<&'static str> {
        running_game()
    }
}

/// La ventana, para que lo que diga Windows salga sobre ella; 0 si ya no está.
fn window_handle(app: &AppHandle) -> isize {
    app.get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |handle| handle.0 as isize)
}

/// Hace un trabajo largo sin detener la ventana.
async fn work<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .unwrap_or_else(|_| Err(LightError::Unknown.to_string()))
}

#[tauri::command]
async fn get_state(app: AppHandle) -> Result<State, String> {
    work(move || {
        let engine = app.state::<Engine<Pc>>();
        // Se pide al volver a la ventana: puede que ya esté PawnIO o que se haya cerrado el juego.
        if engine.take_pending_read() {
            read_ram_alone(&app);
        }
        Ok(engine.get_state())
    })
    .await
}

#[tauri::command]
async fn apply_looks(app: AppHandle, changes: Vec<Change>) -> Result<ApplyResult, String> {
    work(move || {
        let engine = app.state::<Engine<Pc>>();
        engine.apply_looks(changes).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn read_ram(app: AppHandle) -> Result<ApplyResult, String> {
    work(move || Ok(app.state::<Engine<Pc>>().read_ram())).await
}

#[tauri::command]
async fn rename_light(app: AppHandle, id: String, name: String) -> Result<State, String> {
    work(move || app.state::<Engine<Pc>>().rename_light(&id, &name)).await
}

#[tauri::command]
async fn hide_light(app: AppHandle, id: String, hidden: bool) -> Result<State, String> {
    work(move || app.state::<Engine<Pc>>().hide_light(&id, hidden)).await
}

/// Solo abre esa página: la dirección no viene de la interfaz.
#[tauri::command]
async fn open_driver_site(app: AppHandle) -> Result<(), String> {
    work(move || {
        site::open_site(window_handle(&app), DRIVER_SITE)
            .map_err(|e| format!("No se ha podido abrir {DRIVER_SITE}: {e}."))
    })
    .await
}

#[tauri::command]
async fn get_update() -> Result<UpdateInfo, String> {
    work(update::info).await
}

#[tauri::command]
async fn check_update() -> Result<UpdateInfo, String> {
    work(|| update::ask(Order::Check)).await
}

/// Lo que hace la tarea de Windows cada pocos minutos, al abrir la app.
#[tauri::command]
async fn refresh_update() -> Result<UpdateInfo, String> {
    work(|| update::ask(Order::Scheduled)).await
}

#[tauri::command]
async fn install_update() -> Result<UpdateInfo, String> {
    work(|| update::ask(Order::Install)).await
}

#[tauri::command]
async fn set_auto_update(on: bool) -> Result<UpdateInfo, String> {
    work(move || update::ask(Order::Automatic(on))).await
}

/// Cierra la app y la abre otra vez, ya con la versión recién instalada.
#[tauri::command]
async fn restart_app(app: AppHandle) -> Result<(), String> {
    work(move || {
        let wait = |request| wait_to_close(&app, request);
        restart(request_close(&app), wait, || app.request_restart())
    })
    .await
}

/// Llama a `emit` una vez por cada tanda de avisos, cuando pasa `quiet` sin que llegue otro.
fn group(signals: &Receiver<()>, quiet: Duration, emit: impl Fn()) {
    while signals.recv().is_ok() {
        while signals.recv_timeout(quiet).is_ok() {}
        emit();
    }
}

/// Avisa a la interfaz cuando se conecta o desconecta un aparato, sin sondeos.
fn watch_devices(app: &AppHandle) {
    let (signal, signals) = mpsc::channel();
    // Windows llama desde un hilo suyo: aquí solo se pasa el aviso.
    let watch = watch_hid(move || {
        let _ = signal.send(());
    });
    // Sin aviso de Windows, el canal queda cerrado y el hilo termina.
    app.manage(watch);
    let app = app.clone();
    thread::spawn(move || {
        group(&signals, QUIET, || {
            let _ = app.emit(DEVICES_CHANGED, ());
        });
    });
}

/// Avisa a la interfaz cuando se publica o se instala una versión más nueva, sin sondeos.
fn watch_updates(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        update::watch(|| {
            let _ = app.emit(APP_UPDATED, ());
        });
    });
}

/// Lee la RAM sin que nadie lo pida, en otro hilo: puede tardar bastante más que todo lo demás.
fn read_ram_alone(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        if app.state::<Engine<Pc>>().read_ram_quietly() {
            let _ = app.emit(DEVICES_CHANGED, ());
        }
    });
}

/// Pide cerrar la app. Lo que se ha aplicado tiene que quedar guardado: si hay un cambio en curso no
/// se corta, y se avisa a la interfaz de que hay que esperar a que acabe.
fn request_close(app: &AppHandle) -> Close {
    let close = app.state::<Engine<Pc>>().request_close();
    if close != Close::Now {
        let _ = app.emit(CLOSING, ());
    }
    close
}

/// Espera al cambio en curso. `false` si ha fallado: la app no se cierra, y la ventana sigue a la
/// vista para poder decirlo.
fn wait_to_close(app: &AppHandle, request: u64) -> bool {
    app.state::<Engine<Pc>>()
        .wait_to_close(request, CLOSE_LIMIT)
}

/// Con `true` no se puede cerrar todavía: la app termina sola en cuanto acabe el cambio en curso.
fn close_later(app: &AppHandle) -> bool {
    let close = request_close(app);
    if let Close::Wait(request) = close {
        let app = app.clone();
        // En otro hilo, para no detener la ventana.
        thread::spawn(move || {
            if wait_to_close(&app, request) {
                app.exit(0);
            }
        });
    }
    close != Close::Now
}

/// El camino de cerrar la ventana, pero acaba con `reopen`. `close`: lo que dice el motor.
fn restart(close: Close, wait: impl Fn(u64) -> bool, reopen: impl Fn()) -> Result<(), String> {
    match close {
        Close::Now => {}
        Close::Wait(request) if wait(request) => {}
        // La interfaz lo pone entre paréntesis en su aviso.
        Close::Wait(_) => return Err("el último cambio ha fallado".into()),
        // Ya se está cerrando: no hay nada más que hacer.
        Close::Waiting => return Ok(()),
    }
    reopen();
    Ok(())
}

fn focus_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // Si algo falla, la ventana sigue ahí: no hay nada más que hacer.
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Abre la ventana. Al cerrarla termina el proceso entero, en cuanto acabe bien el cambio en curso.
pub fn run() {
    tauri::Builder::default()
        // El primero, para que otra copia de la app se cierre antes de hacer nada.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            focus_window(app);
        }))
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && close_later(window.app_handle())
            {
                api.prevent_close();
            }
        })
        .setup(|app| {
            let data_dir = app.path().data_dir()?.join("LightKilla");
            app.manage(Engine::new(Pc, data_dir));
            watch_devices(app.handle());
            watch_updates(app.handle());
            read_ram_alone(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            apply_looks,
            read_ram,
            rename_light,
            hide_light,
            open_driver_site,
            get_update,
            check_update,
            refresh_update,
            install_update,
            set_auto_update,
            restart_app,
        ])
        .run(tauri::generate_context!())
        .expect("no se ha podido abrir la ventana");
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Los nombres que hay entre `start` y el primer `end`, en orden alfabético.
    fn names(text: &str, start: &str, end: &str) -> Vec<String> {
        let list = text.split_once(start).expect(start).1;
        let list = list.split_once(end).expect(end).0;
        let mut names: Vec<String> = list
            .split(',')
            .map(|name| name.trim().trim_matches('"').to_string())
            .filter(|name| !name.is_empty())
            .collect();
        names.sort();
        names
    }

    /// Una orden registrada sin permiso fallaría solo al usarla.
    #[test]
    fn las_ordenes_coinciden() {
        let registered = names(include_str!("lib.rs"), "generate_handler![", "]");
        let declared = names(
            include_str!("../build.rs"),
            "const COMMANDS: &[&str] = &[",
            "]",
        );
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let mut allowed: Vec<String> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|permission| permission.as_str()?.strip_prefix("allow-"))
            .map(|name| name.replace('-', "_"))
            .collect();
        allowed.sort();
        assert_eq!(registered.len(), 12, "{registered:?}");
        assert_eq!(registered, declared, "build.rs");
        assert_eq!(registered, allowed, "capabilities/default.json");
    }

    /// Cómo se contesta al pedir el reinicio, y lo que se hace, si el cambio en curso acaba bien o no.
    fn restarted(close: Close, ends_well: bool) -> (Result<(), String>, Vec<&'static str>) {
        let done = RefCell::new(vec![]);
        let wait = |request| {
            assert_eq!(request, 7);
            done.borrow_mut().push("espera");
            ends_well
        };
        let answer = restart(close, wait, || done.borrow_mut().push("reinicia"));
        (answer, done.into_inner())
    }

    #[test]
    fn para_reiniciar_se_espera_al_cambio_en_curso() {
        assert_eq!(restarted(Close::Now, false), (Ok(()), vec!["reinicia"]));
        let waited = vec!["espera", "reinicia"];
        assert_eq!(restarted(Close::Wait(7), true), (Ok(()), waited));
        // Si falla, sigue abierta para poder decirlo.
        let why = "el último cambio ha fallado".to_string();
        assert_eq!(restarted(Close::Wait(7), false), (Err(why), vec!["espera"]));
        // Ya se está cerrando.
        assert_eq!(restarted(Close::Waiting, true), (Ok(()), vec![]));
    }

    #[test]
    fn los_avisos_de_conexion_se_agrupan() {
        let (signal, signals) = mpsc::channel();
        let (emit, emitted) = mpsc::channel();
        let quiet = Duration::from_millis(80);
        let worker = thread::spawn(move || group(&signals, quiet, || emit.send(()).unwrap()));
        for burst in [5, 1] {
            for _ in 0..burst {
                signal.send(()).unwrap();
            }
            assert!(emitted.recv_timeout(Duration::from_secs(5)).is_ok());
            assert!(emitted.recv_timeout(quiet * 3).is_err(), "avisa de más");
        }
        // Sin quien avise, el hilo termina.
        drop(signal);
        worker.join().unwrap();
        assert!(emitted.recv().is_err());
    }
}
