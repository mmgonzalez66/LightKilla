//! La conexión con un aparato USB, para poder probar los protocolos sin él.

use std::time::Duration;

use crate::model::LightError;

pub trait HidPort: Send {
    /// Lee el informe de característica `id` en `buf`, con el identificador en `buf[0]`.
    /// Devuelve los bytes leídos, incluido el identificador.
    fn get_feature(&mut self, id: u8, buf: &mut [u8]) -> Result<usize, LightError>;

    /// Envía un informe de característica; `data[0]` es el identificador.
    fn send_feature(&mut self, data: &[u8]) -> Result<(), LightError>;

    /// Espera a que el aparato asimile lo enviado.
    fn settle(&mut self, d: Duration);
}
