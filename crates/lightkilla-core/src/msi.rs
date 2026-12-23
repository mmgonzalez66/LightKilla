//! Placas MSI Mystic Light con informe de característica de 185 bytes.

use std::mem;
use std::time::Duration;

use crate::model::{Driver, Effect, LightError, LightState, Look, OFF, Rgb, fit_all};
use crate::port::HidPort;

const REPORT_ID: u8 = 0x52;
const LEN: usize = 185;
/// Byte que ordena guardar lo escrito.
const SAVE: usize = 184;
const OLDEST_MODEL: u16 = 0x7D03;
/// Placas de las que consta que tienen justo los conectores de [`ZONES`]. Las demás admitidas se leen
/// igual, pero pueden tener otros.
const KNOWN_MODELS: [u16; 6] = [0x7E12, 0x7E16, 0x7E24, 0x7E26, 0x7E27, 0x7E30];
const COMMON: usize = 74;
/// Modo en el que otro programa maneja las luces LED a LED. En la zona común vale para toda la placa,
/// y las demás zonas ya no dicen cómo se ven.
const DIRECT: u8 = 0x25;

const DARK: [u8; 10] = [1, 0, 0, 0, 0x20, 0, 0, 0, 0, 0];
const DARK_LEDS: u8 = 0x78;
const FACTORY: [u8; 10] = [0, 0xff, 0, 0, 0x2a, 0xff, 0, 0, 0x80, 0];
const FACTORY_LEDS: u8 = 0x64;
const FACTORY_COMMON: [u8; 10] = [0x1a, 0xff, 0, 0, 0x28, 0, 0xff, 0, 0x81, 0];

struct Zone {
    key: &'static str,
    name: &'static str,
    at: usize,
    /// Direccionable (5 V): tiene número de LED y todos los efectos.
    argb: bool,
    max_leds: u8,
}

#[rustfmt::skip]
const ZONES: [Zone; 4] = [
    Zone { key: "jrgb1", name: "JRGB1", at: 1, argb: false, max_leds: 0 },
    Zone { key: "jrgb2", name: "JRGB2", at: 134, argb: false, max_leds: 0 },
    Zone { key: "jargb1", name: "JARGB 1", at: 31, argb: true, max_leds: 200 },
    Zone { key: "jargb2", name: "JARGB 2", at: 42, argb: true, max_leds: 240 },
];

struct Mode {
    code: u8,
    id: &'static str,
    name: &'static str,
    color: bool,
    speed: bool,
    jrgb: bool,
}

const fn mode(
    code: u8,
    id: &'static str,
    name: &'static str,
    color: bool,
    speed: bool,
    jrgb: bool,
) -> Mode {
    Mode {
        code,
        id,
        name,
        color,
        speed,
        jrgb,
    }
}

#[rustfmt::skip]
const MODES: [Mode; 21] = [
    mode(1, "static", "Fijo", true, false, true),
    mode(2, "breathing", "Respiración", true, true, true),
    mode(3, "flashing", "Parpadeo", true, true, true),
    mode(4, "double-flashing", "Parpadeo doble", true, true, true),
    mode(5, "lightning", "Relámpago", true, true, true),
    mode(0, "factory", "Efecto de fábrica", false, false, true),
    mode(7, "meteor", "Meteoro", true, true, false),
    mode(15, "color-ring", "Anillo de color", false, true, false),
    mode(16, "planetary", "Planetario", false, true, false),
    mode(17, "double-meteor", "Meteoro doble", false, true, false),
    mode(18, "energy", "Energía", false, true, false),
    mode(19, "blink", "Destello", true, true, false),
    mode(20, "clock", "Reloj", false, true, false),
    mode(21, "color-pulse", "Pulso de color", true, true, false),
    mode(22, "color-shift", "Cambio de color", false, true, false),
    mode(23, "color-wave", "Onda de color", true, true, false),
    mode(24, "marquee", "Marquesina", true, true, false),
    mode(26, "rainbow-wave", "Onda arcoíris", false, true, false),
    mode(27, "visor", "Visera", true, true, false),
    mode(36, "stack", "Apilado", true, true, false),
    mode(38, "fire", "Fuego", false, true, false),
];

type Report = [u8; LEN];

/// El modelo de la placa: las cuatro primeras cifras de su número de serie.
fn model(serial: &str) -> Option<u16> {
    let digits = serial.get(..4)?;
    let hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| u16::from_str_radix(digits, 16).ok()).flatten()
}

/// ¿Consta que la placa con ese número de serie tiene justo los conectores que se enseñan?
pub fn knows_connectors(serial: &str) -> bool {
    model(serial).is_some_and(|m| KNOWN_MODELS.contains(&m))
}

fn modes(zone: &Zone) -> impl Iterator<Item = &'static Mode> {
    let argb = zone.argb;
    MODES.iter().filter(move |m| argb || m.jrgb)
}

/// El aspecto de una zona, con el color tal como está en la placa.
fn decode(report: &Report, zone: &Zone) -> Look {
    let b = &report[zone.at..];
    let color = Rgb {
        r: b[1],
        g: b[2],
        b: b[3],
    };
    let speed = (b[4] & 3).min(2) * 50;
    let brightness = ((b[4] >> 2) & 0x1f).min(10) * 10;
    let black = color == Rgb { r: 0, g: 0, b: 0 };
    let off = (b[0] == 1 && black) || (brightness == 0 && b[0] != 0);
    let effect = if report[COMMON] == DIRECT {
        format!("fx-{DIRECT}")
    } else if off {
        OFF.to_string()
    } else {
        modes(zone)
            .find(|m| m.code == b[0])
            .map_or_else(|| format!("fx-{}", b[0]), |m| m.id.to_string())
    };
    Look {
        effect,
        color,
        brightness: if brightness == 0 { 100 } else { brightness },
        speed,
        length: if zone.argb { b[10] } else { 0 },
    }
}

fn state(report: &Report, zone: &Zone) -> LightState {
    let mut look = decode(report, zone);
    look.color = look.color.vivid();
    let mut effects: Vec<Effect> = modes(zone)
        .map(|m| Effect {
            id: m.id.into(),
            name: m.name.into(),
            color: m.color,
            brightness: m.id != "factory",
            speed: m.speed,
        })
        .collect();
    // Un efecto que no está en la tabla solo se puede conservar: nunca se escribe.
    if !look.is_off() && !effects.iter().any(|e| e.id == look.effect) {
        let direct = [report[COMMON], report[zone.at]].contains(&DIRECT);
        effects.push(Effect {
            id: look.effect.clone(),
            name: match direct {
                true => "Controlada por otro programa".into(),
                false => format!("Efecto n.º {}", report[zone.at]),
            },
            color: false,
            brightness: false,
            speed: false,
        });
    }
    LightState {
        key: zone.key.into(),
        port: zone.name.into(),
        effects,
        brightness_step: 10,
        speed_step: 50,
        // Si otro programa ha puesto más, no se recorta.
        max_length: zone.max_leds.max(look.length),
        look,
    }
}

fn states(report: &Report) -> Vec<LightState> {
    ZONES.iter().map(|z| state(report, z)).collect()
}

/// ¿Está la zona como se pide, en todo lo que cuenta?
fn matches(report: &Report, zone: &Zone, want: &Look, light: &LightState) -> bool {
    let got = decode(report, zone);
    if want.is_off() || got.effect != want.effect {
        return got.effect == want.effect;
    }
    let Some(effect) = light.effect(&want.effect) else {
        return false;
    };
    (!effect.color || got.color == want.color)
        && (!effect.brightness || got.brightness == want.brightness)
        && (!effect.speed || got.speed == want.speed)
        && (!zone.argb || !effect.brightness || got.length == want.length)
}

/// Pone en la zona un aspecto ya ajustado.
fn encode(report: &mut Report, zone: &Zone, want: &Look) {
    let at = zone.at;
    let (bytes, leds) = match want.effect.as_str() {
        OFF => (DARK, DARK_LEDS),
        "factory" => (FACTORY, FACTORY_LEDS),
        id => {
            // Un efecto fuera de la tabla no llega aquí: ya coincide con lo leído.
            let Some(m) = modes(zone).find(|m| m.id == id) else {
                return;
            };
            let Rgb { r, g, b } = want.color;
            let level = (want.brightness / 10) << 2 | (want.speed / 50);
            let flags = (report[at + 8] & 0x7f) | if m.color { 0x80 } else { 0 };
            ([m.code, r, g, b, level, r, g, b, flags, 0], want.length)
        }
    };
    report[at..at + 10].copy_from_slice(&bytes);
    if zone.argb {
        report[at + 10] = leds;
    }
}

/// La zona común acompaña a la primera JRGB encendida. No a una en modo directo: ahí valdría para toda
/// la placa.
fn follow_jrgb(report: &mut Report) {
    let first = ZONES
        .iter()
        .find(|z| !z.argb && report[z.at] != DIRECT && !decode(report, z).is_off());
    let source: [u8; 10] = match first {
        Some(z) if report[z.at] == 0 => {
            report[COMMON..COMMON + 10].copy_from_slice(&FACTORY_COMMON);
            return;
        }
        Some(z) => std::array::from_fn(|i| report[z.at + i]),
        None => DARK,
    };
    let common = &mut report[COMMON..COMMON + 10];
    common[..4].copy_from_slice(&source[..4]);
    common[4] &= 0x7f;
    common[5..8].copy_from_slice(&source[5..8]);
    common[8] = (common[8] | 0x01) & 0xcf;
    common[9] = 0;
}

/// Quita el modo directo de la zona común, con los valores que lleva en modo normal.
fn leave_direct(report: &mut Report) {
    report[COMMON..COMMON + 10].copy_from_slice(&FACTORY_COMMON);
    follow_jrgb(report);
}

pub struct Msi<P> {
    port: P,
    serial: String,
    may_have_written: bool,
    /// Luces que se envían la próxima vez aunque ya se vean como se pide.
    resend: Vec<String>,
}

impl<P: HidPort> Msi<P> {
    /// Comprueba que la placa es admitida; no escribe nada.
    pub fn open(port: P, serial: &str) -> Result<Self, LightError> {
        if model(serial).is_none_or(|m| m < OLDEST_MODEL) {
            return Err(LightError::WrongDevice(format!(
                "modelo de placa no admitido (número de serie «{serial}»)"
            )));
        }
        let mut msi = Self {
            port,
            serial: serial.to_string(),
            may_have_written: false,
            resend: Vec::new(),
        };
        msi.report()?;
        Ok(msi)
    }

    fn report(&mut self) -> Result<Report, LightError> {
        // Holgado, para notar un informe más largo de lo esperado.
        let mut buf = [0; 256];
        buf[0] = REPORT_ID;
        let len = self.port.get_feature(REPORT_ID, &mut buf)?;
        if len != LEN || buf[0] != REPORT_ID {
            return Err(LightError::WrongDevice(format!(
                "la placa responde con un informe de {len} bytes en vez de {LEN}"
            )));
        }
        let mut report = [0; LEN];
        report.copy_from_slice(&buf[..LEN]);
        Ok(report)
    }
}

impl<P: HidPort> Driver for Msi<P> {
    fn read(&mut self) -> Result<Vec<LightState>, LightError> {
        Ok(states(&self.report()?))
    }

    fn apply(&mut self, changes: &[(String, Look)]) -> Result<Vec<LightState>, LightError> {
        self.may_have_written = false;
        let resend = mem::take(&mut self.resend);
        let mut old = self.report()?;
        let lights = states(&old);
        let mut plan = fit_all(&lights, changes)?;
        plan.retain(|(i, want)| {
            resend.contains(&lights[*i].key) || !matches(&old, &ZONES[*i], want, &lights[*i])
        });
        if plan.is_empty() {
            return Ok(lights);
        }
        if old[COMMON] == DIRECT {
            let kept = |(i, want): &(usize, Look)| want.effect == lights[*i].look.effect;
            if plan.iter().any(kept) {
                return Err(LightError::Explained(
                    "La controla otro programa y así no se puede guardar. Elige otro efecto."
                        .into(),
                ));
            }
            // También en lo leído: los dos envíos se guardan, y volvería a él al encender el PC.
            leave_direct(&mut old);
        }

        let mut new = old;
        for (i, want) in &plan {
            encode(&mut new, &ZONES[*i], want);
        }
        if plan.iter().any(|(i, _)| !ZONES[*i].argb) {
            follow_jrgb(&mut new);
        }
        old[SAVE] = 1;
        new[SAVE] = 1;
        self.may_have_written = true;
        self.port.send_feature(&old)?;
        self.port.send_feature(&new)?;

        // Ya se ha escrito: ningún fallo puede decir que no se ha cambiado nada.
        let mut error = LightError::NotVerified;
        for _ in 0..5 {
            self.port.settle(Duration::from_millis(100));
            error = match self.report() {
                Ok(got)
                    if plan
                        .iter()
                        .all(|(i, want)| matches(&got, &ZONES[*i], want, &lights[*i])) =>
                {
                    return Ok(states(&got));
                }
                Ok(_) | Err(LightError::WrongDevice(_)) => LightError::NotVerified,
                // Cada pregunta más a una placa muda detendría la app otro rato.
                Err(LightError::NotResponding) => return Err(LightError::NotResponding),
                Err(other) => other,
            };
        }
        Err(error)
    }

    fn resend(&mut self, keys: &[String]) {
        self.resend = keys.to_vec();
    }

    fn may_have_written(&self) -> bool {
        self.may_have_written
    }

    fn backup(&mut self) -> Result<(String, Vec<u8>), LightError> {
        // El número de serie viene del aparato: que no pueda salirse de la carpeta.
        let serial: String = self
            .serial
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        let report = self.report()?;
        Ok((format!("placa-{serial}.bin"), report.to_vec()))
    }
}
