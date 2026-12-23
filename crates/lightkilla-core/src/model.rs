//! Lo que la app sabe de una luz, sea cual sea el aparato que la lleva.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Identificador del efecto de una luz apagada.
pub const OFF: &str = "off";

/// Color; como texto es `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const WHITE: Rgb = Rgb {
        r: 255,
        g: 255,
        b: 255,
    };

    /// El mismo tono a plena intensidad; el negro pasa a blanco.
    pub fn vivid(self) -> Rgb {
        let max = u32::from(self.r.max(self.g).max(self.b));
        if max == 0 {
            return Rgb::WHITE;
        }
        self.map(|c| (c * 255 + max / 2) / max)
    }

    /// El color a un porcentaje de su intensidad.
    pub fn scaled(self, percent: u8) -> Rgb {
        self.map(|c| (c * u32::from(percent.min(100)) + 50) / 100)
    }

    fn map(self, f: impl Fn(u32) -> u32) -> Rgb {
        let apply = |c: u8| f(u32::from(c)).min(255) as u8;
        Rgb {
            r: apply(self.r),
            g: apply(self.g),
            b: apply(self.b),
        }
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let value = text
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| format!("color no válido: «{text}» (se espera #rrggbb)"))?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Rgb { r, g, b })
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    }
}

/// Aspecto de una luz.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    pub effect: String,
    pub color: Rgb,
    /// De 1 a 100.
    pub brightness: u8,
    /// De 0 a 100.
    pub speed: u8,
    /// Número de LED; 0 si no aplica.
    pub length: u8,
}

impl Look {
    pub fn is_off(&self) -> bool {
        self.effect == OFF
    }

    /// Lo puso otro programa: se puede conservar, pero no se sabe escribir.
    pub fn is_foreign(&self) -> bool {
        self.effect.starts_with("fx-")
    }
}

/// Efecto que ofrece una luz y qué se puede ajustar en él.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    pub id: String,
    pub name: String,
    pub color: bool,
    pub brightness: bool,
    pub speed: bool,
}

/// Una luz que se configura por separado, tal como está ahora.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightState {
    pub key: String,
    /// Dónde está conectada, para enseñarlo.
    pub port: String,
    pub effects: Vec<Effect>,
    pub brightness_step: u8,
    pub speed_step: u8,
    pub max_length: u8,
    pub look: Look,
}

impl LightState {
    pub(crate) fn effect(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }

    /// ¿Se ven igual en esta luz? Solo cuenta lo que usa el efecto.
    pub fn same(&self, a: &Look, b: &Look) -> bool {
        let uses = |f: fn(&Effect) -> bool| self.effect(&a.effect).is_some_and(f);
        a.effect == b.effect
            && (!uses(|e| e.color) || a.color == b.color)
            && (!uses(|e| e.brightness) || (a.brightness, a.length) == (b.brightness, b.length))
            && (!uses(|e| e.speed) || a.speed == b.speed)
    }

    /// Ajusta lo pedido a lo que la luz puede hacer. Lo que el efecto no admite, o no
    /// importa al apagar, se queda como está.
    pub fn fit(&self, want: &Look) -> Result<Look, LightError> {
        let mut fit = self.look.clone();
        fit.effect.clone_from(&want.effect);
        if want.is_off() {
            return Ok(fit);
        }
        let effect = self
            .effect(&want.effect)
            .ok_or_else(|| LightError::UnknownEffect(want.effect.clone()))?;
        if effect.color {
            fit.color = want.color.vivid();
        }
        if effect.brightness {
            let step = self.brightness_step.max(1);
            fit.brightness = snap(want.brightness, step).max(step);
            fit.length = match self.max_length {
                0 => 0,
                max => want.length.clamp(1, max),
            };
        }
        if effect.speed {
            fit.speed = snap(want.speed, self.speed_step.max(1));
        }
        Ok(fit)
    }
}

/// El múltiplo de `step` más cercano que no pase de 100.
fn snap(value: u8, step: u8) -> u8 {
    let (value, step) = (u16::from(value.min(100)), u16::from(step));
    ((value + step / 2) / step * step).min(100 / step * step) as u8
}

/// Ajusta todos los cambios antes de escribir nada: posición de cada luz y su aspecto.
/// Si una luz se repite, vale lo último pedido.
pub(crate) fn fit_all(
    states: &[LightState],
    changes: &[(String, Look)],
) -> Result<Vec<(usize, Look)>, LightError> {
    let mut plan = std::collections::BTreeMap::new();
    for (key, want) in changes {
        let index = states
            .iter()
            .position(|s| &s.key == key)
            .ok_or_else(|| LightError::UnknownLight(key.clone()))?;
        plan.insert(index, states[index].fit(want)?);
    }
    Ok(plan.into_iter().collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LightError {
    NotConnected,
    /// Está conectado pero no contesta a tiempo.
    NotResponding,
    /// Solo antes de escribir.
    WrongDevice(String),
    Busy,
    Io(String),
    NotVerified,
    /// Solo antes de escribir.
    UnknownEffect(String),
    UnknownLight(String),
    GameRunning(String),
    DriverMissing,
    /// Un texto completo, que se enseña tal cual.
    Explained(String),
    Unknown,
}

impl fmt::Display for LightError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConnected => f.write_str(
                "El aparato no está conectado. Vuelve a intentarlo y, si sigue igual, reinicia el PC.",
            ),
            Self::NotResponding => f.write_str(
                "El aparato no responde. Cierra otros programas de luces y vuelve a intentarlo.",
            ),
            Self::WrongDevice(why) => write!(
                f,
                "El aparato no es compatible: {why}. No se ha cambiado nada."
            ),
            Self::Busy => {
                f.write_str("El aparato está ocupado. Espera unos segundos y vuelve a intentarlo.")
            }
            Self::Io(why) => write!(
                f,
                "Ha fallado la comunicación con el aparato: {why}. Cierra otros programas de luces \
                 y vuelve a intentarlo."
            ),
            Self::NotVerified => f.write_str(
                "El aparato no ha confirmado el cambio. Mira cómo ha quedado y vuelve a aplicarlo.",
            ),
            Self::UnknownEffect(id) => {
                write!(f, "Esta luz no tiene el efecto «{id}». Elige otro.")
            }
            Self::UnknownLight(key) => write!(
                f,
                "No se encuentra la luz «{key}». Vuelve a buscar los componentes."
            ),
            Self::GameRunning(game) => write!(
                f,
                "{game} está abierto y la RAM no se toca para no molestar al antitrampas. \
                 Cierra el juego y vuelve a intentarlo."
            ),
            Self::DriverMissing => f.write_str(
                "Falta el controlador PawnIO. Instálalo desde pawnio.eu y vuelve a intentarlo.",
            ),
            Self::Explained(text) => f.write_str(text),
            Self::Unknown => f.write_str(
                "Ha ocurrido un error inesperado. Vuelve a intentarlo; si sigue, reinicia la \
                 aplicación.",
            ),
        }
    }
}

impl std::error::Error for LightError {}

/// Lo que sabe hacer cada familia de aparatos.
pub trait Driver: Send {
    fn read(&mut self) -> Result<Vec<LightState>, LightError>;

    /// Escribe y guarda los cambios (clave y aspecto) y devuelve lo releído.
    fn apply(&mut self, changes: &[(String, Look)]) -> Result<Vec<LightState>, LightError>;

    /// Luces que el próximo [`Driver::apply`] envía aunque ya se vean como se pide, porque no consta que
    /// estén guardadas así.
    fn resend(&mut self, keys: &[String]);

    /// Si la última llamada a [`Driver::apply`] ha podido escribir algo, aunque haya fallado.
    fn may_have_written(&self) -> bool;

    /// Copia de la memoria del aparato: nombre de archivo y bytes.
    fn backup(&mut self) -> Result<(String, Vec<u8>), LightError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(text: &str) -> Rgb {
        serde_json::from_value(serde_json::Value::from(text)).unwrap()
    }

    #[test]
    fn vivid_lleva_el_componente_mayor_a_255() {
        assert_eq!(rgb("#800000").vivid(), rgb("#ff0000"));
        assert_eq!(rgb("#000000").vivid(), Rgb::WHITE);
        assert_eq!(rgb("#102030").vivid(), rgb("#55aaff"));
        assert_eq!(rgb("#101830").vivid(), rgb("#5580ff"));
    }

    #[test]
    fn scaled_redondea() {
        assert_eq!(rgb("#ff0080").scaled(50), rgb("#800040"));
    }

    #[test]
    fn rgb_como_texto() {
        assert_eq!(
            rgb("#FF00aa"),
            Rgb {
                r: 255,
                g: 0,
                b: 170
            }
        );
        assert_eq!(
            serde_json::to_string(&rgb("#FF00aa")).unwrap(),
            "\"#ff00aa\""
        );
        for bad in [
            "ff00aa", "#ff00a", "#gg0000", "#+f0000", "#ff00aaa", "#ñ0000",
        ] {
            let value = serde_json::Value::from(bad);
            assert!(serde_json::from_value::<Rgb>(value).is_err(), "{bad}");
        }
    }

    fn state() -> LightState {
        let effect = |id: &str, color, speed| Effect {
            id: id.into(),
            name: id.into(),
            color,
            brightness: true,
            speed,
        };
        LightState {
            key: "a".into(),
            port: "A".into(),
            effects: vec![effect("static", true, false), effect("wave", false, true)],
            brightness_step: 10,
            speed_step: 50,
            max_length: 200,
            look: Look {
                effect: "static".into(),
                color: rgb("#00ff00"),
                brightness: 70,
                speed: 100,
                length: 30,
            },
        }
    }

    fn want(effect: &str) -> Look {
        Look {
            effect: effect.into(),
            color: rgb("#800000"),
            brightness: 4,
            speed: 30,
            length: 250,
        }
    }

    #[test]
    fn fit_ajusta_a_los_pasos_y_limites() {
        let fit = state().fit(&want("wave")).unwrap();
        assert_eq!((fit.brightness, fit.speed, fit.length), (10, 50, 200));
        assert_eq!(fit.color, rgb("#00ff00"), "el efecto no admite color");
        let mut bright = want("static");
        bright.brightness = 96;
        bright.length = 0;
        let fit = state().fit(&bright).unwrap();
        assert_eq!((fit.brightness, fit.speed, fit.length), (100, 100, 1));
        assert_eq!(fit.color, rgb("#ff0000"));
    }

    #[test]
    fn fit_sin_numero_de_led() {
        let mut light = state();
        light.max_length = 0;
        assert_eq!(light.fit(&want("static")).unwrap().length, 0);
    }

    #[test]
    fn fit_al_apagar_conserva_lo_demas() {
        let fit = state().fit(&want(OFF)).unwrap();
        assert!(fit.is_off());
        assert_eq!(
            fit,
            Look {
                effect: OFF.into(),
                ..state().look
            }
        );
    }

    #[test]
    fn fit_rechaza_un_efecto_ajeno() {
        assert_eq!(
            state().fit(&want("nada")),
            Err(LightError::UnknownEffect("nada".into()))
        );
    }

    #[test]
    fn same_solo_mira_lo_que_usa_el_efecto() {
        let light = state();
        let same = |effect: &str, change: fn(&mut Look)| {
            let mut other = want(effect);
            change(&mut other);
            light.same(&want(effect), &other)
        };
        for (effect, color, brightness, length, speed) in [
            ("static", false, false, false, true),
            ("wave", true, false, false, false),
            (OFF, true, true, true, true),
        ] {
            assert!(same(effect, |_| ()), "{effect}");
            assert!(!same(effect, |l| l.effect = "otro".into()), "{effect}");
            assert_eq!(same(effect, |l| l.color = Rgb::WHITE), color, "{effect}");
            assert_eq!(same(effect, |l| l.brightness = 90), brightness, "{effect}");
            assert_eq!(same(effect, |l| l.length = 9), length, "{effect}");
            assert_eq!(same(effect, |l| l.speed = 90), speed, "{effect}");
        }
    }

    #[test]
    fn serde_en_camel_case() {
        let json = serde_json::to_value(state()).unwrap();
        assert_eq!(json["brightnessStep"], 10);
        assert_eq!(json["speedStep"], 50);
        assert_eq!(json["maxLength"], 200);
        assert_eq!(json["look"]["color"], "#00ff00");
    }

    #[test]
    fn ningun_fallo_pide_desconectar_nada() {
        // Una placa o un módulo de RAM no se pueden desconectar ni tienen cable.
        for error in [LightError::Io("x".into()), LightError::NotConnected] {
            let text = error.to_string();
            assert!(!text.contains("Desconéctalo"), "{text}");
            assert!(!text.contains("cable"), "{text}");
        }
        let text = LightError::Io("x".into()).to_string();
        assert!(text.contains("Cierra otros programas de luces"), "{text}");
    }

    #[test]
    fn un_aparato_que_no_responde_no_promete_nada() {
        let text = LightError::NotResponding.to_string();
        assert!(text.starts_with("El aparato no responde."), "{text}");
        assert!(!text.contains("No se ha cambiado"), "{text}");
    }

    #[test]
    fn una_explicacion_propia_sale_tal_cual() {
        let text = "Pulsa «Volver a leer».";
        assert_eq!(LightError::Explained(text.into()).to_string(), text);
    }

    #[test]
    fn errores_en_espanol() {
        let wrong = LightError::WrongDevice("x".into()).to_string();
        assert!(wrong.contains("No se ha cambiado nada"), "{wrong}");
        // Las demás luces sí pueden haber cambiado.
        for error in [
            LightError::NotVerified,
            LightError::UnknownEffect("x".into()),
        ] {
            let text = error.to_string();
            assert!(!text.contains("No se ha cambiado"), "{text}");
        }
    }
}
