//! Luces de la RAM: sus efectos, lo que se pide a su servicio y lo que contesta. El protocolo del
//! bus está en `lightkilla-ram`.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::model::{Effect, LightState, Look, OFF, Rgb};
use crate::settings::RamModule;

/// Archivo donde el servicio deja el resultado, junto a su programa.
pub const REPORT_FILE: &str = "ram-estado.json";

/// Direcciones del bus en las que puede haber un módulo.
pub const RAM_ADDRESSES: RangeInclusive<u8> = 0x70..=0x77;

/// Porcentaje de cada paso de brillo y de velocidad.
pub const BRIGHTNESS_STEP: u8 = 10;
pub const SPEED_STEP: u8 = 25;

/// Un módulo en «Fijo» al que otro programa ha puesto un color distinto en cada LED.
pub const MIXED: &str = "fx-mixed";

/// Efecto de los módulos ENE.
#[derive(Debug)]
pub struct RamEffect {
    /// Valor del registro de modo.
    pub mode: u8,
    pub id: &'static str,
    pub name: &'static str,
    /// Admite color y, con él, brillo: no hay brillo propio, se multiplica el color.
    pub color: bool,
    pub speed: bool,
}

const fn effect(
    mode: u8,
    id: &'static str,
    name: &'static str,
    color: bool,
    speed: bool,
) -> RamEffect {
    RamEffect {
        mode,
        id,
        name,
        color,
        speed,
    }
}

/// Todo lo que se le puede pedir a un módulo.
pub static RAM_EFFECTS: [RamEffect; 9] = [
    effect(0, OFF, "Apagada", false, false),
    effect(1, "static", "Fijo", true, false),
    effect(2, "breathing", "Respiración", true, true),
    effect(3, "flashing", "Parpadeo", true, true),
    effect(4, "spectrum", "Ciclo de color", false, true),
    effect(5, "rainbow", "Arcoíris", false, true),
    effect(7, "chase-fade", "Persecución suave", true, true),
    effect(9, "chase", "Persecución", true, true),
    effect(13, "flicker", "Titileo", false, true),
];

/// ¿Dejan el módulo igual? Solo cuenta lo que usa el efecto.
pub fn same_ram_look(a: &Look, b: &Look) -> bool {
    let uses = |f: fn(&RamEffect) -> bool| ram_effect(&a.effect).is_some_and(f);
    a.effect == b.effect
        && (!uses(|e| e.color) || (a.color, a.brightness) == (b.color, b.brightness))
        && (!uses(|e| e.speed) || a.speed == b.speed)
}

pub fn ram_effect(id: &str) -> Option<&'static RamEffect> {
    RAM_EFFECTS.iter().find(|e| e.id == id)
}

/// Lo que se le puede pedir al servicio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RamRequest {
    Read,
    /// Módulos con el aspecto que deben tener.
    Set(Vec<RamModule>),
}

/// Cómo ha acabado una petición.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RamCause {
    Ok,
    BadArgs,
    /// El servicio no está en Archivos de programa.
    Unprotected,
    /// Falta PawnIO.
    DriverMissing,
    AccessDenied,
    /// Otro programa no suelta el bus.
    BusBusy,
    GameRunning,
    /// No contesta ningún módulo, o no contesta uno de los pedidos.
    NotFound,
    /// Contesta algo que no es un módulo conocido. No se ha cambiado ninguna luz.
    WrongDevice,
    /// El módulo no ha aceptado los valores; no se han guardado.
    NotVerified,
    /// Ha fallado la comunicación.
    Bus,
    Timeout,
}

/// Lo que el servicio deja en [`REPORT_FILE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RamReport {
    /// El de la petición, como lo escribe [`nonce_text`].
    pub nonce: String,
    pub cause: RamCause,
    /// Solo los módulos leídos o verificados, aunque la petición haya fallado después.
    pub modules: Vec<RamModule>,
}

/// El número de una petición: 16 cifras hexadecimales.
pub fn nonce_text(nonce: u64) -> String {
    format!("{nonce:016x}")
}

/// Las órdenes con las que se inicia el servicio para una petición.
pub fn to_args(nonce: u64, req: &RamRequest) -> Vec<String> {
    let nonce = nonce_text(nonce);
    match req {
        RamRequest::Read => vec!["leer".into(), nonce],
        RamRequest::Set(modules) => {
            let modules = modules.iter().map(|RamModule { module, look }| {
                let Rgb { r, g, b } = look.color;
                let (effect, brightness, speed) = (&look.effect, look.brightness, look.speed);
                format!("{module:02x}={effect},{r:02x}{g:02x}{b:02x},{brightness},{speed}")
            });
            ["poner".into(), nonce].into_iter().chain(modules).collect()
        }
    }
}

/// `71=static,ff0000,100,0`
fn parse_module(text: &str) -> Option<RamModule> {
    let (module, look) = text.split_once('=')?;
    let mut fields = look.split(',');
    let mut field = || fields.next();
    let look = Look {
        effect: ram_effect(field()?)?.id.into(),
        color: Rgb::try_from(format!("#{}", field()?)).ok()?,
        brightness: field()?.parse().ok()?,
        speed: field()?.parse().ok()?,
        length: 0,
    };
    let module = u8::from_str_radix(module, 16).ok()?;
    let valid = RAM_ADDRESSES.contains(&module)
        && (1..=100).contains(&look.brightness)
        && look.speed <= 100
        && fields.next().is_none();
    valid.then_some(RamModule { module, look })
}

/// Lee las órdenes que recibe el servicio. Lo puede iniciar cualquier programa y tiene todos los
/// permisos: solo vale la forma exacta que escribe [`to_args`].
pub fn parse_args(args: &[String]) -> Option<(u64, RamRequest)> {
    let [order, nonce, modules @ ..] = args else {
        return None;
    };
    let nonce = u64::from_str_radix(nonce, 16).ok()?;
    let req = match (order.as_str(), modules) {
        ("leer", []) => RamRequest::Read,
        ("poner", [_, ..]) => {
            let modules: Vec<RamModule> = modules
                .iter()
                .map(|m| parse_module(m))
                .collect::<Option<_>>()?;
            let distinct: BTreeSet<u8> = modules.iter().map(|m| m.module).collect();
            if distinct.len() != modules.len() {
                return None;
            }
            RamRequest::Set(modules)
        }
        _ => return None,
    };
    // Descarta otras maneras de escribir lo mismo: signos, ceros de más, mayúsculas…
    (args == to_args(nonce, &req)).then_some((nonce, req))
}

/// Un módulo de RAM como luz configurable.
pub fn ram_light(m: &RamModule) -> LightState {
    let mut effects: Vec<Effect> = RAM_EFFECTS
        .iter()
        .filter(|e| e.id != OFF)
        .map(|e| Effect {
            id: e.id.into(),
            name: e.name.into(),
            color: e.color,
            brightness: e.color,
            speed: e.speed,
        })
        .collect();
    // Uno que haya puesto otro programa se puede conservar, pero no ajustar.
    if let Some(number) = m.look.effect.strip_prefix("fx-") {
        effects.push(Effect {
            id: m.look.effect.clone(),
            name: match m.look.effect.as_str() {
                MIXED => "Varios colores".into(),
                _ => format!("Efecto n.º {number}"),
            },
            color: false,
            brightness: false,
            speed: false,
        });
    }
    LightState {
        key: format!("{:02x}", m.module),
        port: format!("Módulo 0x{:02X}", m.module),
        effects,
        brightness_step: BRIGHTNESS_STEP,
        speed_step: SPEED_STEP,
        max_length: 0,
        look: m.look.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };

    fn module(module: u8, effect: &str, color: Rgb, brightness: u8, speed: u8) -> RamModule {
        RamModule {
            module,
            look: Look {
                effect: effect.into(),
                color,
                brightness,
                speed,
                length: 0,
            },
        }
    }

    fn parse(line: &str) -> Option<(u64, RamRequest)> {
        let args: Vec<String> = line.split_whitespace().map(String::from).collect();
        parse_args(&args)
    }

    #[test]
    fn ordenes_exactas() {
        assert_eq!(
            to_args(0xff, &RamRequest::Read),
            ["leer", "00000000000000ff"]
        );
        let set = RamRequest::Set(vec![
            module(0x71, "static", RED, 100, 0),
            module(0x73, OFF, Rgb::WHITE, 100, 0),
        ]);
        assert_eq!(
            to_args(0xff, &set),
            [
                "poner",
                "00000000000000ff",
                "71=static,ff0000,100,0",
                "73=off,ffffff,100,0"
            ]
        );
    }

    #[test]
    fn ida_y_vuelta_de_las_peticiones() {
        let all = [
            module(0x70, "chase-fade", RED, 1, 100),
            module(0x71, "static", Rgb { r: 1, g: 2, b: 3 }, 100, 0),
            module(0x73, OFF, Rgb::WHITE, 100, 0),
            module(0x77, "rainbow", Rgb::WHITE, 50, 25),
        ];
        let sets = (1..=all.len()).map(|n| RamRequest::Set(all[..n].to_vec()));
        for request in sets.chain([RamRequest::Read]) {
            for nonce in [0, 0xff, u64::MAX] {
                let args = to_args(nonce, &request);
                assert_eq!(
                    parse_args(&args),
                    Some((nonce, request.clone())),
                    "{args:?}"
                );
            }
        }
    }

    #[test]
    fn solo_se_acepta_la_forma_exacta() {
        const N: &str = "00000000000000ff";
        let good = format!("poner {N} 71=static,ff0000,100,0");
        assert!(parse(&good).is_some());
        for bad in [
            String::new(),
            "leer".into(),
            "basura".into(),
            "leer 0000000000000ff".into(),
            "leer 000000000000000ff".into(),
            "leer +00000000000000f".into(),
            "leer 00000000000000FF".into(),
            "leer 00000000000000fg".into(),
            format!("leer {N} 71"),
            format!("LEER {N}"),
            format!("Poner {N} 71=static,ff0000,100,0"),
            format!("poner {N}"),
            format!("poner {N} 78=static,ff0000,100,0"),
            format!("poner {N} 6f=static,ff0000,100,0"),
            format!("poner {N} 50=static,ff0000,100,0"),
            format!("poner {N} 171=static,ff0000,100,0"),
            format!("poner {N} 71=static,ff0000,100,0 71=off,ffffff,100,0"),
            format!("poner {N} 71=meteor,ff0000,100,0"),
            format!("poner {N} 71=fx-6,ff0000,100,0"),
            format!("poner {N} 71=Static,ff0000,100,0"),
            format!("poner {N} 71=static,ff000,100,0"),
            format!("poner {N} 71=static,#ff0000,100,0"),
            format!("poner {N} 71=static,FF0000,100,0"),
            format!("poner {N} 71=static,ff0000,0,0"),
            format!("poner {N} 71=static,ff0000,101,0"),
            format!("poner {N} 71=static,ff0000,050,0"),
            format!("poner {N} 71=static,ff0000,+50,0"),
            format!("poner {N} 71=static,ff0000,100,101"),
            format!("poner {N} 71=static,ff0000,100,-1"),
            format!("poner {N} 71=static,ff0000,100,0,0"),
            format!("poner {N} 71=static,ff0000,100"),
            format!("poner {N} 71=static,ff0000,100,"),
            format!("poner {N} 71"),
            format!("poner {N} =static,ff0000,100,0"),
        ] {
            assert_eq!(parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn un_argumento_con_espacios_no_cuela_dos() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|a| (*a).into()).collect() };
        let joined = "00000000000000ff 71=static,ff0000,100,0";
        assert_eq!(parse_args(&args(&["poner", joined])), None);
        assert_eq!(parse_args(&args(&["leer 00000000000000ff"])), None);
        assert_eq!(parse_args(&args(&["leer", "00000000000000ff", ""])), None);
    }

    #[test]
    fn efectos_de_la_tabla_del_diseno() {
        #[rustfmt::skip]
        let table = [
            (0, "off", "Apagada", false, false),
            (1, "static", "Fijo", true, false),
            (2, "breathing", "Respiración", true, true),
            (3, "flashing", "Parpadeo", true, true),
            (4, "spectrum", "Ciclo de color", false, true),
            (5, "rainbow", "Arcoíris", false, true),
            (7, "chase-fade", "Persecución suave", true, true),
            (9, "chase", "Persecución", true, true),
            (13, "flicker", "Titileo", false, true),
        ];
        for (mode, id, name, color, speed) in table {
            let e = ram_effect(id).unwrap();
            assert_eq!(
                (e.mode, e.id, e.name, e.color, e.speed),
                (mode, id, name, color, speed)
            );
        }
        assert!(ram_effect("fx-6").is_none());
    }

    #[test]
    fn un_modulo_es_una_luz() {
        let red = module(0x71, "static", RED, 50, 0);
        let light = ram_light(&red);
        assert_eq!(
            (light.key.as_str(), light.port.as_str()),
            ("71", "Módulo 0x71")
        );
        assert_eq!(
            (light.brightness_step, light.speed_step, light.max_length),
            (10, 25, 0)
        );
        assert_eq!(light.look, red.look);
        let ids: Vec<&str> = light.effects.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "static",
                "breathing",
                "flashing",
                "spectrum",
                "rainbow",
                "chase-fade",
                "chase",
                "flicker"
            ]
        );
        for effect in &light.effects {
            assert_eq!(effect.color, effect.brightness, "{}", effect.id);
        }
        assert_eq!(ram_light(&module(0x77, OFF, RED, 100, 0)).key, "77");
    }

    #[test]
    fn un_efecto_desconocido_se_ensena_y_se_conserva() {
        let odd = module(0x73, "fx-6", RED, 100, 25);
        let light = ram_light(&odd);
        let effect = light.effects.last().unwrap();
        assert_eq!(
            (effect.id.as_str(), effect.name.as_str()),
            ("fx-6", "Efecto n.º 6")
        );
        assert!(!effect.color && !effect.brightness && !effect.speed);
        assert_eq!(light.fit(&odd.look), Ok(odd.look));
    }

    #[test]
    fn el_informe_en_json() {
        let report = RamReport {
            nonce: nonce_text(0xff),
            cause: RamCause::NotVerified,
            modules: vec![module(0x71, "static", RED, 50, 0)],
        };
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "nonce": "00000000000000ff",
                "cause": "notVerified",
                "modules": [{ "module": 0x71, "look": {
                    "effect": "static", "color": "#ff0000", "brightness": 50, "speed": 0, "length": 0
                } }]
            })
        );
        assert_eq!(serde_json::from_value::<RamReport>(json).unwrap(), report);
    }
}
