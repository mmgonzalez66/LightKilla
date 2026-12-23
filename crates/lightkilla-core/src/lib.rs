//! Modelo de las luces y protocolos de los aparatos que LightKilla sabe configurar.

pub mod detect;
mod feature;
pub mod model;
pub mod msi;
pub mod port;
pub mod ram;
pub mod service;
pub mod settings;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod update;
pub mod windows;

pub use model::{Driver, Effect, LightError, LightState, Look, OFF, Rgb};
pub use msi::{Msi, knows_connectors};
pub use port::HidPort;
