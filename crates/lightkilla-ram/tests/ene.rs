//! Módulos ENE simulados: cada uno con su ranura, su dirección y sus registros.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Duration;

use lightkilla_core::ram::{RamCause, RamRequest, ram_light};
use lightkilla_core::settings::RamModule;
use lightkilla_core::{Look, OFF, Rgb};
use lightkilla_ram::ene::{BusError, RamAddr, Smbus, run};

const VERSION: &[u8; 15] = b"AUDA0-E6K5-0101";
const APPLY: Event = Event::Write(0x71, 0x80A0, 0x01);
const SAVE: Event = Event::Write(0x71, 0x80A0, 0xAA);
const AFTER_APPLY: Event = Event::Settle(20);
const AFTER_SAVE: Event = Event::Settle(100);
const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const BLUE: Rgb = Rgb { r: 0, g: 0, b: 255 };

type Registers = BTreeMap<u16, u8>;

struct Module {
    slot: u8,
    address: u8,
    /// Lo escrito, que es lo que se lee.
    registers: Registers,
    /// Lo que hace la luz: lo que había escrito al aplicar.
    applied: Registers,
    /// Lo que queda tras un apagado: lo que había aplicado al guardar.
    saved: Registers,
    selected: u16,
    obeys: bool,
}

impl Module {
    /// Recién leído: fijo, rojo, 2 LED.
    fn new(slot: u8, address: u8) -> Self {
        let mut registers = Registers::new();
        registers.extend((0x1000..).zip(VERSION.iter().copied()));
        registers.insert(0x1C02, 2);
        registers.extend((0x8020..).zip([0, 1, 0, 0]));
        registers.extend((0x8160..).zip([255, 0, 0].repeat(10)));
        Self {
            slot,
            address,
            applied: registers.clone(),
            saved: registers.clone(),
            registers,
            selected: 0,
            obeys: true,
        }
    }

    fn with(mut self, values: &[(u16, u8)]) -> Self {
        self.registers.extend(values.iter().copied());
        self.applied = self.registers.clone();
        self.saved = self.registers.clone();
        self
    }

    fn write(&mut self, value: u8) {
        if !self.obeys {
            return;
        }
        match (self.selected, value) {
            (0x80A0, 0x01) => self.applied = self.registers.clone(),
            (0x80A0, 0xAA) => self.saved = self.applied.clone(),
            (0x80A0, _) => panic!("acción {value:#04x}"),
            _ => drop(self.registers.insert(self.selected, value)),
        }
        if self.selected == 0x80F9 && self.registers[&0x80F8] == self.slot {
            self.address = value >> 1;
        }
    }

    fn colors(&self, leds: u16) -> Vec<u8> {
        (0x8160..0x8160 + 3 * leds)
            .map(|r| self.registers[&r])
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    /// Dirección, registro y valor de cada dato escrito.
    Write(u8, u16, u8),
    /// Espera, en milisegundos.
    Settle(u64),
}

#[derive(Default)]
struct FakeBus {
    modules: Vec<Module>,
    /// Otros aparatos: contestan siempre este valor y aceptan cualquier escritura.
    others: BTreeMap<u8, u8>,
    events: Vec<Event>,
    /// Direcciones a las que se ha enviado algo, aunque sea elegir un registro.
    touched: Vec<u8>,
    /// De ellas, las que no tenían ningún módulo en ese momento.
    astray: Vec<u8>,
    /// Falla una vez, sin llegar al módulo, al escribir este dato.
    fail_write: Option<(u8, u16, u8)>,
    /// Falla una vez, al enviar algo por esta vez (contando desde 1), y si le llega al módulo.
    fail_send: Option<(usize, bool)>,
    /// Falla siempre al preguntar si hay alguien en esta dirección.
    fail_probe: Option<u8>,
    /// Falla siempre al leer este registro de esta dirección.
    fail_read: Option<(u8, u16)>,
    /// No contesta nunca a esta orden de lectura en esta dirección.
    refuse: Option<(u8, u8)>,
}

impl FakeBus {
    fn new(modules: Vec<Module>) -> Self {
        Self {
            modules,
            ..Self::default()
        }
    }

    /// Los dos módulos de este PC, ya repartidos.
    fn pair() -> Self {
        Self::new(vec![Module::new(1, 0x71), Module::new(3, 0x73)])
    }

    fn at(&mut self, a: RamAddr) -> impl Iterator<Item = &mut Module> {
        let address = u8::from(a);
        self.modules
            .iter_mut()
            .filter(move |m| m.address == address)
    }

    /// Lo que contestan todos a la vez en una dirección: en el bus, un 0 tapa un 1.
    fn answer(&mut self, a: RamAddr, of: impl Fn(&Module) -> u8) -> Result<u8, BusError> {
        let other = self.others.get(&u8::from(a)).copied();
        let answers: Vec<u8> = self.at(a).map(|m| of(m)).chain(other).collect();
        answers
            .into_iter()
            .reduce(|x, y| x & y)
            .ok_or(BusError::NoAnswer)
    }

    fn set(&mut self, modules: &[RamModule]) -> (RamCause, Vec<RamModule>) {
        run(self, &RamRequest::Set(modules.to_vec()), &|| false)
    }

    fn read(&mut self) -> (RamCause, Vec<RamModule>) {
        run(self, &RamRequest::Read, &|| false)
    }

    fn addresses(&self) -> Vec<u8> {
        self.modules.iter().map(|m| m.address).collect()
    }

    fn writes(&self) -> Vec<(u8, u16, u8)> {
        let writes = self.events.iter().filter_map(|e| match *e {
            Event::Write(a, r, v) => Some((a, r, v)),
            Event::Settle(_) => None,
        });
        writes.collect()
    }

    /// Lo que pasa al apagar el PC del todo: queda lo guardado y todos vuelven a 0x77.
    fn power_cycle(&mut self) {
        for module in &mut self.modules {
            module.registers = module.saved.clone();
            module.applied = module.saved.clone();
            module.address = 0x77;
        }
    }

    /// Envía algo a una dirección, sea elegir un registro o escribir un dato.
    fn send(&mut self, a: RamAddr, deliver: impl Fn(&mut Module)) -> Result<(), BusError> {
        self.touched.push(a.into());
        let failure = self.fail_send.filter(|f| f.0 == self.touched.len());
        if let Some((_, false)) = failure {
            return Err(BusError::Failed);
        }
        if self.at(a).next().is_none() {
            self.astray.push(a.into());
            let other = self.others.contains_key(&u8::from(a));
            return if other {
                Ok(())
            } else {
                Err(BusError::NoAnswer)
            };
        }
        self.at(a).for_each(deliver);
        failure.map_or(Ok(()), |_| Err(BusError::Failed))
    }
}

impl Smbus for FakeBus {
    fn read_byte(&mut self, a: RamAddr) -> Result<u8, BusError> {
        if self.fail_probe == Some(a.into()) {
            return Err(BusError::Failed);
        }
        self.answer(a, |_| 0)
    }

    fn read_data(&mut self, a: RamAddr, cmd: u8) -> Result<u8, BusError> {
        if self.refuse == Some((a.into(), cmd)) {
            return Err(BusError::NoAnswer);
        }
        if let Some((address, register)) = self.fail_read
            && self
                .at(a)
                .any(|m| (m.address, m.selected) == (address, register))
        {
            return Err(BusError::Failed);
        }
        self.answer(a, |m| match cmd {
            0xA0..=0xAF => cmd - 0xA0,
            0x81 => m.registers.get(&m.selected).copied().unwrap_or(0),
            _ => panic!("orden de lectura {cmd:#04x}"),
        })
    }

    fn write_data(&mut self, a: RamAddr, cmd: u8, v: u8) -> Result<(), BusError> {
        assert_eq!(cmd, 0x01, "orden de escritura");
        let selected = self.at(a).next().map(|m| m.selected);
        if let Some(register) = selected {
            let write = (u8::from(a), register, v);
            if self.fail_write == Some(write) {
                self.fail_write = None;
                return Err(BusError::Failed);
            }
            self.events.push(Event::Write(write.0, register, v));
        }
        self.send(a, |m| m.write(v))
    }

    fn write_word(&mut self, a: RamAddr, cmd: u8, v: u16) -> Result<(), BusError> {
        assert_eq!(cmd, 0x00, "orden de elegir registro");
        self.send(a, |m| m.selected = v.swap_bytes())
    }

    fn settle(&mut self, d: Duration) {
        self.events.push(Event::Settle(d.as_millis() as u64));
    }
}

fn wish(module: u8, effect: &str, color: Rgb, brightness: u8, speed: u8) -> RamModule {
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

/// Como están los módulos de `Module::new`; sin velocidad, el registro a 0 es la más rápida.
fn red(module: u8) -> RamModule {
    wish(module, "static", RED, 100, 100)
}

#[test]
fn direcciones_fuera_de_rango_no_existen() {
    for address in 0..=u8::MAX {
        let valid = (0x70..=0x77).contains(&address);
        assert_eq!(RamAddr::try_from(address).is_ok(), valid, "{address:#04x}");
    }
}

#[test]
fn lee_sin_escribir_datos() {
    let mut bus = FakeBus::pair();
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71), red(0x73)]));
    assert_eq!(bus.events, []);
}

#[test]
fn reparte_tras_un_apagado_completo() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x77), Module::new(3, 0x77)]);
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71), red(0x73)]));
    assert_eq!(bus.addresses(), [0x71, 0x73]);
    assert_eq!(
        bus.writes(),
        [
            (0x77, 0x80F8, 0),
            (0x77, 0x80F9, 0xE0),
            (0x77, 0x80F8, 1),
            (0x77, 0x80F9, 0xE2),
            (0x77, 0x80F8, 2),
            (0x77, 0x80F9, 0xE4),
            (0x77, 0x80F8, 3),
            (0x77, 0x80F9, 0xE6),
        ],
        "al quedar libre 0x77 no se sigue"
    );
}

#[test]
fn tambien_reparte_antes_de_poner() {
    let mut bus = FakeBus::pair();
    bus.power_cycle();
    let blue = wish(0x73, "static", BLUE, 100, 0);
    let expected = (RamCause::Ok, vec![blue.clone()]);
    assert_eq!(bus.set(std::slice::from_ref(&blue)), expected);
    assert_eq!(bus.modules[0].colors(1), [255, 0, 0]);
    assert_eq!(bus.modules[1].colors(1), [0, 255, 0]);
}

#[test]
fn no_pisa_una_direccion_ocupada() {
    let mut bus = FakeBus::new(vec![
        Module::new(6, 0x70),
        Module::new(0, 0x77),
        Module::new(1, 0x77),
    ]);
    bus.others.insert(0x72, 0xFF);
    assert_eq!(bus.read().0, RamCause::Ok);
    assert_eq!(bus.addresses(), [0x70, 0x71, 0x73]);
    assert!(!bus.touched.contains(&0x72));
}

#[test]
fn sin_direcciones_libres_se_para() {
    let mut bus = FakeBus::new(vec![Module::new(0, 0x77), Module::new(5, 0x77)]);
    for address in 0x71..=0x76 {
        bus.others.insert(address, 0xFF);
    }
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x70), red(0x77)]));
    assert_eq!(bus.writes(), [(0x77, 0x80F8, 0), (0x77, 0x80F9, 0xE0)]);
}

#[test]
fn un_aparato_ajeno_en_0x77_no_recibe_nada_cuando_se_va_el_modulo() {
    // Contesta 0xFF: mientras el módulo sigue ahí, no se nota.
    let mut bus = FakeBus::new(vec![Module::new(1, 0x77)]);
    bus.others.insert(0x77, 0xFF);
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71)]));
    assert_eq!(bus.addresses(), [0x71]);
    assert_eq!(bus.astray, Vec::<u8>::new());
    assert_eq!(
        bus.writes(),
        [
            (0x77, 0x80F8, 0),
            (0x77, 0x80F9, 0xE0),
            (0x77, 0x80F8, 1),
            (0x77, 0x80F9, 0xE2),
        ]
    );
}

#[test]
fn si_no_se_sabe_si_esta_libre_no_se_reparte() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x77)]);
    bus.fail_probe = Some(0x70);
    assert_eq!(bus.read(), (RamCause::Bus, vec![]));
    assert_eq!(bus.writes(), []);
}

#[test]
fn no_reparte_si_0x77_no_es_ene() {
    let mut bus = FakeBus::default();
    bus.others.insert(0x77, 0x00);
    assert_eq!(bus.read(), (RamCause::WrongDevice, vec![]));
    assert!(bus.touched.is_empty(), "ni siquiera se elige un registro");
}

#[test]
fn no_reparte_si_0x77_es_de_otra_version() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x77).with(&[(0x1000, b'X')])]);
    assert_eq!(bus.read(), (RamCause::WrongDevice, vec![]));
    assert_eq!(bus.writes(), []);
}

#[test]
fn version_ajena_no_escribe() {
    for (register, &value) in (0x1000..).zip(VERSION) {
        let odd = Module::new(3, 0x73).with(&[(register, value + 1)]);
        let mut bus = FakeBus::new(vec![Module::new(1, 0x71), odd]);
        let blue = [0x71, 0x73].map(|m| wish(m, "static", BLUE, 100, 0));
        let result = bus.set(&blue);
        assert_eq!(result, (RamCause::WrongDevice, vec![]), "{register:#x}");
        assert_eq!(bus.writes(), []);
        assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71)]), "se ignora");
    }
}

#[test]
fn el_ultimo_registro_de_la_version_no_se_mira() {
    for value in 0..=u8::MAX {
        let module = Module::new(1, 0x71).with(&[(0x100F, value)]);
        let mut bus = FakeBus::new(vec![module]);
        assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71)]), "{value}");
    }
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71)]);
    bus.fail_read = Some((0x71, 0x100F));
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71)]), "ni se lee");
}

#[test]
fn un_aparato_ajeno_no_se_toca() {
    let mut bus = FakeBus::pair();
    bus.others.insert(0x74, 0x00);
    bus.others.insert(0x75, 0xFF);
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71), red(0x73)]));
    let blue = [0x71, 0x74].map(|m| wish(m, "static", BLUE, 100, 0));
    assert_eq!(bus.set(&blue), (RamCause::WrongDevice, vec![]));
    assert_eq!(bus.writes(), []);
    assert!(bus.touched.iter().all(|a| [0x71, 0x73].contains(a)));
}

#[test]
fn quien_no_conoce_la_firma_es_ajeno_pero_un_modulo_a_medias_es_un_fallo() {
    let mut bus = FakeBus::pair();
    bus.refuse = Some((0x71, 0xA0));
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x73)]));
    assert_eq!(bus.set(&[red(0x71)]), (RamCause::WrongDevice, vec![]));
    for command in [0xA5, 0x81] {
        bus.refuse = Some((0x71, command));
        assert_eq!(bus.read(), (RamCause::Bus, vec![]));
        assert_eq!(bus.set(&[red(0x71)]), (RamCause::Bus, vec![]));
    }
    assert_eq!(bus.writes(), []);
}

#[test]
fn sin_modulos() {
    let mut bus = FakeBus::default();
    assert_eq!(bus.read(), (RamCause::NotFound, vec![]));
    assert!(bus.touched.is_empty());
}

#[test]
fn un_fallo_del_bus_no_es_un_hueco() {
    let mut bus = FakeBus::pair();
    bus.fail_probe = Some(0x73);
    assert_eq!(bus.read(), (RamCause::Bus, vec![red(0x71)]));
    let blue = [0x71, 0x73].map(|m| wish(m, "static", BLUE, 100, 0));
    assert_eq!(bus.set(&blue), (RamCause::Bus, vec![]));
    assert_eq!(bus.writes(), []);
}

#[test]
fn modulo_pedido_que_no_esta() {
    let mut bus = FakeBus::pair();
    let blue = [0x71, 0x72].map(|m| wish(m, "static", BLUE, 100, 0));
    assert_eq!(bus.set(&blue), (RamCause::NotFound, vec![]));
    assert_eq!(bus.writes(), []);
}

#[test]
fn escribe_cada_efecto() {
    #[rustfmt::skip]
    let table = [
        (0, OFF, false, false),
        (1, "static", true, false),
        (2, "breathing", true, true),
        (3, "flashing", true, true),
        (4, "spectrum", false, true),
        (5, "rainbow", false, true),
        (7, "chase-fade", true, true),
        (9, "chase", true, true),
        (13, "flicker", false, true),
    ];
    let color = Rgb { r: 255, g: 1, b: 2 };
    for (mode, id, has_color, has_speed) in table {
        for (speed, register) in [(0, 4), (25, 3), (50, 2), (75, 1), (100, 0)] {
            // En modo directo, ningún efecto está ya puesto.
            let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&[(0x8020, 1)])]);
            let want = wish(0x71, id, color, 100, speed);
            let result = bus.set(std::slice::from_ref(&want));
            assert_eq!(result, (RamCause::Ok, vec![want.clone()]), "{id}");

            let mut expected = Vec::new();
            if has_color {
                for (register, value) in (0x8160..).zip([255, 2, 1, 255, 2, 1]) {
                    expected.push(Event::Write(0x71, register, value));
                }
                expected.extend([APPLY, AFTER_APPLY]);
            }
            expected.extend([
                Event::Write(0x71, 0x8021, mode),
                Event::Write(0x71, 0x8022, register),
                Event::Write(0x71, 0x8023, 0),
                APPLY,
                AFTER_APPLY,
                Event::Write(0x71, 0x8020, 0),
                APPLY,
                AFTER_APPLY,
                SAVE,
                AFTER_SAVE,
            ]);
            assert_eq!(bus.events, expected, "{id}");
            assert_eq!(bus.modules[0].saved, bus.modules[0].registers);

            let read = bus.read().1.remove(0).look;
            assert_eq!(read.effect, id);
            if has_color {
                assert_eq!((read.color, read.brightness), (color, 100), "{id}");
            }
            if has_speed {
                assert_eq!(read.speed, speed, "{id}");
            }
        }
    }
}

#[test]
fn escribe_todos_los_led() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&[(0x1C02, 10)])]);
    assert_eq!(
        bus.set(&[wish(0x71, "static", BLUE, 100, 0)]).0,
        RamCause::Ok
    );
    assert_eq!(bus.modules[0].colors(10), [0, 255, 0].repeat(10));
    let last = bus
        .writes()
        .iter()
        .map(|w| w.1)
        .filter(|r| *r < 0x8200)
        .max();
    assert_eq!(last, Some(0x817D));
}

#[test]
fn brillo_multiplica_el_color() {
    let mut bus = FakeBus::pair();
    let orange = Rgb {
        r: 255,
        g: 128,
        b: 0,
    };
    let want = wish(0x71, "static", orange, 50, 0);
    let result = bus.set(std::slice::from_ref(&want));
    assert_eq!(result, (RamCause::Ok, vec![want]));
    assert_eq!(bus.modules[0].colors(2), [0x80, 0x00, 0x40].repeat(2));
}

#[test]
fn cada_brillo_se_lee_como_se_pidio() {
    let mut bus = FakeBus::pair();
    for brightness in (10..=100).step_by(10) {
        let want = wish(0x71, "breathing", BLUE, brightness, 75);
        assert_eq!(bus.set(std::slice::from_ref(&want)).0, RamCause::Ok);
        assert_eq!(bus.read().1[0], want);
    }
}

#[test]
fn con_poco_brillo_devuelve_el_color_pedido() {
    let mut bus = FakeBus::pair();
    let want = wish(0x71, "static", Rgb { r: 255, g: 3, b: 2 }, 10, 0);
    let result = bus.set(std::slice::from_ref(&want));
    assert_eq!(result, (RamCause::Ok, vec![want.clone()]));
    assert_ne!(bus.read().1[0].look.color, want.look.color);
}

/// Lo que se lee de un módulo en 0x71 con esos registros.
fn look_of(registers: &[(u16, u8)]) -> RamModule {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(registers)]);
    let (cause, mut modules) = bus.read();
    assert_eq!((cause, modules.len()), (RamCause::Ok, 1));
    modules.remove(0)
}

#[test]
fn lectura_deduce_brillo_y_color() {
    let orange = Rgb {
        r: 255,
        g: 128,
        b: 0,
    };
    let both =
        |[r, b, g]: [u8; 3]| -> Vec<(u16, u8)> { (0x8160..).zip([r, b, g, r, b, g]).collect() };
    let half = both([0x80, 0x00, 0x40]);
    assert_eq!(look_of(&half), wish(0x71, "static", orange, 50, 100));
    let dim = both([0x03, 0x00, 0x00]);
    assert_eq!(look_of(&dim), wish(0x71, "static", RED, 10, 100));
}

#[test]
fn lectura_de_un_modulo_a_oscuras() {
    let black: Vec<(u16, u8)> = (0x8160..0x8166).map(|register| (register, 0)).collect();
    let off = [&black[..], &[(0x8021, 0)]].concat();
    assert_eq!(look_of(&off), wish(0x71, OFF, Rgb::WHITE, 100, 100));
    // Encendido en negro: el brillo mínimo, para que cualquier cambio se note.
    assert_eq!(look_of(&black), wish(0x71, "static", Rgb::WHITE, 10, 100));
}

#[test]
fn lectura_de_la_velocidad() {
    for (register, speed) in [(0, 100), (1, 75), (3, 25), (4, 0), (200, 0)] {
        let read = look_of(&[(0x8021, 5), (0x8022, register)]);
        assert_eq!(
            (read.look.effect.as_str(), read.look.speed),
            ("rainbow", speed)
        );
    }
}

/// Si contara como el color del primero, pedir ese color no cambiaría nada.
#[test]
fn varios_colores_no_son_el_del_primer_led() {
    let mixed = [(0x8163, 0), (0x8164, 255)];
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&mixed)]);
    let read = bus.read().1.remove(0);
    assert_eq!(read, wish(0x71, "fx-mixed", RED, 100, 100));
    let light = ram_light(&read);
    assert_eq!(light.effects.last().unwrap().name, "Varios colores");
    assert_eq!(light.fit(&read.look), Ok(read.look.clone()));

    assert_eq!(bus.set(&[red(0x71)]).0, RamCause::Ok);
    assert_eq!(bus.modules[0].colors(2), [255, 0, 0, 255, 0, 0]);
    assert_eq!(bus.read(), (RamCause::Ok, vec![red(0x71)]));

    // El tercer LED no existe, y en los demás efectos se mira solo el primero.
    assert_eq!(look_of(&[(0x8166, 0)]), red(0x71));
    let breathing = look_of(&[&mixed[..], &[(0x8021, 2)]].concat());
    assert_eq!(breathing, wish(0x71, "breathing", RED, 100, 100));
}

#[test]
fn modo_directo_o_desconocido() {
    #[rustfmt::skip]
    let cases = [
        (0, 6, "fx-6"), (0, 200, "fx-200"), (1, 0, "fx-0"), (1, 1, "fx-1"), (255, 5, "fx-5"),
    ];
    for (direct, mode, id) in cases {
        let odd = look_of(&[(0x8020, direct), (0x8021, mode)]);
        assert_eq!(odd.look.effect, id);
        assert_eq!(ram_light(&odd).fit(&odd.look), Ok(odd.look.clone()));
    }
}

#[test]
fn salir_del_modo_directo_no_es_dejarlo_como_estaba() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&[(0x8020, 1)])]);
    assert_eq!(bus.set(&[red(0x71)]).0, RamCause::Ok);
    assert_eq!(bus.modules[0].saved[&0x8020], 0);
}

#[test]
fn ya_estaba_asi_solo_guarda() {
    // Lo que el efecto no admite no cuenta: da igual cómo esté.
    let off = [(0x8021, 0), (0x8022, 2), (0x8023, 1), (0x8160, 9)];
    let rainbow = [(0x8021, 5), (0x8022, 2), (0x8160, 9)];
    for (registers, want) in [
        (&[][..], red(0x71)),
        (&[(0x8022, 3), (0x8023, 1)], red(0x71)),
        (&off, wish(0x71, OFF, Rgb::WHITE, 100, 0)),
        (&rainbow, wish(0x71, "rainbow", Rgb::WHITE, 100, 50)),
    ] {
        let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(registers)]);
        let result = bus.set(std::slice::from_ref(&want));
        assert_eq!(result, (RamCause::Ok, vec![want]));
        assert_eq!(bus.events, [APPLY, AFTER_APPLY, SAVE, AFTER_SAVE]);
    }
}

#[test]
fn un_solo_led_distinto_ya_cuenta() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&[(0x8165, 1)])]);
    assert_eq!(bus.set(&[red(0x71)]).0, RamCause::Ok);
    assert_eq!(bus.modules[0].saved[&0x8165], 0);
}

#[test]
fn reintento_tras_fallo_al_guardar() {
    let mut bus = FakeBus::pair();
    bus.fail_write = Some((0x71, 0x80A0, 0xAA));
    let blue = [wish(0x71, "static", BLUE, 100, 0)];
    assert_eq!(bus.set(&blue), (RamCause::Bus, vec![]));
    assert_eq!(bus.modules[0].saved[&0x8160], 255, "sin guardar");
    bus.events.clear();
    assert_eq!(bus.set(&blue), (RamCause::Ok, blue.to_vec()));
    assert_eq!(bus.events, [APPLY, AFTER_APPLY, SAVE, AFTER_SAVE]);
    bus.power_cycle();
    bus.read();
    assert_eq!(bus.modules[0].colors(1), [0, 255, 0]);
}

#[test]
fn reintento_tras_un_fallo_en_cualquier_escritura() {
    let blue = [0, 255, 0, 0, 255, 0];
    let with_blue = |values: &[(u16, u8)]| -> Vec<(u16, u8)> {
        let colors = (0x8160..).zip(blue);
        values.iter().copied().chain(colors).collect()
    };
    // Cómo estaba, qué se pide y qué debe quedar aplicado y guardado.
    for (before, want, after) in [
        (
            vec![],
            wish(0x71, "static", BLUE, 100, 0),
            with_blue(&[(0x8020, 0), (0x8021, 1)]),
        ),
        (
            vec![(0x8020, 1), (0x8022, 4), (0x8023, 1)],
            wish(0x71, "breathing", BLUE, 100, 100),
            with_blue(&[(0x8020, 0), (0x8021, 2), (0x8022, 0), (0x8023, 0)]),
        ),
        (
            vec![],
            wish(0x71, "rainbow", RED, 100, 50),
            vec![(0x8020, 0), (0x8021, 5), (0x8022, 2), (0x8023, 0)],
        ),
        (
            vec![],
            wish(0x71, OFF, RED, 100, 0),
            vec![(0x8020, 0), (0x8021, 0)],
        ),
    ] {
        for arrives in [false, true] {
            let mut failures = 0;
            for send in 1.. {
                let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&before)]);
                bus.fail_send = Some((send, arrives));
                let first = bus.set(std::slice::from_ref(&want));
                if first.0 == RamCause::Ok {
                    // Ya no quedan envíos en los que fallar.
                    break;
                }
                failures += 1;
                assert_eq!(first, (RamCause::Bus, vec![]));
                let second = bus.set(std::slice::from_ref(&want));
                let case = format!("{} con fallo en {send} ({arrives})", want.look.effect);
                assert_eq!(second, (RamCause::Ok, vec![want.clone()]), "{case}");
                for &(register, value) in &after {
                    let module = &bus.modules[0];
                    let got = (module.applied[&register], module.saved[&register]);
                    assert_eq!(got, (value, value), "{case}: {register:#x}");
                }
            }
            // Apagar, el cambio más corto: 16 envíos para identificar, 14 para escribir y aplicar,
            // 2 para releer y 2 para guardar.
            assert!(failures >= 34, "{failures}");
        }
    }
}

#[test]
fn numero_de_led_imposible_no_escribe() {
    for leds in [0, 11, 255] {
        let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&[(0x1C02, leds)])]);
        let blue = [wish(0x71, "static", BLUE, 100, 0)];
        assert_eq!(bus.set(&blue), (RamCause::WrongDevice, vec![]));
        assert_eq!(bus.read(), (RamCause::WrongDevice, vec![]));
        assert_eq!(bus.writes(), []);
    }
}

#[test]
fn si_no_obedece_no_guarda() {
    let mut bus = FakeBus::pair();
    bus.modules[0].obeys = false;
    let blue = [0x71, 0x73].map(|m| wish(m, "static", BLUE, 100, 0));
    assert_eq!(bus.set(&blue), (RamCause::NotVerified, vec![]));
    assert!(bus.writes().iter().all(|w| w.2 != 0xAA));
    assert!(
        bus.writes().iter().all(|w| w.0 == 0x71),
        "no sigue con otro"
    );
}

#[test]
fn falla_el_segundo() {
    let blue = [0x71, 0x73].map(|m| wish(m, "static", BLUE, 100, 0));
    for write in [(0x73, 0x8161, 255), (0x73, 0x80A0, 1), (0x73, 0x80A0, 0xAA)] {
        let mut bus = FakeBus::pair();
        bus.fail_write = Some(write);
        assert_eq!(bus.set(&blue), (RamCause::Bus, vec![blue[0].clone()]));
        assert_eq!(bus.modules[1].saved[&0x8160], 255, "sin guardar");
    }
}

#[test]
fn si_no_se_puede_releer_no_guarda() {
    let mut bus = FakeBus::new(vec![Module::new(1, 0x71).with(&[(0x8021, 0)])]);
    bus.fail_read = Some((0x71, 0x8161));
    let blue = [wish(0x71, "static", BLUE, 100, 0)];
    assert_eq!(bus.set(&blue), (RamCause::Bus, vec![]));
    assert!(bus.writes().iter().all(|w| w.2 != 0xAA));
}

/// Deja que el tiempo se acabe tras `n` consultas.
fn after(n: usize) -> impl Fn() -> bool {
    let left = Cell::new(n);
    move || left.replace(left.get().saturating_sub(1)) == 0
}

#[test]
fn tiempo_agotado_no_empieza_otro() {
    let blue = [0x71, 0x73].map(|m| wish(m, "static", BLUE, 100, 0));
    let set = RamRequest::Set(blue.to_vec());
    let mut outcomes = Vec::new();
    for n in 0..6 {
        let mut bus = FakeBus::pair();
        let (cause, done) = run(&mut bus, &set, &after(n));
        for (i, module) in bus.modules.iter().enumerate() {
            // Cada módulo está entero y guardado, o sin tocar.
            let colors = if i < done.len() {
                [0, 255, 0]
            } else {
                [255, 0, 0]
            };
            assert_eq!(module.colors(2), colors.repeat(2), "{n}");
            assert_eq!(module.saved, module.registers, "{n}");
        }
        assert_eq!(cause == RamCause::Ok, done.len() == 2, "{n}");
        assert!([RamCause::Ok, RamCause::Timeout].contains(&cause), "{n}");
        outcomes.push(done.len());
    }
    assert_eq!(outcomes, [0, 0, 0, 1, 2, 2]);
}

#[test]
fn tiempo_agotado_al_leer() {
    let mut bus = FakeBus::pair();
    let result = run(&mut bus, &RamRequest::Read, &after(2));
    assert_eq!(result, (RamCause::Timeout, vec![red(0x71)]));
}

#[test]
fn lo_que_no_esta_en_la_tabla_no_llega_al_bus() {
    let odd = Rgb { r: 9, g: 9, b: 9 };
    for bad in [
        wish(0x71, "fx-6", odd, 100, 0),
        wish(0x71, "meteor", odd, 100, 0),
        wish(0x50, "static", odd, 100, 0),
        wish(0x78, "static", odd, 100, 0),
    ] {
        let mut bus = FakeBus::pair();
        bus.power_cycle();
        assert_eq!(bus.set(&[red(0x71), bad]), (RamCause::BadArgs, vec![]));
        assert_eq!((bus.touched.len(), bus.events.len()), (0, 0));
    }
}
