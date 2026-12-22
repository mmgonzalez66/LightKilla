//! Los servicios de LightKilla. Windows abre este programa cuando la app lo necesita: atiende una
//! petición y se cierra. También lo abren el instalador, para registrarlos, y el desinstalador.

mod host;
mod http;
mod ram;
mod setup;
mod update;

use std::env;
use std::ffi::OsString;
use std::process::ExitCode;

use lightkilla_core::service::{RAM_SERVICE, UPDATE_SERVICE, exit};

/// Con qué orden abre Windows cada servicio.
const RAM: &str = "ram";
const UPDATE: &str = "actualizar";

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let served = match args.as_slice() {
        [service] if service == RAM => host::host(RAM_SERVICE, ram::serve, ram::JOB_LIMIT).is_ok(),
        [service] if service == UPDATE => {
            host::host(UPDATE_SERVICE, update::serve, update::JOB_LIMIT).is_ok()
        }
        [order] if order == "registrar" => {
            // Así comprueba el instalador que este programa es el que traía él, vaya bien o mal.
            println!("{}", env!("CARGO_PKG_VERSION"));
            return tell(&setup::register());
        }
        [order] if order == "retirar" => return tell(&setup::retire()),
        _ => false,
    };
    if served {
        return ExitCode::SUCCESS;
    }
    println!("Este programa lo usa LightKilla: no hay que abrirlo.");
    ExitCode::from(exit::BAD_ARGS as u8)
}

/// Le cuenta al instalador lo que no se ha podido hacer.
fn tell(problems: &[String]) -> ExitCode {
    for problem in problems {
        println!("{problem}");
    }
    let code = match problems {
        [] => exit::DONE,
        _ => exit::FAILED,
    };
    ExitCode::from(code as u8)
}
