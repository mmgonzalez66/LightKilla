//! Enseña lo que LightKilla detecta en este PC. Solo lee: no cambia ninguna luz.
//!
//! `cargo run -p lightkilla-core --example detectar`

use std::time::Instant;

use lightkilla_core::detect::{notice, scan};
use lightkilla_core::windows::{amd_smbus_present, running_game};

fn main() {
    let start = Instant::now();
    let scan = scan();
    println!("Búsqueda: {} ms", start.elapsed().as_millis());
    println!("Aparatos: {}", scan.found.len());
    for mut device in scan.found {
        println!(
            "\n{} · {:?} · {}",
            device.device_id, device.kind, device.name
        );
        match device.driver.read() {
            Ok(lights) => {
                for light in lights {
                    let look = &light.look;
                    println!(
                        "  {} ({}): efecto {}, color {}, brillo {}, velocidad {}, LED {}; \
                         {} efectos",
                        light.key,
                        light.port,
                        look.effect,
                        String::from(look.color),
                        look.brightness,
                        look.speed,
                        look.length,
                        light.effects.len(),
                    );
                }
            }
            Err(error) => println!("  {error}"),
        }
    }
    println!("\nAvisos: {}", scan.unopened.len());
    for device in scan.unopened {
        println!("  {}", notice(&device.name, &device.error));
    }
    if let Some(error) = scan.failure {
        println!("No se han podido buscar los aparatos USB. {error}");
    }
    for text in &scan.unsupported {
        println!("{text}");
    }
    println!(
        "Placa AMD (los módulos de RAM solo los busca la app instalada, con PawnIO): {}",
        amd_smbus_present()
    );
    println!(
        "Juego con antitrampas abierto: {}",
        running_game().unwrap_or("ninguno")
    );
    println!("Total: {} ms", start.elapsed().as_millis());
}
