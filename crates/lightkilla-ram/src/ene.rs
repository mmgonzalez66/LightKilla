//! Protocolo de los módulos de RAM con controlador ENE.
//!
//! En el mismo bus están la identificación y la alimentación de los módulos: aquí no se puede
//! nombrar una dirección, un registro ni un valor que no sean los de estas luces.

use std::time::Duration;

use lightkilla_core::ram::{
    BRIGHTNESS_STEP, MIXED, RAM_EFFECTS, RamCause, RamEffect, RamRequest, SPEED_STEP, ram_effect,
    ram_light,
};
use lightkilla_core::settings::RamModule;
use lightkilla_core::{Look, Rgb};

/// Órdenes del bus: elegir registro, escribir en él y leerlo.
const SELECT: u8 = 0x00;
const WRITE: u8 = 0x01;
const READ: u8 = 0x81;
/// Las órdenes `0xA0`–`0xAF` devuelven 0 a 15 en un controlador ENE.
const SIGNATURE: u8 = 0xA0;

const VERSION_REGISTER: u16 = 0x1000;
/// Hay un registro más, que no se mira: no está comprobado qué contiene.
const VERSION: &[u8; 15] = b"AUDA0-E6K5-0101";
const LED_COUNT_REGISTER: u16 = 0x1C02;
const SLOT_REGISTER: u16 = 0x80F8;
const ADDRESS_REGISTER: u16 = 0x80F9;
const SLOTS: u8 = 8;

const APPLY: u8 = 0x01;
const SAVE: u8 = 0xAA;
const APPLY_WAIT: Duration = Duration::from_millis(20);
const SAVE_WAIT: Duration = Duration::from_millis(100);

/// De 0, la más rápida, a 4.
const SLOWEST: u8 = 4;

/// Dirección del bus donde puede haber un módulo: de `0x70` a `0x77`, ninguna otra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RamAddr(u8);

impl RamAddr {
    /// La dirección común en la que contestan todos tras un apagado completo.
    const SHARED: RamAddr = RamAddr(0x77);

    /// Las que se pueden asignar a un módulo.
    fn assignable() -> impl Iterator<Item = RamAddr> {
        (0x70..Self::SHARED.0).map(RamAddr)
    }
}

impl TryFrom<u8> for RamAddr {
    type Error = OutOfRange;

    fn try_from(address: u8) -> Result<Self, OutOfRange> {
        match address {
            0x70..=0x77 => Ok(Self(address)),
            _ => Err(OutOfRange),
        }
    }
}

impl From<RamAddr> for u8 {
    fn from(address: RamAddr) -> u8 {
        address.0
    }
}

/// La dirección no es de las luces de la RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutOfRange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusError {
    /// Nadie contesta en esa dirección.
    NoAnswer,
    /// La operación ha fallado: no se sabe si hay alguien.
    Failed,
}

impl From<BusError> for RamCause {
    fn from(_: BusError) -> RamCause {
        RamCause::Bus
    }
}

/// El bus de la RAM. Solo admite direcciones de luces.
pub trait Smbus {
    /// Un byte suelto, para saber si hay alguien.
    fn read_byte(&mut self, a: RamAddr) -> Result<u8, BusError>;
    fn read_data(&mut self, a: RamAddr, cmd: u8) -> Result<u8, BusError>;
    fn write_data(&mut self, a: RamAddr, cmd: u8, v: u8) -> Result<(), BusError>;
    fn write_word(&mut self, a: RamAddr, cmd: u8, v: u16) -> Result<(), BusError>;
    fn settle(&mut self, d: Duration);
}

/// Número de LED de un módulo: de 1 a 10.
#[derive(Clone, Copy)]
struct LedCount(u8);

impl LedCount {
    fn new(count: u8) -> Option<Self> {
        (1..=10).contains(&count).then_some(Self(count))
    }

    fn leds(self) -> impl Iterator<Item = Led> {
        (0..self.0).map(Led)
    }
}

/// Un LED que existe: solo sale de [`LedCount`].
#[derive(Clone, Copy)]
struct Led(u8);

/// Posición de cada componente dentro del color de un LED.
#[derive(Clone, Copy)]
enum Part {
    Red = 0,
    Blue = 1,
    Green = 2,
}

/// Los únicos registros que se escriben en un módulo identificado.
#[derive(Clone, Copy)]
enum Register {
    Direct,
    Mode,
    Speed,
    Direction,
    Color(Led, Part),
    /// Aplicar o guardar.
    Action,
}

impl Register {
    fn number(self) -> u16 {
        match self {
            Self::Direct => 0x8020,
            Self::Mode => 0x8021,
            Self::Speed => 0x8022,
            Self::Direction => 0x8023,
            Self::Color(Led(led), part) => 0x8160 + 3 * u16::from(led) + part as u16,
            Self::Action => 0x80A0,
        }
    }
}

fn select(bus: &mut dyn Smbus, a: RamAddr, register: u16) -> Result<(), BusError> {
    bus.write_word(a, SELECT, register.swap_bytes())
}

fn read_register(bus: &mut dyn Smbus, a: RamAddr, register: u16) -> Result<u8, BusError> {
    select(bus, a, register)?;
    bus.read_data(a, READ)
}

fn write(bus: &mut dyn Smbus, a: RamAddr, register: Register, value: u8) -> Result<(), BusError> {
    select(bus, a, register.number())?;
    bus.write_data(a, WRITE, value)
}

fn apply(bus: &mut dyn Smbus, a: RamAddr) -> Result<(), BusError> {
    write(bus, a, Register::Action, APPLY)?;
    bus.settle(APPLY_WAIT);
    Ok(())
}

fn save(bus: &mut dyn Smbus, a: RamAddr) -> Result<(), BusError> {
    write(bus, a, Register::Action, SAVE)?;
    bus.settle(SAVE_WAIT);
    Ok(())
}

/// ¿Hay alguien? Un fallo del bus no es un «no».
fn answers(bus: &mut dyn Smbus, a: RamAddr) -> Result<bool, BusError> {
    match bus.read_byte(a) {
        Ok(_) => Ok(true),
        Err(BusError::NoAnswer) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Solo lee: no elige ningún registro, por si es un aparato ajeno.
fn has_signature(bus: &mut dyn Smbus, a: RamAddr) -> Result<bool, BusError> {
    for want in 0..16 {
        match bus.read_data(a, SIGNATURE + want) {
            Ok(got) if got == want => {}
            Ok(_) => return Ok(false),
            // Está, pero no conoce la primera orden: es otra cosa.
            Err(BusError::NoAnswer) if want == 0 => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

fn is_known(bus: &mut dyn Smbus, a: RamAddr) -> Result<bool, BusError> {
    if !has_signature(bus, a)? {
        return Ok(false);
    }
    for (register, &want) in (VERSION_REGISTER..).zip(VERSION) {
        if read_register(bus, a, register)? != want {
            return Ok(false);
        }
    }
    Ok(true)
}

/// El número de LED si es un módulo conocido, o `None` si es otra cosa.
fn identify(bus: &mut dyn Smbus, a: RamAddr) -> Result<Option<LedCount>, BusError> {
    if !is_known(bus, a)? {
        return Ok(None);
    }
    Ok(LedCount::new(read_register(bus, a, LED_COUNT_REGISTER)?))
}

/// Manda el módulo de una ranura a otra dirección. Si la ranura está vacía no pasa nada.
fn assign(bus: &mut dyn Smbus, slot: u8, to: RamAddr) -> Result<(), BusError> {
    for (register, value) in [(SLOT_REGISTER, slot), (ADDRESS_REGISTER, to.0 << 1)] {
        select(bus, RamAddr::SHARED, register)?;
        bus.write_data(RamAddr::SHARED, WRITE, value)?;
    }
    bus.settle(APPLY_WAIT);
    Ok(())
}

fn in_time(expired: &dyn Fn() -> bool) -> Result<(), RamCause> {
    match expired() {
        true => Err(RamCause::Timeout),
        false => Ok(()),
    }
}

/// Reparte los módulos que siguen en la dirección común, como hace la placa: a cada ranura,
/// ocupada o no, la siguiente dirección libre.
fn spread_out(bus: &mut dyn Smbus, expired: &dyn Fn() -> bool) -> Result<(), RamCause> {
    let mut addresses = RamAddr::assignable();
    for slot in 0..SLOTS {
        // En cada vuelta: al mudarse un módulo puede quedar ahí un aparato ajeno que él tapaba.
        if !answers(bus, RamAddr::SHARED)? || !is_known(bus, RamAddr::SHARED)? {
            break;
        }
        in_time(expired)?;
        let free = loop {
            match addresses.next() {
                Some(a) if answers(bus, a)? => {}
                next => break next,
            }
        };
        let Some(free) = free else { break };
        assign(bus, slot, free)?;
    }
    Ok(())
}

/// Color a plena intensidad y brillo que dan esos bytes.
fn split_color(raw: Rgb, uses_color: bool) -> (Rgb, u8) {
    let max = u16::from(raw.r.max(raw.g).max(raw.b));
    let step = u16::from(BRIGHTNESS_STEP);
    let percent = match max {
        0 if !uses_color => 100,
        _ => ((max * 100 / step + 127) / 255 * step).clamp(step, 100),
    };
    (raw.vivid(), percent as u8)
}

fn read_look(bus: &mut dyn Smbus, a: RamAddr, leds: LedCount) -> Result<Look, BusError> {
    let mut read = |register: Register| read_register(bus, a, register.number());
    let direct = read(Register::Direct)? != 0;
    let mode = read(Register::Mode)?;
    let speed = read(Register::Speed)?;
    let mut color_of = |led| {
        Ok(Rgb {
            r: read(Register::Color(led, Part::Red))?,
            g: read(Register::Color(led, Part::Green))?,
            b: read(Register::Color(led, Part::Blue))?,
        })
    };
    let raw = color_of(Led(0))?;
    // En modo directo manda otro programa: el efecto no es el del registro de modo.
    let effect = RAM_EFFECTS.iter().find(|e| !direct && e.mode == mode);
    let (color, brightness) = split_color(raw, effect.is_some_and(|e| e.color));
    let mut id = effect.map_or_else(|| format!("fx-{mode}"), |e| e.id.into());
    // Solo en «Fijo»: en los demás no está comprobado que el módulo no toque esos registros.
    if id == "static" {
        for led in leds.leds().skip(1) {
            if color_of(led)? != raw {
                id = MIXED.into();
                break;
            }
        }
    }
    Ok(Look {
        effect: id,
        color,
        brightness,
        speed: SLOWEST.saturating_sub(speed) * SPEED_STEP,
        length: 0,
    })
}

/// Un cambio pedido, ya comprobado y ajustado a lo que el módulo admite.
struct Plan {
    address: RamAddr,
    effect: &'static RamEffect,
    module: RamModule,
}

impl Plan {
    fn new(want: &RamModule) -> Option<Self> {
        Some(Self {
            address: want.module.try_into().ok()?,
            effect: ram_effect(&want.look.effect)?,
            module: RamModule {
                module: want.module,
                look: ram_light(want).fit(&want.look).ok()?,
            },
        })
    }

    fn speed(&self) -> u8 {
        SLOWEST.saturating_sub(self.module.look.speed / SPEED_STEP)
    }

    /// Los registros de color, si el efecto lo usa.
    fn colors(&self, leds: LedCount) -> Vec<(Register, u8)> {
        if !self.effect.color {
            return vec![];
        }
        let look = &self.module.look;
        let Rgb { r, g, b } = look.color.scaled(look.brightness);
        leds.leds()
            .flat_map(|led| {
                [(Part::Red, r), (Part::Blue, b), (Part::Green, g)]
                    .map(|(part, value)| (Register::Color(led, part), value))
            })
            .collect()
    }

    /// ¿Tiene ya el módulo lo pedido? Solo cuenta lo que el efecto admite.
    fn is_done(&self, bus: &mut dyn Smbus, leds: LedCount) -> Result<bool, BusError> {
        let mut want = vec![(Register::Direct, 0), (Register::Mode, self.effect.mode)];
        if self.effect.speed {
            want.extend([(Register::Speed, self.speed()), (Register::Direction, 0)]);
        }
        want.extend(self.colors(leds));
        for (register, value) in want {
            if read_register(bus, self.address, register.number())? != value {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn write(&self, bus: &mut dyn Smbus, leds: LedCount) -> Result<(), BusError> {
        let a = self.address;
        let colors = self.colors(leds);
        if !colors.is_empty() {
            for (register, value) in colors {
                write(bus, a, register, value)?;
            }
            apply(bus, a)?;
        }
        write(bus, a, Register::Mode, self.effect.mode)?;
        write(bus, a, Register::Speed, self.speed())?;
        write(bus, a, Register::Direction, 0)?;
        apply(bus, a)?;
        write(bus, a, Register::Direct, 0)?;
        apply(bus, a)
    }

    fn carry_out(&self, bus: &mut dyn Smbus, leds: LedCount) -> Result<(), RamCause> {
        if self.is_done(bus, leds)? {
            // Puede estar escrito pero sin aplicar ni guardar, por un intento anterior que falló.
            apply(bus, self.address)?;
        } else {
            self.write(bus, leds)?;
            if !self.is_done(bus, leds)? {
                return Err(RamCause::NotVerified);
            }
        }
        Ok(save(bus, self.address)?)
    }
}

fn read_all(
    bus: &mut dyn Smbus,
    expired: &dyn Fn() -> bool,
    done: &mut Vec<RamModule>,
) -> Result<(), RamCause> {
    spread_out(bus, expired)?;
    let mut strangers = false;
    for a in RamAddr::assignable().chain([RamAddr::SHARED]) {
        in_time(expired)?;
        if !answers(bus, a)? {
            continue;
        }
        if let Some(leds) = identify(bus, a)? {
            done.push(RamModule {
                module: a.0,
                look: read_look(bus, a, leds)?,
            });
        } else {
            strangers = true;
        }
    }
    match (done.is_empty(), strangers) {
        (false, _) => Ok(()),
        (true, true) => Err(RamCause::WrongDevice),
        (true, false) => Err(RamCause::NotFound),
    }
}

fn set_all(
    bus: &mut dyn Smbus,
    wanted: &[RamModule],
    expired: &dyn Fn() -> bool,
    done: &mut Vec<RamModule>,
) -> Result<(), RamCause> {
    let plans: Option<Vec<Plan>> = wanted.iter().map(Plan::new).collect();
    let plans = plans.ok_or(RamCause::BadArgs)?;
    spread_out(bus, expired)?;
    // Todos identificados antes de escribir en el primero.
    let mut ready = Vec::new();
    for plan in plans {
        in_time(expired)?;
        if !answers(bus, plan.address)? {
            return Err(RamCause::NotFound);
        }
        let leds = identify(bus, plan.address)?.ok_or(RamCause::WrongDevice)?;
        ready.push((plan, leds));
    }
    for (plan, leds) in ready {
        in_time(expired)?;
        plan.carry_out(bus, leds)?;
        done.push(plan.module);
    }
    Ok(())
}

/// Atiende una petición. Devuelve también los módulos leídos o verificados antes de un fallo.
/// `expired` se consulta entre módulos, nunca a mitad de uno.
pub fn run(
    bus: &mut dyn Smbus,
    req: &RamRequest,
    expired: &dyn Fn() -> bool,
) -> (RamCause, Vec<RamModule>) {
    let mut done = Vec::new();
    let result = match req {
        RamRequest::Read => read_all(bus, expired, &mut done),
        RamRequest::Set(wanted) => set_all(bus, wanted, expired, &mut done),
    };
    (result.err().unwrap_or(RamCause::Ok), done)
}
