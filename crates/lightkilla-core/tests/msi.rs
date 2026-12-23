//! Placa MSI simulada: guarda los 185 bytes y obedece como la real.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use lightkilla_core::{
    Driver, HidPort, LightError, LightState, Look, Msi, OFF, Rgb, knows_connectors,
};

const ON: &[u8] = include_bytes!("../../../docs/estado-original-2026-12-21/placa-encendida.bin");
const DARK: &[u8] = include_bytes!("../../../docs/estado-original-2026-12-21/placa-apagada.bin");
const BOOTED: &[u8] =
    include_bytes!("../../../docs/estado-original-2026-12-21/placa-tras-apagado-completo.bin");
const SERIAL: &str = "7E2700000000";
const ZONES: [(&str, usize, bool); 4] = [
    ("jrgb1", 1, false),
    ("jrgb2", 134, false),
    ("jargb1", 31, true),
    ("jargb2", 42, true),
];
/// Modo, identificador, admite color, admite velocidad, vale en JRGB.
const TABLE: [(u8, &str, bool, bool, bool); 21] = [
    (1, "static", true, false, true),
    (2, "breathing", true, true, true),
    (3, "flashing", true, true, true),
    (4, "double-flashing", true, true, true),
    (5, "lightning", true, true, true),
    (0, "factory", false, false, true),
    (7, "meteor", true, true, false),
    (15, "color-ring", false, true, false),
    (16, "planetary", false, true, false),
    (17, "double-meteor", false, true, false),
    (18, "energy", false, true, false),
    (19, "blink", true, true, false),
    (20, "clock", false, true, false),
    (21, "color-pulse", true, true, false),
    (22, "color-shift", false, true, false),
    (23, "color-wave", true, true, false),
    (24, "marquee", true, true, false),
    (26, "rainbow-wave", false, true, false),
    (27, "visor", true, true, false),
    (36, "stack", true, true, false),
    (38, "fire", false, true, false),
];

#[derive(Default)]
struct Board {
    report: Vec<u8>,
    sent: Vec<Vec<u8>>,
    ignore: bool,
    short: bool,
    reads: usize,
    /// Lecturas (contando desde 1) que fallan, y cómo.
    failing: Vec<usize>,
    failing_short: bool,
    /// Mensajes, de cualquier clase, que contesta antes de quedarse muda.
    answers: Option<usize>,
}

impl Board {
    fn answer(&mut self) -> Result<(), LightError> {
        match &mut self.answers {
            Some(0) => return Err(LightError::NotResponding),
            Some(left) => *left -= 1,
            None => {}
        }
        Ok(())
    }
}

#[derive(Clone)]
struct FakeBoard(Arc<Mutex<Board>>);

impl FakeBoard {
    fn new(report: &[u8]) -> Self {
        Self(Arc::new(Mutex::new(Board {
            report: report.to_vec(),
            ..Board::default()
        })))
    }

    fn state(&self) -> MutexGuard<'_, Board> {
        self.0.lock().unwrap()
    }

    fn open(&self) -> Msi<FakeBoard> {
        Msi::open(self.clone(), SERIAL).unwrap()
    }
}

impl HidPort for FakeBoard {
    fn get_feature(&mut self, id: u8, buf: &mut [u8]) -> Result<usize, LightError> {
        assert_eq!(id, 0x52);
        let mut board = self.state();
        board.reads += 1;
        board.answer()?;
        let fails = board.failing.contains(&board.reads);
        if fails && !board.failing_short {
            return Err(LightError::Io("fallo simulado".into()));
        }
        let len = if board.short || fails { 162 } else { 185 };
        buf[..len].copy_from_slice(&board.report[..len]);
        Ok(len)
    }

    fn send_feature(&mut self, data: &[u8]) -> Result<(), LightError> {
        let mut board = self.state();
        board.sent.push(data.to_vec());
        board.answer()?;
        if !board.ignore {
            board.report = data.to_vec();
            board.report[184] = 0;
        }
        Ok(())
    }

    fn settle(&mut self, _: Duration) {}
}

fn look(effect: &str, color: (u8, u8, u8)) -> Look {
    Look {
        effect: effect.into(),
        color: Rgb {
            r: color.0,
            g: color.1,
            b: color.2,
        },
        brightness: 70,
        speed: 50,
        length: 30,
    }
}

fn change(key: &str, look: Look) -> (String, Look) {
    (key.into(), look)
}

fn find<'a>(states: &'a [LightState], key: &str) -> &'a LightState {
    states.iter().find(|s| s.key == key).unwrap()
}

#[test]
fn lee_los_tres_estados_reales() {
    for (report, effect) in [(ON, "factory"), (DARK, OFF), (BOOTED, OFF)] {
        let board = FakeBoard::new(report);
        let states = board.open().read().unwrap();
        let keys: Vec<_> = states.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["jrgb1", "jrgb2", "jargb1", "jargb2"]);
        assert!(states.iter().all(|s| s.look.effect == effect), "{effect}");
        assert!(states.iter().all(|s| s.look.brightness > 0));
        assert!(board.state().sent.is_empty());
    }
}

#[test]
fn las_jrgb_solo_ofrecen_efectos_simples() {
    let states = FakeBoard::new(ON).open().read().unwrap();
    for (key, _, argb) in ZONES {
        let state = find(&states, key);
        let got: Vec<_> = state
            .effects
            .iter()
            .map(|e| (e.id.as_str(), e.color, e.brightness, e.speed))
            .collect();
        let want: Vec<_> = TABLE
            .iter()
            .filter(|row| argb || row.4)
            .map(|&(_, id, color, speed, _)| (id, color, id != "factory", speed))
            .collect();
        assert_eq!(got, want, "{key}");
        let max = match key {
            "jargb1" => 200,
            "jargb2" => 240,
            _ => 0,
        };
        assert_eq!(state.max_length, max, "{key}");
        assert_eq!((state.brightness_step, state.speed_step), (10, 50));
    }
}

/// Otro programa puede haber puesto más de los que se ofrecen.
#[test]
fn el_numero_de_led_que_ya_habia_no_se_recorta() {
    for (key, at) in [("jargb1", 31), ("jargb2", 42)] {
        for leds in [240, 250] {
            let board = FakeBoard::new(ON);
            board.state().report[at + 10] = leds;
            let mut msi = board.open();
            let light = find(&msi.read().unwrap(), key).clone();
            assert_eq!((light.look.length, light.max_length), (leds, leds), "{key}");
            let green = Look {
                length: light.look.length,
                ..look("static", (0, 255, 0))
            };
            msi.apply(&[change(key, green)]).unwrap();
            assert_eq!(board.state().report[at + 10], leds, "{key}");
        }
    }
}

#[test]
fn escribe_cada_efecto_de_la_tabla() {
    for (key, at, argb) in ZONES {
        for (mode, id, color, speed, jrgb) in TABLE {
            if id == "factory" || !(argb || jrgb) {
                continue;
            }
            let board = FakeBoard::new(DARK);
            let mut msi = board.open();
            let want = look(id, (0, 0x80, 0xff));
            let states = msi.apply(&[change(key, want.clone())]).unwrap();

            // Sin color propio se conserva el leído, que apagada es blanco.
            let [r, g, b] = if color { [0, 0x80, 0xff] } else { [255; 3] };
            // La velocidad que no se admite se conserva: apagada es 0.
            let level = (7 << 2) | u8::from(speed);
            let flags = if color { 0x80 } else { 0 };
            let mut bytes = vec![mode, r, g, b, level, r, g, b, flags, 0];
            if argb {
                bytes.push(30);
            }
            assert_eq!(
                board.state().report[at..at + bytes.len()],
                bytes,
                "{key} {id}"
            );

            let got = &find(&states, key).look;
            assert_eq!(got, &find(&msi.read().unwrap(), key).look);
            assert_eq!(got.effect, id);
            assert_eq!(got.brightness, 70);
            if color {
                assert_eq!(got.color, want.color);
            }
            if speed {
                assert_eq!(got.speed, 50);
            }
            if argb {
                assert_eq!(got.length, 30);
            }
        }
    }
}

#[test]
fn apagar_y_fabrica_usan_los_bytes_comprobados() {
    for (start, id, bytes, led) in [
        (ON, OFF, [1, 0, 0, 0, 0x20, 0, 0, 0, 0, 0], 0x78),
        (
            DARK,
            "factory",
            [0, 255, 0, 0, 0x2a, 255, 0, 0, 0x80, 0],
            0x64,
        ),
    ] {
        let board = FakeBoard::new(start);
        let changes: Vec<_> = ZONES
            .iter()
            .map(|&(key, ..)| change(key, look(id, (9, 9, 9))))
            .collect();
        let states = board.open().apply(&changes).unwrap();
        assert!(states.iter().all(|s| s.look.effect == id));
        for (_, at, argb) in ZONES {
            assert_eq!(board.state().report[at..at + 10], bytes);
            if argb {
                assert_eq!(board.state().report[at + 10], led);
            }
        }
    }
}

#[test]
fn cambiar_una_zona_no_toca_las_demas() {
    for (key, at, argb) in ZONES {
        let board = FakeBoard::new(ON);
        board
            .open()
            .apply(&[change(key, look("static", (0, 255, 0)))])
            .unwrap();
        let report = board.state().report.clone();
        let zone = at..at + if argb { 11 } else { 10 };
        for i in 0..185 {
            let allowed = zone.contains(&i) || (!argb && (74..=83).contains(&i));
            assert!(allowed || report[i] == ON[i], "{key}: byte {i}");
        }
    }
}

#[test]
fn zona_comun_sigue_a_la_primera_jrgb_encendida() {
    let red = look("static", (255, 0, 0));
    let blue = look("static", (0, 0, 255));
    let dark = look(OFF, (0, 0, 0));
    for (first, second, want) in [
        (&red, &dark, [1, 255, 0, 0, 0x28, 255, 0, 0, 0x81, 0]),
        (&dark, &blue, [1, 0, 0, 255, 0x28, 0, 0, 255, 0x81, 0]),
        (&dark, &dark, [1, 0, 0, 0, 0x28, 0, 0, 0, 0x81, 0]),
    ] {
        let board = FakeBoard::new(ON);
        board
            .open()
            .apply(&[
                change("jrgb1", first.clone()),
                change("jrgb2", second.clone()),
            ])
            .unwrap();
        assert_eq!(board.state().report[74..84], want);
    }
    // Con la primera encendida en «fábrica» vuelven los bytes originales.
    let board = FakeBoard::new(DARK);
    board
        .open()
        .apply(&[change("jrgb1", look("factory", (0, 0, 0)))])
        .unwrap();
    assert_eq!(board.state().report[74..84], ON[74..84]);
}

#[test]
fn efecto_desconocido_se_ensena_y_se_conserva() {
    let mut report = ON.to_vec();
    report[31] = 30;
    let board = FakeBoard::new(&report);
    let mut msi = board.open();
    let states = msi.read().unwrap();
    let state = find(&states, "jargb1");
    assert_eq!(state.look.effect, "fx-30");
    let effect = state.effects.iter().find(|e| e.id == "fx-30").unwrap();
    assert_eq!(effect.name, "Efecto n.º 30");
    let kept = state.look.clone();

    msi.apply(&[change("jargb1", kept.clone())]).unwrap();
    assert!(board.state().sent.is_empty());

    msi.apply(&[
        change("jargb1", kept),
        change("jargb2", look("static", (0, 255, 0))),
    ])
    .unwrap();
    assert_eq!(board.state().report[31..42], report[31..42]);
}

/// Otro programa ha manejado las luces LED a LED y se ha cerrado sin salir de ese modo: siguen
/// encendidas aunque cada zona diga que es negra.
fn left_direct() -> Vec<u8> {
    let mut report = DARK.to_vec();
    report[74..84].copy_from_slice(&[0x25, 0, 0, 0, 0xa9, 0, 0, 0, 0xbf, 0]);
    report
}

#[test]
fn en_modo_directo_ninguna_zona_parece_apagada() {
    let board = FakeBoard::new(&left_direct());
    for state in board.open().read().unwrap() {
        assert_eq!(state.look.effect, "fx-37", "{}", state.key);
        let effect = state.effects.last().unwrap();
        assert_eq!(effect.id, "fx-37");
        assert_eq!(effect.name, "Controlada por otro programa");
    }
    // Una sola zona también puede estar así.
    let mut report = ON.to_vec();
    report[31] = 0x25;
    let states = FakeBoard::new(&report).open().read().unwrap();
    let name = |key| find(&states, key).effects.last().unwrap().name.clone();
    assert_eq!(name("jargb1"), "Controlada por otro programa");
    assert_eq!(find(&states, "jargb2").look.effect, "factory");
}

/// Los dos envíos se guardan: con el modo directo en uno, la placa podría volver a él al encenderse.
#[test]
fn cualquier_cambio_saca_a_la_placa_del_modo_directo() {
    let green = || look("static", (0, 255, 0));
    let dark = [1, 0, 0, 0, 0x28, 0, 0, 0, 0x81, 0];
    let all_off = ZONES.map(|(key, ..)| change(key, look(OFF, (0, 0, 0))));
    // Además de la zona común, pueden llevarlo las demás.
    for marked in [&[][..], &[1], &[31, 42]] {
        let mut start = left_direct();
        for &at in marked {
            start[at] = 0x25;
        }
        for (changes, common) in [
            (all_off.to_vec(), dark),
            (vec![change("jargb1", green())], dark),
            (
                vec![change("jrgb2", green())],
                [1, 0, 255, 0, 0x28, 0, 255, 0, 0x81, 0],
            ),
        ] {
            let board = FakeBoard::new(&start);
            let states = board.open().apply(&changes).unwrap();
            for (key, want) in &changes {
                assert_eq!(find(&states, key).look.effect, want.effect, "{key}");
            }
            let state = board.state();
            assert_eq!(state.sent.len(), 2);
            assert_eq!(state.sent[0][74..84], dark);
            assert_eq!(state.sent[1][74..84], common);
            // Fuera de la zona común y de lo pedido, los dos llevan lo leído.
            let zones = |i| (74..84).contains(&i) || i == 184;
            assert!((0..185).all(|i| zones(i) || state.sent[0][i] == start[i]));
        }
    }
}

/// En una sola JRGB no afecta a las demás luces; en la zona común, sí.
#[test]
fn una_jrgb_en_modo_directo_no_lo_pasa_a_la_zona_comun() {
    let mut report = DARK.to_vec();
    report[1] = 0x25;
    for (effect, mode) in [("static", 1), (OFF, 1), ("breathing", 2)] {
        let board = FakeBoard::new(&report);
        board.state().report[134] = 2;
        let change = change("jrgb2", look(effect, (0, 255, 0)));
        board.open().apply(&[change]).unwrap();
        assert_eq!(board.state().report[74], mode, "{effect}");
        assert_eq!(board.state().report[1], 0x25, "{effect}");
    }
}

/// Conservarlo no es escribirlo: no se sabe qué hay encendido, y guardarlo lo dejaría así.
#[test]
fn el_modo_directo_no_se_guarda() {
    let board = FakeBoard::new(&left_direct());
    let mut msi = board.open();
    let kept = || [change("jargb1", look("fx-37", (0, 0, 0)))];
    msi.apply(&kept()).unwrap();
    assert!(board.state().sent.is_empty());
    msi.resend(&["jargb1".into()]);
    assert!(matches!(msi.apply(&kept()), Err(LightError::Explained(_))));
    assert!(board.state().sent.is_empty() && !msi.may_have_written());
}

#[test]
fn brillo_cero_cuenta_como_apagada() {
    let mut report = ON.to_vec();
    report[31] = 26;
    report[35] = 1;
    let states = FakeBoard::new(&report).open().read().unwrap();
    let got = &find(&states, "jargb1").look;
    assert_eq!((got.effect.as_str(), got.brightness), (OFF, 100));
}

#[test]
fn envia_lo_leido_y_despues_lo_nuevo() {
    let board = FakeBoard::new(ON);
    board
        .open()
        .apply(&[change("jargb1", look("static", (0, 255, 0)))])
        .unwrap();
    let state = board.state();
    assert_eq!(state.sent.len(), 2);
    assert!(state.sent.iter().all(|r| r.len() == 185 && r[184] == 1));
    assert_eq!(state.sent[0][..184], ON[..184]);
    assert_eq!(state.sent[1][31], 1);
}

#[test]
fn varias_zonas_en_una_sola_escritura() {
    let board = FakeBoard::new(ON);
    let changes: Vec<_> = ZONES
        .iter()
        .map(|&(key, ..)| change(key, look("static", (0, 255, 0))))
        .collect();
    board.open().apply(&changes).unwrap();
    assert_eq!(board.state().sent.len(), 2);
}

#[test]
fn ya_estaba_asi_no_escribe() {
    for report in [ON, DARK, BOOTED] {
        let board = FakeBoard::new(report);
        let mut msi = board.open();
        let changes: Vec<_> = msi
            .read()
            .unwrap()
            .into_iter()
            .map(|s| (s.key, s.look))
            .collect();
        msi.apply(&changes).unwrap();
        assert!(board.state().sent.is_empty());
    }
}

#[test]
fn lo_que_fallo_se_reenvia_una_vez_aunque_se_vea_igual() {
    let board = FakeBoard::new(ON);
    let mut msi = board.open();
    let same = |msi: &mut Msi<FakeBoard>| {
        let lights = msi.read().unwrap();
        vec![change("jargb1", find(&lights, "jargb1").look.clone())]
    };
    let changes = same(&mut msi);
    msi.resend(&["jargb1".into()]);
    msi.apply(&changes).unwrap();
    {
        let state = board.state();
        assert_eq!(state.sent.len(), 2);
        assert!(state.sent.iter().all(|r| r[184] == 1));
        assert_eq!(state.report[..184], ON[..184]);
    }
    msi.apply(&changes).unwrap();
    // Otra luz pendiente no hace enviar esta.
    msi.resend(&["jrgb1".into()]);
    msi.apply(&changes).unwrap();
    assert_eq!(board.state().sent.len(), 2);
}

#[test]
fn modelo_antiguo_o_serie_ilegible_no_se_abre() {
    for serial in ["7C9121000000", "xyz", "", "+7E2", "7Dñ3"] {
        let board = FakeBoard::new(ON);
        let got = Msi::open(board.clone(), serial);
        assert!(matches!(got, Err(LightError::WrongDevice(_))), "{serial}");
        assert!(board.state().sent.is_empty());
    }
    assert!(Msi::open(FakeBoard::new(ON), "7D0300000000").is_ok());
}

#[test]
fn informe_corto_no_escribe() {
    let board = FakeBoard::new(ON);
    board.state().short = true;
    let got = Msi::open(board.clone(), SERIAL);
    assert!(matches!(got, Err(LightError::WrongDevice(_))));

    board.state().short = false;
    let mut msi = board.open();
    board.state().short = true;
    let got = msi.apply(&[change("jargb1", look("static", (0, 255, 0)))]);
    assert!(matches!(got, Err(LightError::WrongDevice(_))));
    assert!(board.state().sent.is_empty());
}

#[test]
fn si_no_obedece_es_error() {
    let board = FakeBoard::new(ON);
    let mut msi = board.open();
    board.state().ignore = true;
    let before = board.state().reads;
    let got = msi.apply(&[change("jargb1", look("static", (0, 255, 0)))]);
    assert_eq!(got, Err(LightError::NotVerified));
    assert_eq!(board.state().reads - before, 6, "la de antes y 5 más");
}

#[test]
fn fallo_al_releer_no_dice_que_no_ha_cambiado() {
    for short in [false, true] {
        // La lectura 1 es la de abrir y la 2 la de antes de escribir.
        for (failing, ok) in [(vec![3, 4], true), ((3..=7).collect(), false)] {
            let board = FakeBoard::new(ON);
            let mut msi = board.open();
            board.state().failing = failing;
            board.state().failing_short = short;
            let got = msi.apply(&[change("jargb1", look("static", (0, 255, 0)))]);
            match got {
                Ok(_) => assert!(ok),
                Err(LightError::Io(_) | LightError::NotVerified) => assert!(!ok),
                Err(other) => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn si_deja_de_contestar_a_mitad_es_un_error() {
    let board = FakeBoard::new(ON);
    board.state().answers = Some(0);
    let got = Msi::open(board, SERIAL);
    assert!(matches!(got, Err(LightError::NotResponding)));

    // Lo que contesta: nada, la lectura de antes, el primer envío y los dos.
    for (answers, sent, reads) in [(0, 0, 1), (1, 1, 1), (2, 2, 1), (3, 2, 2)] {
        let board = FakeBoard::new(ON);
        let mut msi = board.open();
        board.state().answers = Some(answers);
        board.state().reads = 0;
        let got = msi.apply(&[change("jargb1", look("static", (0, 255, 0)))]);
        assert_eq!(got, Err(LightError::NotResponding), "{answers}");
        assert_eq!(msi.may_have_written(), answers > 0, "{answers}");
        // No se le pregunta más: cada vez detendría la app otro rato.
        let state = board.state();
        assert_eq!((state.sent.len(), state.reads), (sent, reads), "{answers}");
    }
}

#[test]
fn efecto_o_luz_ajenos_no_escriben() {
    let good = change("jargb1", look("static", (0, 255, 0)));
    for (bad, error) in [
        (
            change("jrgb1", look("meteor", (0, 0, 0))),
            LightError::UnknownEffect("meteor".into()),
        ),
        (
            change("nada", look(OFF, (0, 0, 0))),
            LightError::UnknownLight("nada".into()),
        ),
    ] {
        let board = FakeBoard::new(ON);
        assert_eq!(board.open().apply(&[good.clone(), bad]), Err(error));
        assert!(board.state().sent.is_empty());
    }
}

#[test]
fn se_sabe_si_ha_podido_escribir_algo() {
    let board = FakeBoard::new(ON);
    let mut msi = board.open();
    assert!(msi.apply(&[change("nada", look(OFF, (0, 0, 0)))]).is_err());
    assert!(!msi.may_have_written());
    board.state().ignore = true;
    let green = || [change("jargb1", look("static", (0, 255, 0)))];
    assert_eq!(msi.apply(&green()), Err(LightError::NotVerified));
    assert!(msi.may_have_written());
    // La siguiente no llega a escribir: la marca es de cada cambio.
    let next = board.state().reads + 1;
    board.state().failing = vec![next];
    assert!(msi.apply(&green()).is_err());
    assert!(!msi.may_have_written());
}

#[test]
fn copia_de_seguridad() {
    let board = FakeBoard::new(ON);
    let (name, bytes) = board.open().backup().unwrap();
    assert_eq!(name, "placa-7E2700000000.bin");
    assert_eq!(bytes, ON);
    assert!(board.state().sent.is_empty());
}

/// La MAG Z790 TOMAHAWK MAX WIFI (7E25) se admite, pero tiene un JRGB y tres JARGB.
#[test]
fn solo_se_dan_por_sabidos_los_conectores_de_los_modelos_comprobados() {
    for serial in [SERIAL, "7E1200000000", "7E3000000000"] {
        assert!(knows_connectors(serial), "{serial}");
    }
    assert!(Msi::open(FakeBoard::new(ON), "7E2523022001").is_ok());
    for serial in ["7E2523022001", "7E2800000000", "7D0300000000", "", "+E27"] {
        assert!(!knows_connectors(serial), "{serial}");
    }
}
