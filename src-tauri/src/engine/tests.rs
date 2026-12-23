use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, Scope};
use std::time::{Duration, Instant};

use lightkilla_core::detect::{Scan, Unopened};
use lightkilla_core::ram::{MIXED, RamCause};
use lightkilla_core::service::ServiceError;
use lightkilla_core::settings::{RamModule, Settings};
use lightkilla_core::testing::{Folder, READING, hold_briefly};
use lightkilla_core::{Driver, HidPort, LightState, Msi, OFF, Rgb};

use super::*;

const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const BLUE: Rgb = Rgb { r: 0, g: 0, b: 255 };
const BOARD: &str = "msi:1";
/// Lo que se le deja a algo que no tiene que esperar a nadie.
const LONG: Duration = Duration::from_secs(20);
/// Lo que se mira que algo siga esperando.
const SHORT: Duration = Duration::from_millis(100);

fn look(effect: &str, color: Rgb) -> Look {
    Look {
        effect: effect.into(),
        color,
        brightness: 100,
        speed: 50,
        length: 0,
    }
}

fn light(key: &str, look: Look) -> LightState {
    let effect = |id: &str, color| Effect {
        id: id.into(),
        name: id.into(),
        color,
        brightness: true,
        speed: !color,
    };
    LightState {
        key: key.into(),
        port: key.to_uppercase(),
        effects: vec![effect("static", true), effect("rainbow", false)],
        brightness_step: 10,
        speed_step: 50,
        max_length: 0,
        look,
    }
}

fn change(id: &str, look: Look) -> Change {
    Change {
        id: id.into(),
        look,
    }
}

fn off(id: &str) -> Change {
    change(id, look(OFF, Rgb::WHITE))
}

/// Un aparato simulado: conserva sus luces entre una búsqueda y otra.
#[derive(Clone)]
struct Device {
    id: &'static str,
    name: &'static str,
    lights: Vec<LightState>,
    copy: Vec<u8>,
    read_error: Option<LightError>,
    apply_error: Option<LightError>,
    /// El fallo llega con el cambio ya escrito, al guardarlo.
    written_on_error: bool,
    /// Tras el fallo no se puede leer.
    lost_on_error: bool,
}

#[derive(Debug, PartialEq)]
enum Call {
    /// Aparato y claves.
    Apply(&'static str, Vec<String>),
    /// Lo que se reenvía aunque ya se vea como se pide.
    Resend(&'static str, Vec<String>),
    Ram(RamRequest),
}

struct World {
    data: PathBuf,
    devices: Vec<Device>,
    unopened: Vec<Unopened>,
    /// Lo que la búsqueda ha visto y no se puede configurar.
    unsupported: Vec<String>,
    /// La búsqueda entera falla.
    search_error: Option<LightError>,
    host: RamHost,
    game: Option<&'static str>,
    modules: Vec<RamModule>,
    /// Cómo acaban las próximas peticiones y qué módulos vuelven. Sin nada, salen bien.
    answers: VecDeque<Result<(RamCause, Vec<u8>), LightError>>,
    calls: Vec<Call>,
    /// La copia de la placa que había al escribir en ella.
    copy_on_apply: Option<Vec<u8>>,
    /// Los módulos dudosos según el archivo de ajustes mientras trabajaba el servicio.
    unsure_on_ram: BTreeSet<u8>,
    /// Peticiones a la RAM sin contestar: la que se atiende y las que esperan.
    ram_requests: usize,
    /// Cada uno detiene a mitad un cambio de la placa o una lectura de la RAM: avisa de que ha
    /// empezado y espera a que se suelte.
    gates: VecDeque<(Sender<()>, Receiver<()>)>,
    /// El próximo cambio acaba en un pánico.
    panics: bool,
}

/// Algo detenido a mitad: puede acabar en cuanto se suelta esto, también si la prueba falla.
struct Held {
    started: Receiver<()>,
    _release: Sender<()>,
}

impl Held {
    fn wait_start(&self) {
        self.started.recv_timeout(LONG).expect("no ha empezado");
    }
}

#[derive(Clone)]
struct FakeHardware {
    world: Arc<Mutex<World>>,
    /// El servicio de la RAM atiende las peticiones de una en una.
    ram_service: Arc<Mutex<()>>,
}

impl FakeHardware {
    fn new(world: World) -> Self {
        Self {
            world: Arc::new(Mutex::new(world)),
            ram_service: Arc::default(),
        }
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    /// Lo que se ha pedido a los aparatos desde la última vez.
    fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.world().calls)
    }

    /// Detiene a mitad lo próximo que empiece.
    fn hold(&self) -> Held {
        let (start, started) = mpsc::channel();
        let (release, released) = mpsc::channel();
        self.world().gates.push_back((start, released));
        Held {
            started,
            _release: release,
        }
    }

    fn pause(&self) {
        let gate = self.world().gates.pop_front();
        if let Some((start, released)) = gate {
            let _ = start.send(());
            let _ = released.recv();
        }
        let panics = std::mem::take(&mut self.world().panics);
        assert!(!panics, "pánico provocado");
    }

    fn answer(&self, cause: RamCause, back: &[u8]) {
        self.world().answers.push_back(Ok((cause, back.to_vec())));
    }

    /// La próxima petición a la RAM falla sin informe.
    fn fail_ram(&self, error: LightError) {
        self.world().answers.push_back(Err(error));
    }

    /// Espera a que haya ese número de peticiones a la RAM sin contestar.
    fn wait_ram_requests(&self, count: usize) {
        let start = Instant::now();
        while self.world().ram_requests != count {
            assert!(start.elapsed() < LONG, "no hay {count} peticiones");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn serve_ram(&self, req: &RamRequest) -> Result<RamReport, LightError> {
        let _turn = self
            .ram_service
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut modules = {
            let mut world = self.world();
            world.calls.push(Call::Ram(req.clone()));
            world.unsure_on_ram = Settings::load(&world.data.join("settings.json"))
                .0
                .ram_unsure;
            match req {
                RamRequest::Read => world.modules.clone(),
                RamRequest::Set(modules) => modules.clone(),
            }
        };
        // Lo leído es de ahora, aunque tarde en llegar.
        if *req == RamRequest::Read {
            self.pause();
        }
        let mut world = self.world();
        let cause = match world.answers.pop_front() {
            Some(answer) => {
                let (cause, back) = answer?;
                modules.retain(|m| back.contains(&m.module));
                cause
            }
            None => RamCause::Ok,
        };
        if matches!(req, RamRequest::Set(_)) {
            for done in &modules {
                let mut known = world.modules.iter_mut();
                if let Some(known) = known.find(|m| m.module == done.module) {
                    known.clone_from(done);
                }
            }
        }
        Ok(RamReport {
            nonce: String::new(),
            cause,
            modules,
        })
    }
}

impl Hardware for FakeHardware {
    fn scan(&self) -> Scan {
        let world = self.world();
        let failure = world.search_error.clone();
        if failure.is_some() {
            return Scan {
                failure,
                ..Scan::default()
            };
        }
        let mute = |name| world.unopened.iter().any(|u| u.name == name);
        let opened = world.devices.iter().filter(|d| !mute(d.name));
        let found = opened.map(|d| Found {
            device_id: d.id.into(),
            kind: Kind::Board,
            name: d.name.into(),
            driver: Box::new(FakeDriver {
                hw: self.clone(),
                id: d.id,
                resend: vec![],
            }),
        });
        Scan {
            found: found.collect(),
            unopened: world.unopened.clone(),
            unsupported: world.unsupported.clone(),
            failure,
        }
    }

    fn ram_host(&self) -> RamHost {
        self.world().host
    }

    fn ram(&self, req: &RamRequest) -> Result<RamReport, LightError> {
        self.world().ram_requests += 1;
        let report = self.serve_ram(req);
        self.world().ram_requests -= 1;
        report
    }

    fn game(&self) -> Option<&'static str> {
        self.world().game
    }
}

struct FakeDriver {
    hw: FakeHardware,
    id: &'static str,
    resend: Vec<String>,
}

impl FakeDriver {
    fn device<T>(&self, f: impl FnOnce(&mut Device) -> T) -> T {
        let mut world = self.hw.world();
        f(world.devices.iter_mut().find(|d| d.id == self.id).unwrap())
    }
}

impl Driver for FakeDriver {
    fn read(&mut self) -> Result<Vec<LightState>, LightError> {
        self.device(|d| match &d.read_error {
            Some(error) => Err(error.clone()),
            None => Ok(d.lights.clone()),
        })
    }

    fn apply(&mut self, changes: &[(String, Look)]) -> Result<Vec<LightState>, LightError> {
        let resend = std::mem::take(&mut self.resend);
        let resent: Vec<String> = self.device(|d| {
            let same = |key: &String| {
                let light = d.lights.iter().find(|l| l.key == *key)?;
                let (_, want) = changes.iter().find(|(k, _)| k == key)?;
                light
                    .same(&light.fit(want).ok()?, &light.look)
                    .then_some(())
            };
            let resent = resend.iter().filter(|key| same(key).is_some());
            resent.cloned().collect()
        });
        {
            let mut world = self.hw.world();
            if !resent.is_empty() {
                world.calls.push(Call::Resend(self.id, resent));
            }
            let keys = changes.iter().map(|(key, _)| key.clone()).collect();
            world.calls.push(Call::Apply(self.id, keys));
            world.copy_on_apply = fs::read(world.data.join("copias").join("placa.bin")).ok();
        }
        self.hw.pause();
        self.device(|d| {
            if d.lost_on_error {
                d.read_error.clone_from(&d.apply_error);
            }
            if let Some(error) = d.apply_error.clone()
                && !d.written_on_error
            {
                return Err(error);
            }
            for (key, want) in changes {
                let light = d.lights.iter_mut().find(|l| &l.key == key).unwrap();
                light.look = light.fit(want)?;
            }
            match &d.apply_error {
                Some(error) => Err(error.clone()),
                None => Ok(d.lights.clone()),
            }
        })
    }

    fn resend(&mut self, keys: &[String]) {
        self.resend = keys.to_vec();
    }

    fn may_have_written(&self) -> bool {
        self.hw
            .world()
            .devices
            .iter()
            .any(|d| d.id == self.id && (d.apply_error.is_none() || d.written_on_error))
    }

    fn backup(&mut self) -> Result<(String, Vec<u8>), LightError> {
        Ok(self.device(|d| ("placa.bin".into(), d.copy.clone())))
    }
}

/// Un PC simulado con su carpeta de datos, que se borra al terminar.
struct Pc {
    hw: FakeHardware,
    engine: Engine<FakeHardware>,
    data: PathBuf,
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.data);
    }
}

fn data_dir(test: &str) -> PathBuf {
    let name = format!("lightkilla-motor-{test}-{}", std::process::id());
    let data = std::env::temp_dir().join(name);
    let _ = fs::remove_dir_all(&data);
    fs::create_dir_all(&data).unwrap();
    data
}

impl Pc {
    /// Placa con dos luces en rojo y dos módulos de RAM sin leer, el primero en rojo y el segundo
    /// apagado.
    fn new(test: &str) -> Self {
        let data = data_dir(test);
        let board = Device {
            id: BOARD,
            name: "Placa",
            lights: ["jrgb1", "jrgb2"]
                .map(|key| light(key, look("static", RED)))
                .into(),
            copy: vec![1, 2, 3],
            read_error: None,
            apply_error: None,
            written_on_error: false,
            lost_on_error: false,
        };
        let ram = |module, effect: &str| RamModule {
            module,
            look: look(effect, RED),
        };
        let hw = FakeHardware::new(World {
            data: data.clone(),
            devices: vec![board],
            unopened: vec![],
            unsupported: vec![],
            search_error: None,
            host: RamHost::Ready,
            game: None,
            modules: vec![ram(0x71, "static"), ram(0x73, OFF)],
            answers: VecDeque::new(),
            calls: vec![],
            copy_on_apply: None,
            unsure_on_ram: BTreeSet::new(),
            ram_requests: 0,
            gates: VecDeque::new(),
            panics: false,
        });
        let engine = Engine::new(hw.clone(), data.clone());
        Self { hw, engine, data }
    }

    /// Igual, con la RAM ya leída.
    fn with_ram(test: &str) -> Self {
        let pc = Self::new(test);
        assert_eq!(pc.engine.read_ram().errors, []);
        assert_eq!(pc.hw.calls(), [Call::Ram(RamRequest::Read)]);
        pc
    }

    /// Añade otra placa como la primera.
    fn add_board(&self) {
        let mut world = self.hw.world();
        let first = world.devices[0].clone();
        world.devices.push(Device {
            id: "msi:2",
            name: "Otra placa",
            ..first
        });
    }

    /// Cierra la app y la vuelve a abrir.
    fn restart(&mut self) {
        self.engine = Engine::new(self.hw.clone(), self.data.clone());
    }

    fn apply(&self, changes: Vec<Change>) -> ApplyResult {
        self.engine.apply_looks(changes).unwrap()
    }

    /// Empieza algo, llama a `meanwhile` con ello a medias y lo deja acabar.
    fn during<R: Send, T>(
        &self,
        action: impl FnOnce() -> R + Send,
        meanwhile: impl FnOnce() -> T,
    ) -> (thread::Result<R>, T) {
        thread::scope(|scope| {
            let held = self.hw.hold();
            let action = scope.spawn(action);
            held.wait_start();
            let seen = meanwhile();
            drop(held);
            (action.join(), seen)
        })
    }

    /// Pide el cierre con un cambio de la placa a medias, y devuelve los errores del cambio.
    fn close_during_change(&self) -> (Vec<DeviceError>, Close) {
        let change = || self.apply(vec![off("msi:1/jrgb1")]);
        let (result, close) = self.during(change, || self.engine.request_close());
        (result.unwrap().errors, close)
    }

    /// Pone nombre a un módulo en otro hilo y espera a que haya empezado.
    fn start_naming<'scope>(
        &'scope self,
        scope: &'scope Scope<'scope, '_>,
        name: &'scope str,
    ) -> Receiver<Result<State, String>> {
        let naming = background(scope, || self.engine.rename_light("ram/71", name));
        let start = Instant::now();
        while self.engine.turn.lock().edits == 0 {
            assert!(start.elapsed() < LONG, "no ha empezado");
            thread::sleep(Duration::from_millis(1));
        }
        naming
    }

    /// Lo que se ve mientras se lee la RAM al abrir la app.
    fn state_while_reading(&self) -> State {
        thread::scope(|scope| {
            let (changed, state) = self.during(
                || self.engine.read_ram_quietly(),
                || ended(&background(scope, || self.engine.get_state())),
            );
            assert!(changed.unwrap(), "hay que volver a pedir el estado");
            state
        })
    }

    fn light(&self, id: &str) -> Light {
        find(&self.engine.get_state(), id)
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.data.join("settings.json")).0
    }
}

/// Hace algo en otro hilo. Lo que devuelve llega cuando acaba.
fn background<'scope, T: Send + 'scope>(
    scope: &'scope Scope<'scope, '_>,
    action: impl FnOnce() -> T + Send + 'scope,
) -> Receiver<T> {
    let (send, receive) = mpsc::channel();
    scope.spawn(move || send.send(action()));
    receive
}

fn ended<T>(action: &Receiver<T>) -> T {
    action.recv_timeout(LONG).expect("se ha quedado esperando")
}

fn is_waiting<T>(action: &Receiver<T>) -> bool {
    action.recv_timeout(SHORT).is_err()
}

fn find(state: &State, id: &str) -> Light {
    let light = state.lights.iter().find(|l| l.id == id);
    light
        .unwrap_or_else(|| panic!("falta {id}: {state:?}"))
        .clone()
}

fn mute_board() -> Unopened {
    Unopened {
        name: "Placa".into(),
        error: LightError::NotResponding,
    }
}

/// El fallo de una petición que no ha llegado a empezar.
fn no_service() -> LightError {
    LightError::Explained(ServiceError::Missing.to_string())
}

/// Los módulos de una petición de cambio.
fn asked(calls: &[Call]) -> Vec<u8> {
    match calls {
        [Call::Ram(RamRequest::Set(modules))] => modules.iter().map(|m| m.module).collect(),
        other => panic!("no es un único cambio de RAM: {other:?}"),
    }
}

#[test]
fn agrupa_por_aparato_y_deja_la_ram_para_el_final() {
    let pc = Pc::with_ram("agrupa");
    let blue = look("static", BLUE);
    let ids = ["ram/73", "msi:1/jrgb1", "ram/71", "msi:1/jrgb2"];
    let result = pc.apply(ids.map(|id| change(id, blue.clone())).to_vec());
    assert_eq!(result.errors, []);
    let calls = pc.hw.calls();
    assert_eq!(
        calls[..1],
        [Call::Apply(BOARD, vec!["jrgb1".into(), "jrgb2".into()])]
    );
    assert_eq!(asked(&calls[1..]), [0x71, 0x73]);
    for id in ids {
        assert_eq!(find(&result.state, id).look.color, BLUE, "{id}");
    }
    assert_eq!(result.state, pc.engine.get_state());
}

#[test]
fn la_ram_ya_guardada_no_se_vuelve_a_pedir() {
    let pc = Pc::with_ram("ya-guardada");
    let both = [change("ram/71", look("static", RED)), off("ram/73")];
    assert_eq!(pc.apply(both.to_vec()).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71, 0x73]);
    // El mismo rojo, escrito de otra manera y con una velocidad que «fijo» no usa.
    let mut same = look("static", Rgb { r: 128, g: 0, b: 0 });
    (same.brightness, same.speed) = (98, 0);
    let result = pc.apply(vec![
        change("ram/71", same),
        change("ram/73", look(OFF, BLUE)),
    ]);
    assert_eq!((result.errors, pc.hw.calls()), (vec![], vec![]));

    for expected in [vec![0x71], vec![]] {
        let blue = change("ram/71", look("static", BLUE));
        assert_eq!(pc.apply(vec![blue]).errors, []);
        let calls = pc.hw.calls();
        let modules = if calls.is_empty() {
            vec![]
        } else {
            asked(&calls)
        };
        assert_eq!(modules, expected);
    }
}

/// Otro programa u otro usuario de Windows puede haberla cambiado desde la última vez.
#[test]
fn lo_recordado_de_otra_sesion_no_cuenta_como_sabido() {
    let mut pc = Pc::with_ram("recordada-de-otra-sesion");
    let both = || ["ram/71", "ram/73"].map(off).to_vec();
    assert_eq!(pc.apply(both()).errors, []);
    for module in &mut pc.hw.world().modules {
        module.look = look("static", RED);
    }
    pc.restart();
    pc.hw.calls();
    pc.hw.world().game = Some("VALORANT");
    let result = pc.apply(both());
    assert_eq!(result.errors.len(), 1);
    assert!(result.errors[0].message.contains("VALORANT"));

    // Sin juego, la primera lectura no ha podido ser.
    pc.hw.world().game = None;
    pc.hw.answer(RamCause::BusBusy, &[]);
    assert!(pc.engine.read_ram_quietly());
    pc.hw.calls();
    assert_eq!(pc.apply(both()).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71, 0x73]);
    assert!(pc.hw.world().modules.iter().all(|m| m.look.is_off()));
    // Ya se sabe cómo están.
    assert_eq!(pc.apply(both()).errors, []);
    assert_eq!(pc.hw.calls(), []);
}

#[test]
fn a_la_ram_se_le_pide_lo_que_puede_hacer() {
    let pc = Pc::with_ram("ajustada");
    let mut want = look("breathing", Rgb { r: 0, g: 0, b: 40 });
    (want.brightness, want.speed) = (44, 40);
    pc.apply(vec![change("ram/71", want)]);
    let [Call::Ram(RamRequest::Set(modules))] = &pc.hw.calls()[..] else {
        panic!("no se ha pedido el cambio");
    };
    let sent = &modules[0].look;
    assert_eq!(
        (sent.color, sent.brightness, sent.speed),
        (BLUE, 40, 50),
        "{sent:?}"
    );
}

#[test]
fn si_falta_el_servicio_lo_demas_se_cambia() {
    let pc = Pc::with_ram("sin-servicio");
    pc.hw.fail_ram(no_service());
    let blue = look("static", BLUE);
    let ids = ["msi:1/jrgb1", "ram/71"];
    let result = pc.apply(ids.map(|id| change(id, blue.clone())).to_vec());
    assert_eq!(find(&result.state, ids[0]).look.color, BLUE);
    assert_eq!(find(&result.state, ids[1]).look.color, RED);
    let ram = find(&result.state, ids[1]).device;
    let text = "Falta un servicio de LightKilla. Vuelve a instalar LightKilla.";
    assert_eq!(result.errors, [DeviceError::new(&ram, text.into())]);
    assert!(pc.settings().ram_unsure.is_empty());
}

#[test]
fn un_aparato_falla_y_los_demas_siguen() {
    let pc = Pc::with_ram("uno-falla");
    pc.hw.world().devices[0].apply_error = Some(LightError::NotVerified);
    let blue = look("static", BLUE);
    let ids = ["msi:1/jrgb1", "ram/71"];
    let result = pc.apply(ids.map(|id| change(id, blue.clone())).to_vec());
    assert_eq!(
        result.errors,
        [DeviceError {
            device: find(&result.state, ids[0]).device,
            message: LightError::NotVerified.to_string(),
        }]
    );
    assert_eq!(find(&result.state, ids[0]).look.color, RED);
    assert_eq!(find(&result.state, ids[1]).look.color, BLUE);
}

/// Hoy solo hay un aparato USB por PC, la placa, pero el motor admite varios: los cambios de uno no
/// pueden acabar en otro.
#[test]
fn cada_aparato_usb_recibe_lo_suyo_aunque_otro_falle() {
    let pc = Pc::new("dos-usb");
    pc.add_board();
    let result = pc.apply(vec![off("msi:2/jrgb1")]);
    assert_eq!(result.errors, []);
    assert_eq!(pc.hw.calls(), [Call::Apply("msi:2", vec!["jrgb1".into()])]);
    assert!(find(&result.state, "msi:2/jrgb1").look.is_off());
    assert!(!find(&result.state, "msi:1/jrgb1").look.is_off());

    // El primero falla al escribir y, después, ya ni se puede leer.
    let ids = ["msi:1/jrgb2", "msi:2/jrgb2"];
    pc.hw.world().devices[0].apply_error = Some(LightError::NotVerified);
    let result = pc.apply(ids.map(off).to_vec());
    let from_first = |error: LightError| [DeviceError::new("Placa", error.to_string())];
    assert_eq!(result.errors, from_first(LightError::NotVerified));
    assert!(!find(&result.state, ids[0]).look.is_off());
    assert!(find(&result.state, ids[1]).look.is_off());

    pc.hw.world().devices[0].read_error = Some(LightError::Busy);
    let result = pc.apply(ids.map(|id| change(id, look("static", BLUE))).to_vec());
    assert_eq!(result.errors, from_first(LightError::Busy));
    assert_eq!(find(&result.state, ids[1]).look.color, BLUE);
}

#[test]
fn un_aparato_que_no_se_puede_leer_da_un_aviso() {
    let pc = Pc::with_ram("sin-lectura");
    pc.hw.world().devices[0].read_error = Some(LightError::Busy);
    let state = pc.engine.get_state();
    let ids: Vec<&str> = state.lights.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, ["ram/71", "ram/73"]);
    assert_eq!(state.notices, [format!("Placa: {}", LightError::Busy)]);
    assert_eq!(state.unreachable, ["Placa"]);

    // No se escribe en un aparato que no se ha podido leer.
    let result = pc.apply(vec![off("msi:1/jrgb1")]);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(pc.hw.calls(), []);
}

#[test]
fn una_placa_muda_no_impide_cambiar_lo_demas_y_se_explica() {
    let pc = Pc::with_ram("muda");
    pc.hw.world().unopened.push(mute_board());
    let state = pc.engine.get_state();
    assert_eq!(state.lights.len(), 2);
    let text = LightError::NotResponding.to_string();
    assert_eq!(state.notices, [format!("Placa: {text}")]);
    assert_eq!(state.unreachable, ["Placa"]);
    assert!(!state.search_failed);
    // El error de un cambio no repite el aviso: dice que no se ha hecho.
    let text = "No responde, así que no se ha cambiado. Cierra otros programas de luces y vuelve \
                a intentarlo.";
    let result = pc.apply(vec![off("msi:1/jrgb1"), off("ram/71")]);
    assert!(find(&result.state, "ram/71").look.is_off());
    assert_eq!(result.errors, [DeviceError::new("Placa", text.into())]);
    let error = pc.engine.rename_light("msi:1/jrgb1", "Mesa").unwrap_err();
    assert_eq!(error, text);
}

#[test]
fn con_la_placa_muda_de_otro_aparato_se_dice_que_ya_no_esta() {
    let pc = Pc::new("otra-falta");
    pc.add_board();
    pc.engine.get_state();
    {
        let mut world = pc.hw.world();
        world.devices.pop();
        world.unopened.push(mute_board());
    }
    let result = pc.apply(["msi:1/jrgb1", "msi:2/jrgb1"].map(off).to_vec());
    let [mute, gone] = &result.errors[..] else {
        panic!("{:?}", result.errors);
    };
    assert_eq!((&*mute.device, &*gone.device), ("Placa", "Otra placa"));
    assert!(mute.message.starts_with("No responde"), "{mute:?}");
    assert!(gone.message.starts_with("Ya no se encuentra"), "{gone:?}");
}

#[test]
fn si_falla_la_busqueda_entera_se_dice() {
    let pc = Pc::new("sin-busqueda");
    pc.engine.get_state();
    pc.hw.world().search_error = Some(LightError::Busy);
    let result = pc.apply(vec![off("msi:1/jrgb1")]);
    let start = "No se han podido buscar los aparatos USB";
    assert_eq!(result.state.notices.len(), 1);
    assert!(result.state.notices[0].starts_with(start));
    assert!(result.state.search_failed);
    assert_eq!(result.errors.len(), 1);
    assert!(result.errors[0].message.starts_with(start));
}

#[test]
fn si_deja_de_responder_a_mitad_se_vuelve_a_leer() {
    let pc = Pc::new("a-mitad");
    {
        let mut world = pc.hw.world();
        world.devices[0].apply_error = Some(LightError::NotResponding);
        world.devices[0].written_on_error = true;
    }
    let text = LightError::NotResponding.to_string();
    let result = pc.apply(vec![off("msi:1/jrgb1")]);
    assert_eq!(result.errors, [DeviceError::new("Placa", text.clone())]);
    assert!(find(&result.state, "msi:1/jrgb1").look.is_off());
    assert!(result.state.notices.is_empty());

    // Si sigue sin responder, sus luces no se enseñan hasta que vuelva.
    pc.hw.world().devices[0].lost_on_error = true;
    let result = pc.apply(vec![off("msi:1/jrgb2")]);
    assert_eq!(result.errors, [DeviceError::new("Placa", text.clone())]);
    assert_eq!(result.state.lights, []);
    assert_eq!(result.state.unreachable, ["Placa"]);
    assert_eq!(result.state.notices, [format!("Placa: {text}")]);
    pc.hw.world().devices[0].read_error = None;
    let back = pc.light("msi:1/jrgb2");
    assert!(back.look.is_off() && back.unsaved);
}

/// Se ve como se pidió, pero no está guardado: sin esta marca no se podría repetir.
#[test]
fn un_fallo_al_guardar_deja_la_luz_sin_guardar_hasta_que_se_repite() {
    let mut pc = Pc::with_ram("fallo-al-guardar");
    {
        let mut world = pc.hw.world();
        world.devices[0].apply_error = Some(LightError::NotResponding);
        world.devices[0].written_on_error = true;
    }
    let mut dim = look("static", RED);
    dim.brightness = 40;
    let again = || vec![change("msi:1/jrgb1", dim.clone())];
    let failed = pc.apply(again());
    assert_eq!(failed.errors.len(), 1);
    let light = find(&failed.state, "msi:1/jrgb1");
    assert_eq!((light.look, light.unsaved), (dim.clone(), true));
    assert!(!find(&failed.state, "msi:1/jrgb2").unsaved);
    // Leer no lo arregla, ni volver a abrir la app, ni cambiar otra luz.
    pc.restart();
    pc.hw.world().devices[0].apply_error = None;
    pc.apply(vec![off("msi:1/jrgb2")]);
    assert!(pc.light("msi:1/jrgb1").unsaved);
    pc.hw.calls();
    let saved = pc.apply(again());
    assert_eq!(saved.errors, []);
    assert!(!find(&saved.state, "msi:1/jrgb1").unsaved);
    let keys = || vec!["jrgb1".to_string()];
    let calls = [Call::Resend(BOARD, keys()), Call::Apply(BOARD, keys())];
    assert_eq!(pc.hw.calls(), calls);
    assert!(pc.settings().unsaved.is_empty());
}

#[test]
fn si_no_se_ha_escrito_nada_la_luz_no_queda_sin_guardar() {
    let pc = Pc::with_ram("nada-escrito");
    pc.hw.world().devices[0].apply_error = Some(LightError::NotConnected);
    pc.hw.fail_ram(no_service());
    let result = pc.apply(["msi:1/jrgb1", "ram/71"].map(off).to_vec());
    assert_eq!(result.errors.len(), 2);
    assert!(result.state.lights.iter().all(|l| !l.unsaved));
    // Ni si no se ha podido abrir.
    pc.hw.world().unopened.push(mute_board());
    assert_eq!(pc.apply(vec![off("msi:1/jrgb1")]).errors.len(), 1);
    pc.hw.world().unopened.clear();
    assert!(!pc.light("msi:1/jrgb1").unsaved);
}

#[test]
fn un_modulo_dudoso_esta_sin_guardar() {
    let pc = Pc::with_ram("modulo-sin-guardar");
    pc.hw.answer(RamCause::Bus, &[0x73]);
    let result = pc.apply(["ram/71", "ram/73"].map(off).to_vec());
    assert!(find(&result.state, "ram/71").unsaved);
    assert!(!find(&result.state, "ram/73").unsaved);
    let state = pc.apply(vec![off("ram/71")]).state;
    assert!(state.lights.iter().all(|l| !l.unsaved));
}

#[test]
fn la_ram_solo_recuerda_lo_verificado() {
    let mut pc = Pc::with_ram("verificado");
    pc.hw.answer(RamCause::NotVerified, &[0x71]);
    pc.engine.rename_light("ram/73", "Izquierda").unwrap();
    let blue = look("static", BLUE);
    let result = pc.apply(vec![
        change("ram/71", blue.clone()),
        change("ram/73", blue.clone()),
    ]);
    assert_eq!(find(&result.state, "ram/71").look.color, BLUE);
    assert!(find(&result.state, "ram/73").look.is_off());
    let [error] = &result.errors[..] else {
        panic!("{:?}", result.errors);
    };
    for text in ["no ha confirmado", "a medias: Izquierda"] {
        assert!(error.message.contains(text), "{}", error.message);
    }
    assert!(!error.message.contains("RAM 1"), "{}", error.message);
    pc.hw.calls();

    // El dudoso se envía aunque parezca igual, también tras reiniciar la app.
    pc.restart();
    pc.engine.read_ram();
    pc.hw.calls();
    let same = vec![change("ram/71", blue), off("ram/73")];
    assert_eq!(pc.apply(same.clone()).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x73]);
    // Verificado: ya no es dudoso.
    pc.apply(same);
    assert_eq!(pc.hw.calls(), []);
}

/// Lo leído puede estar solo en la memoria temporal: al encender el PC volvería lo anterior.
#[test]
fn volver_a_leer_no_da_por_guardado_un_cambio_que_fallo() {
    let mut pc = Pc::with_ram("releer");
    pc.engine.rename_light("ram/71", "Derecha").unwrap();
    // Se apaga, falla la orden de guardar y la lectura la ve apagada.
    pc.hw.answer(RamCause::Bus, &[]);
    let failed = pc.apply(vec![off("ram/71")]);
    pc.hw.world().modules[0].look = look(OFF, RED);
    let read = pc.engine.read_ram();
    assert_eq!(read.errors, []);
    assert!(find(&read.state, "ram/71").look.is_off());
    assert_eq!(pc.settings().ram_unsure, [0x71].into());
    pc.hw.calls();

    // Se dice, también al volver a abrir la app, hasta que se vuelva a aplicar.
    let notice = "No se sabe si se ha guardado el último cambio de Derecha: vuelve a aplicarlo.";
    pc.restart();
    for state in [failed.state, read.state, pc.engine.get_state()] {
        assert_eq!(state.notices, [notice]);
    }
    let again = pc.apply(vec![off("ram/71")]);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
    assert_eq!((again.errors, again.state.notices), (vec![], vec![]));
    assert!(pc.settings().ram_unsure.is_empty());
}

#[test]
fn lo_leido_en_la_ram_no_cuenta_como_guardado() {
    let mut pc = Pc::with_ram("solo-leida");
    let red = || vec![change("ram/71", look("static", RED))];
    // Puede haberlo dejado otro programa sin guardar: se envía una vez, aunque parezca igual.
    assert_eq!(pc.apply(red()).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
    // Una lectura que coincide no lo pone en duda, ni volver a abrir la app.
    pc.restart();
    pc.engine.read_ram();
    pc.hw.calls();
    assert_eq!(pc.apply(red()).errors, []);
    assert_eq!(pc.hw.calls(), []);
    // Otro programa lo cambia y lo vuelve a poner como estaba.
    for color in [BLUE, RED] {
        pc.hw.world().modules[0].look.color = color;
        pc.engine.read_ram();
    }
    pc.hw.calls();
    assert_eq!(pc.apply(red()).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
}

/// Al leer, el módulo da también lo que su efecto no usa.
#[test]
fn para_la_ram_solo_cuenta_lo_que_usa_el_efecto() {
    let pc = Pc::with_ram("lo-que-cuenta");
    let red = || vec![change("ram/71", look("static", RED))];
    pc.apply(red());
    pc.hw.world().modules[0].look.speed = 100;
    pc.engine.read_ram();
    pc.hw.calls();
    assert_eq!(pc.apply(red()).errors, []);
    assert_eq!(pc.hw.calls(), []);
}

#[test]
fn de_un_modulo_que_ya_no_esta_no_se_avisa() {
    let pc = Pc::with_ram("sin-modulo");
    pc.hw.answer(RamCause::Bus, &[]);
    pc.apply(vec![off("ram/71")]);
    pc.hw.world().modules.remove(0);
    assert!(pc.engine.read_ram().state.notices.is_empty());
}

/// En su hueco puede haber ahora otro.
#[test]
fn de_un_modulo_que_vuelve_no_se_da_nada_por_sabido() {
    let pc = Pc::with_ram("modulo-que-vuelve");
    let red = || vec![change("ram/71", look("static", RED))];
    assert_eq!(pc.apply(red()).errors, []);
    let gone = pc.hw.world().modules.remove(0);
    assert_eq!(pc.engine.read_ram().errors, []);
    pc.hw.world().modules.insert(0, gone);
    // La lectura en la que vuelve se queda a medias: no basta para darlo por leído.
    pc.hw.answer(RamCause::Bus, &[0x71]);
    let back = pc.engine.read_ram().state;
    assert!(find(&back, "ram/71").remembered);
    // Tampoco consta como guardado: se vuelve a enviar.
    pc.hw.calls();
    assert_eq!(pc.apply(red()).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
}

#[test]
fn que_deja_un_modulo_dudoso_y_que_no() {
    let sure = [
        RamCause::BadArgs,
        RamCause::Unprotected,
        RamCause::DriverMissing,
        RamCause::AccessDenied,
        RamCause::BusBusy,
        RamCause::GameRunning,
        RamCause::WrongDevice,
        RamCause::NotFound,
    ];
    let unsure = [
        RamCause::NotVerified,
        RamCause::Bus,
        RamCause::Timeout,
        RamCause::Ok,
    ];
    let sure = sure.map(|cause| (Ok(cause), false));
    let unsure = unsure.map(|cause| (Ok(cause), true));
    let errors = [(Err(LightError::Unknown), true), (Err(no_service()), false)];
    let mut messages = BTreeSet::new();
    for (answer, doubtful) in sure.into_iter().chain(unsure).chain(errors) {
        let pc = Pc::with_ram("dudas");
        let label = format!("{answer:?}");
        let answer = answer.map(|cause| (cause, vec![]));
        pc.hw.world().answers.push_back(answer);
        let result = pc.apply(vec![change("ram/71", look("static", BLUE))]);
        assert_eq!(result.errors.len(), 1, "{label}");
        let message = &result.errors[0].message;
        let advised = message.contains("Puede haber quedado a medias");
        let saved = !pc.settings().ram_unsure.is_empty();
        assert_eq!((advised, saved), (doubtful, doubtful), "{label}: {message}");
        assert_eq!(find(&result.state, "ram/71").look.color, RED, "{label}");
        messages.insert(message.clone());
    }
    // Todos distintos, salvo «terminó bien sin hacerlo» y «no hay informe».
    assert_eq!(messages.len(), 13, "{messages:#?}");
}

#[test]
fn cada_fallo_de_la_ram_se_explica() {
    let half_done = "Puede haber quedado a medias: RAM 1.";
    for (cause, text, doubtful) in [
        (
            RamCause::BadArgs,
            "El servicio de LightKilla no ha entendido la orden. Vuelve a instalar LightKilla.",
            false,
        ),
        (
            RamCause::Unprotected,
            "Las luces de la RAM solo se pueden cambiar con LightKilla instalada: usa el \
             instalador y ábrela desde el menú Inicio.",
            false,
        ),
        (
            RamCause::AccessDenied,
            "Windows no deja usar el controlador PawnIO. Reinicia el PC y vuelve a intentarlo.",
            false,
        ),
        (
            RamCause::NotFound,
            "Un módulo de la RAM no contesta y no se ha cambiado ninguno. Pulsa «Volver a leer \
             los componentes» para actualizar la lista.",
            false,
        ),
        (
            RamCause::Bus,
            "Ha fallado la comunicación con la RAM. Vuelve a intentarlo.",
            true,
        ),
        (
            RamCause::Timeout,
            "La RAM ha tardado demasiado en contestar. Vuelve a intentarlo.",
            true,
        ),
    ] {
        let pc = Pc::with_ram("textos");
        pc.hw.answer(cause, &[]);
        // La placa sí cambia: el texto de la RAM no puede decir lo contrario.
        let result = pc.apply(vec![
            off("msi:1/jrgb1"),
            change("ram/71", look("static", BLUE)),
        ]);
        assert!(find(&result.state, "msi:1/jrgb1").look.is_off());
        let message = match doubtful {
            true => format!("{text} {half_done}"),
            false => text.into(),
        };
        assert_eq!(result.errors, [DeviceError::new("Memoria RAM", message)]);
    }
}

#[test]
fn si_la_app_se_cierra_durante_el_cambio_el_modulo_queda_dudoso() {
    let pc = Pc::with_ram("cerrada");
    pc.apply(vec![change("ram/71", look("static", BLUE))]);
    assert_eq!(pc.hw.world().unsure_on_ram, [0x71].into());
    assert!(pc.settings().ram_unsure.is_empty());
    // Si no llega a empezar, las dudas quedan como estaban, también en el archivo.
    pc.hw.answer(RamCause::Bus, &[]);
    pc.apply(vec![change("ram/73", look("static", BLUE))]);
    pc.hw.fail_ram(no_service());
    pc.apply(["ram/71", "ram/73"].map(off).to_vec());
    assert_eq!(pc.settings().ram_unsure, [0x73].into());
}

#[test]
fn un_efecto_numerado_no_llega_al_servicio() {
    let pc = Pc::new("numerado");
    pc.hw.world().modules[0].look.effect = "fx-6".into();
    pc.engine.read_ram();
    pc.hw.calls();
    let odd = change("ram/71", look("fx-6", RED));
    // Ya lo tiene: no hay nada que hacer.
    assert_eq!(pc.apply(vec![odd.clone()]).errors, []);
    for (id, name) in [("ram/71", "en RAM 1"), ("ram/73", "en RAM 2")] {
        // Con una duda habría que escribirlo, y no se sabe cómo.
        pc.hw.answer(RamCause::Bus, &[]);
        pc.apply(vec![change(id, look("static", BLUE))]);
        pc.hw.calls();
        let result = pc.apply(vec![change(id, odd.look.clone())]);
        assert!(result.errors[0].message.contains(name), "{result:?}");
        assert_eq!(pc.hw.calls(), []);
    }
}

#[test]
fn ram_sin_leer_vacia_y_lista() {
    let mut pc = Pc::new("sin-leer");
    let state = pc.engine.get_state();
    assert_eq!((state.ram, state.lights.len()), (RamState::Unread, 2));
    pc.hw.answer(RamCause::NotFound, &[]);
    let result = pc.engine.read_ram();
    assert_eq!((result.state.ram, result.errors), (RamState::Empty, vec![]));
    pc.restart();
    assert_eq!(pc.engine.get_state().ram, RamState::Empty);
    let state = pc.engine.read_ram().state;
    assert_eq!((state.ram, state.lights.len()), (RamState::Ready, 4));
    let light = find(&state, "ram/71");
    assert_eq!(
        (light.kind, light.device.as_str(), light.remembered),
        (Kind::Ram, "Memoria RAM", false)
    );
    assert_eq!(
        (light.name.as_str(), light.port.as_str()),
        ("RAM 1", "Módulo 0x71")
    );
    assert!(!find(&state, "msi:1/jrgb1").remembered);
    assert_eq!(pc.hw.calls().len(), 2);
}

#[test]
fn los_modulos_se_numeran_por_direccion() {
    let pc = Pc::new("numerados");
    pc.hw.world().modules.reverse();
    let names = |state: &State| -> Vec<(String, String)> {
        let ram = state.lights.iter().filter(|l| l.kind == Kind::Ram);
        ram.map(|l| (l.id.clone(), l.name.clone())).collect()
    };
    let pair = |id: &str, name: &str| (id.to_string(), name.to_string());
    let state = pc.engine.read_ram().state;
    let default = [pair("ram/71", "RAM 1"), pair("ram/73", "RAM 2")];
    assert_eq!(names(&state), default);
    // El nombre del usuario manda y no cambia el número de los demás.
    let state = pc.engine.rename_light("ram/71", "Derecha").unwrap();
    assert_eq!(
        names(&state),
        [pair("ram/71", "Derecha"), pair("ram/73", "RAM 2")]
    );
    let state = pc.engine.rename_light("ram/71", "").unwrap();
    assert_eq!(names(&state), default);
    // Solo cuentan los que se recuerdan.
    pc.hw.world().modules.pop();
    let state = pc.engine.read_ram().state;
    assert_eq!(names(&state), [pair("ram/73", "RAM 1")]);
}

#[test]
fn una_lectura_a_medias_no_olvida_lo_demas() {
    let pc = Pc::with_ram("lectura-a-medias");
    pc.hw.world().modules[0].look.color = BLUE;
    pc.hw.answer(RamCause::Timeout, &[0x71]);
    let result = pc.engine.read_ram();
    assert_eq!(result.errors.len(), 1);
    assert_eq!(find(&result.state, "ram/71").look.color, BLUE);
    assert!(find(&result.state, "ram/73").look.is_off());

    let pc = Pc::new("lectura-fallida");
    pc.hw.answer(RamCause::BusBusy, &[]);
    let result = pc.engine.read_ram();
    assert_eq!(result.state.ram, RamState::Unread);
    assert_eq!(result.errors.len(), 1);
}

/// Es una respuesta definitiva: lo que hay no son módulos conocidos.
#[test]
fn si_la_ram_es_de_otra_clase_se_olvida_la_de_antes() {
    let pc = Pc::with_ram("otra-ram");
    // Un fallo suelto del bus también puede contestar esto: si nadie ha pedido leer, no se olvida.
    pc.hw.answer(RamCause::WrongDevice, &[]);
    assert!(pc.engine.read_ram_quietly());
    let state = pc.engine.get_state();
    assert_eq!((state.ram, state.lights.len()), (RamState::Ready, 4));

    pc.hw.answer(RamCause::WrongDevice, &[]);
    let read = pc.engine.read_ram();
    assert_eq!(
        (read.state.ram, read.state.lights.len()),
        (RamState::Empty, 2)
    );
    assert_eq!(read.errors.len(), 1);
    assert!(read.errors[0].message.contains("no es compatible"));
}

/// Si no, diría en cada arranque que está sin leer.
#[test]
fn con_una_ram_de_otra_clase_no_queda_nada_por_leer() {
    let mut pc = Pc::new("ram-ajena");
    pc.hw.answer(RamCause::WrongDevice, &[]);
    assert!(pc.engine.read_ram_quietly());
    assert_eq!(pc.engine.get_state().ram, RamState::Empty);
    pc.restart();
    assert_eq!(pc.engine.get_state().ram, RamState::Empty);
}

#[test]
fn sin_placa_amd_o_sin_pawnio_no_hay_luces_de_ram() {
    let pc = Pc::with_ram("sin-pawnio");
    for (host, ram) in [
        (RamHost::None, RamState::None),
        (RamHost::DriverMissing, RamState::DriverMissing),
    ] {
        pc.hw.world().host = host;
        let state = pc.engine.get_state();
        assert_eq!((state.ram, state.lights.len()), (ram, 2));
        let applied = pc.apply(vec![off("ram/71")]);
        let read = pc.engine.read_ram();
        assert_eq!((applied.errors.len(), read.errors.len()), (1, 1));
        assert_eq!(pc.hw.calls(), []);
    }
    pc.hw.world().host = RamHost::Ready;
    assert_eq!(pc.engine.get_state().lights.len(), 4);
}

#[test]
fn con_un_juego_abierto_no_se_toca_la_ram() {
    let pc = Pc::with_ram("juego");
    pc.hw.world().game = Some("VALORANT");
    let applied = pc.apply(vec![off("ram/71"), off("msi:1/jrgb1")]);
    let read = pc.engine.read_ram();
    for result in [&applied, &read] {
        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].message.contains("VALORANT"));
        assert_eq!(result.state.ram, RamState::Ready);
    }
    assert!(find(&applied.state, "msi:1/jrgb1").look.is_off());
    assert_eq!(pc.hw.calls(), [Call::Apply(BOARD, vec!["jrgb1".into()])]);
    // Lo que ya está guardado no toca la RAM: no hay nada que advertir.
    pc.hw.world().game = None;
    pc.apply(vec![change("ram/71", look("static", RED))]);
    pc.hw.world().game = Some("VALORANT");
    let same = pc.apply(vec![change("ram/71", look("static", RED))]);
    assert_eq!(same.errors, []);
}

#[test]
fn recuerda_el_ultimo_aspecto_encendido() {
    let mut pc = Pc::with_ram("ultimo");
    let ids = ["msi:1/jrgb1", "ram/71"];
    for id in ids {
        // Encendida: apagarla y encenderla en la ventana la deja como está.
        assert_eq!(pc.light(id).last_on, look("static", RED), "{id}");
    }
    let result = pc.apply(ids.map(off).to_vec());
    assert_eq!(result.errors, []);
    for id in ids {
        let light = find(&result.state, id);
        assert!(light.look.is_off());
        assert_eq!(light.last_on, look("static", RED), "{id}");
    }
    pc.restart();
    for id in ids {
        assert_eq!(pc.light(id).last_on, look("static", RED), "{id}");
    }
}

#[test]
fn last_on_de_serie() {
    let pc = Pc::with_ram("de-serie");
    pc.hw.world().devices[0].lights[0].look = look(OFF, RED);
    for id in ["msi:1/jrgb1", "ram/73"] {
        let last_on = pc.light(id).last_on;
        assert_eq!(last_on.effect, "static", "{id}");
        assert_eq!((last_on.color, last_on.brightness), (Rgb::WHITE, 100));
    }
}

#[test]
fn last_on_con_un_efecto_que_ya_no_existe_es_el_de_serie() {
    let pc = Pc::new("efecto-perdido");
    {
        let mut world = pc.hw.world();
        let light = &mut world.devices[0].lights[0];
        light.look = look("fx-30", RED);
        light.effects.push(Effect {
            id: "fx-30".into(),
            name: "Efecto n.º 30".into(),
            color: false,
            brightness: false,
            speed: false,
        });
    }
    assert_eq!(pc.light("msi:1/jrgb1").last_on.effect, "fx-30");
    pc.apply(vec![off("msi:1/jrgb1")]);
    assert_eq!(pc.light("msi:1/jrgb1").last_on.effect, "fx-30");
    pc.hw.world().devices[0].lights[0].effects.pop();
    let last_on = pc.light("msi:1/jrgb1").last_on;
    assert_eq!(
        (last_on.effect.as_str(), last_on.color),
        ("static", Rgb::WHITE)
    );
    assert_eq!(pc.apply(vec![change("msi:1/jrgb1", last_on)]).errors, []);
}

#[test]
fn copia_de_la_placa_una_sola_vez() {
    let pc = Pc::new("copia");
    let copies = pc.data.join("copias");
    pc.engine.get_state();
    assert!(!copies.exists(), "solo hace falta antes de escribir");
    for current in [vec![1, 2, 3], vec![9]] {
        pc.hw.world().devices[0].copy = current;
        pc.apply(vec![off("msi:1/jrgb1")]);
        assert_eq!(pc.hw.world().copy_on_apply, Some(vec![1, 2, 3]));
        assert_eq!(fs::read_dir(&copies).unwrap().count(), 1);
    }
}

#[test]
fn sin_copia_de_la_placa_no_se_escribe_en_ella() {
    let pc = Pc::with_ram("sin-copia");
    // Con un archivo en su sitio no se puede crear la carpeta.
    fs::write(pc.data.join("copias"), "").unwrap();
    let result = pc.apply(vec![off("msi:1/jrgb1"), off("ram/71")]);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(
        result.errors[0].device,
        find(&result.state, "msi:1/jrgb1").device
    );
    let message = &result.errors[0].message;
    assert!(message.contains("copia") && message.contains("No se ha cambiado nada"));
    assert!(!find(&result.state, "msi:1/jrgb1").look.is_off());
}

#[test]
fn ocultas_y_nombres() {
    let mut pc = Pc::with_ram("ocultas");
    assert_eq!(pc.light("msi:1/jrgb1").name, "JRGB1");
    let state = pc.engine.rename_light("msi:1/jrgb1", " Tira ").unwrap();
    assert_eq!(find(&state, "msi:1/jrgb1").name, "Tira");
    assert_eq!(find(&state, "msi:1/jrgb1").port, "JRGB1");
    pc.engine.rename_light("ram/71", "Derecha").unwrap();
    let state = pc.engine.hide_light("msi:1/jrgb2", true).unwrap();
    assert!(find(&state, "msi:1/jrgb2").hidden);
    assert!(!find(&state, "msi:1/jrgb1").hidden);
    pc.restart();
    assert_eq!(pc.light("ram/71").name, "Derecha");
    let result = pc.apply(vec![off("msi:1/jrgb2")]);
    let light = find(&result.state, "msi:1/jrgb2");
    assert!(light.hidden && light.look.is_off());
    let state = pc.engine.hide_light("msi:1/jrgb2", false).unwrap();
    assert!(!find(&state, "msi:1/jrgb2").hidden);
    let state = pc.engine.rename_light("msi:1/jrgb1", " ").unwrap();
    assert_eq!(find(&state, "msi:1/jrgb1").name, "JRGB1");
    // Lo que no existe no se apunta.
    assert!(pc.engine.rename_light("msi:9/jrgb1", "Nada").is_err());
    assert!(pc.engine.hide_light("msi:1", true).is_err());
    let settings = pc.settings();
    assert_eq!((settings.names.len(), settings.hidden.len()), (1, 0));
}

#[test]
fn sin_poder_guardar_los_ajustes() {
    let pc = Pc::with_ram("sin-guardar");
    // Con una carpeta en su sitio no se puede sustituir el archivo.
    let path = pc.data.join("settings.json");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let result = pc.apply(vec![off("msi:1/jrgb1")]);
    assert!(find(&result.state, "msi:1/jrgb1").look.is_off());
    assert_eq!(result.errors.len(), 1);
    let device = &result.errors[0].device;
    assert_eq!(device, "Ajustes");
    // No es el de ninguna luz: la interfaz no debe dar por perdido ningún cambio.
    assert!(result.state.lights.iter().all(|l| &l.device != device));

    // El nombre no se ha guardado, así que tampoco se enseña.
    let error = pc.engine.rename_light("msi:1/jrgb1", "Mesa").unwrap_err();
    assert!(error.contains("No se han podido guardar los ajustes"));
    assert!(pc.engine.hide_light("msi:1/jrgb1", true).is_err());
    let light = pc.light("msi:1/jrgb1");
    assert_eq!((light.name.as_str(), light.hidden), ("JRGB1", false));

    // En cuanto se puede, se guarda también lo que quedó pendiente.
    fs::remove_dir(&path).unwrap();
    assert_eq!(pc.apply(vec![]).errors, []);
    assert_eq!(pc.settings().last_on["msi:1/jrgb1"], look("static", RED));
}

/// Un antivirus o una copia de seguridad, por ejemplo.
#[test]
fn se_espera_a_quien_tiene_abierto_un_momento_lo_que_se_guarda() {
    let pc = Pc::with_ram("abiertos-un-momento");
    let release = hold_briefly(&pc.data.join("settings.json"), READING);
    assert_eq!(pc.apply(vec![off("ram/71")]).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
    release.join().unwrap();

    // Lo mismo con la copia de la placa, que se escribe antes con otro nombre.
    let copies = pc.data.join("copias");
    fs::create_dir(&copies).unwrap();
    let temporary = copies.join(format!("placa.bin.{}.tmp", std::process::id()));
    fs::write(&temporary, "").unwrap();
    let release = hold_briefly(&temporary, READING);
    assert_eq!(pc.apply(vec![off("msi:1/jrgb1")]).errors, []);
    release.join().unwrap();
}

/// Así se puede quedar al recuperarlo de una copia de seguridad: reiniciar no lo arregla.
#[test]
fn con_los_ajustes_de_solo_lectura_se_dice_donde_estan_y_que_mirar() {
    let pc = Pc::with_ram("solo-lectura");
    let path = pc.data.join("settings.json");
    let read_only = |on| {
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(on);
        fs::set_permissions(&path, permissions).unwrap();
    };
    read_only(true);
    let ram = pc.apply(vec![off("ram/71")]).errors;
    assert_eq!(pc.hw.calls(), []);
    let board = pc.apply(vec![off("msi:1/jrgb1")]).errors;
    let name = pc.engine.rename_light("ram/71", "Derecha").unwrap_err();
    read_only(false);
    assert_eq!((ram.len(), board.len()), (1, 1));
    for message in [&ram[0].message, &board[0].message, &name] {
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.contains("solo lectura"), "{message}");
    }
}

/// Tras reiniciar se enseñaría el aspecto anterior como si siguiera en el módulo.
#[test]
fn sin_poder_apuntarlo_no_se_escribe_en_la_ram() {
    let mut pc = Pc::with_ram("sin-apuntar");
    let blue = look("static", BLUE);
    assert_eq!(pc.apply(vec![change("ram/71", blue.clone())]).errors, []);
    pc.hw.calls();
    let path = pc.data.join("settings.json");
    let original = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();

    // Solo la RAM, sin nada más que guardar, y junto a un cambio que sí se hace.
    let alone = pc.apply(vec![off("ram/71")]);
    assert_eq!(pc.hw.calls(), []);
    let both = pc.apply(vec![off("ram/71"), off("msi:1/jrgb1")]);
    assert_eq!(pc.hw.calls(), [Call::Apply(BOARD, vec!["jrgb1".into()])]);
    for result in [alone, both] {
        // La causa se lee una sola vez.
        let [error] = &result.errors[..] else {
            panic!("{:?}", result.errors);
        };
        assert_eq!(error.device, "Memoria RAM");
        let start = "No se han podido guardar los ajustes en ";
        assert!(error.message.starts_with(start), "{error:?}");
        assert!(error.message.contains("La RAM no se ha cambiado"));
        assert_eq!(find(&result.state, "ram/71").look, blue);
    }

    // No ha quedado ninguna duda: lo que ya tiene no se vuelve a enviar.
    let same = pc.apply(vec![change("ram/71", blue)]);
    assert_eq!(same.errors.len(), 1, "{:?}", same.errors);
    assert_eq!(same.errors[0].device, "Ajustes");
    assert_eq!(pc.hw.calls(), []);
    // En cuanto se puede apuntar, se cambia.
    fs::remove_dir(&path).unwrap();
    fs::write(&path, original).unwrap();
    pc.restart();
    assert_eq!(pc.apply(vec![off("ram/71")]).errors, []);
    assert_eq!(asked(&pc.hw.calls()), [0x71]);
}

/// Con los nombres del usuario dentro, un archivo que no se pudo leer no se sustituye nunca.
#[test]
fn unos_ajustes_que_no_se_pudieron_leer_no_se_pisan() {
    let mut pc = Pc::with_ram("bloqueados");
    let path = pc.data.join("settings.json");
    let original = fs::read(&path).unwrap();
    let held = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    pc.restart();
    drop(held);
    assert_eq!(pc.engine.get_state().notices.len(), 1);
    let read = pc.engine.read_ram();
    assert_eq!(pc.hw.calls(), [Call::Ram(RamRequest::Read)]);
    let applied = pc.apply(vec![off("msi:1/jrgb1"), off("ram/71")]);
    for (result, device) in [(read, "Ajustes"), (applied, "Memoria RAM")] {
        assert_eq!(result.errors.len(), 1, "{:?}", result.errors);
        assert_eq!(result.errors[0].device, device);
    }
    // La placa se puede releer; la RAM no se toca sin poder apuntarlo.
    assert_eq!(pc.hw.calls(), [Call::Apply(BOARD, vec!["jrgb1".into()])]);
    assert!(pc.engine.rename_light("ram/71", "Derecha").is_err());
    assert!(pc.engine.hide_light("ram/71", true).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
}

/// La interfaz retira los avisos que dejan de llegar.
#[test]
fn el_aviso_de_los_ajustes_se_repite_en_toda_la_sesion() {
    let mut pc = Pc::new("aviso");
    fs::write(pc.data.join("settings.json"), "{").unwrap();
    pc.restart();
    pc.hw.world().unopened.push(mute_board());
    let first = pc.engine.get_state().notices;
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first[0].contains("Los ajustes estaban dañados"));
    // Igual en todas las respuestas, sin acumularse, aunque los ajustes ya se hayan guardado.
    for notices in [
        pc.engine.read_ram().state.notices,
        pc.apply(vec![off("ram/71")]).state.notices,
        pc.engine.rename_light("ram/71", "Derecha").unwrap().notices,
        pc.engine.get_state().notices,
    ] {
        assert_eq!(notices, first);
    }
    // El de un aparato, solo mientras le pase.
    pc.hw.world().unopened.clear();
    assert_eq!(pc.engine.get_state().notices, first[..1]);
    pc.restart();
    assert!(pc.engine.get_state().notices.is_empty());
}

#[test]
fn cambio_a_la_vez_es_ocupado() {
    let pc = &Pc::with_ram("a-la-vez");
    thread::scope(|scope| {
        let change = || pc.apply(vec![off("msi:1/jrgb1")]);
        let (first, state) = pc.during(change, || {
            let second = pc.engine.apply_looks(vec![off("msi:1/jrgb2")]);
            assert_eq!(second, Err(LightError::Busy));
            let state = background(scope, || pc.engine.get_state());
            assert!(is_waiting(&state), "enseña un cambio a medias");
            state
        });
        assert_eq!(first.unwrap().errors, []);
        assert!(find(&ended(&state), "msi:1/jrgb1").look.is_off());
    });
    assert_eq!(pc.apply(vec![off("msi:1/jrgb2")]).errors, []);
}

/// Otro programa puede tener ocupado el bus de la RAM varios segundos.
#[test]
fn leer_no_impide_cambiar_la_placa_ni_cerrar() {
    let pc = &Pc::with_ram("leer-y-cambiar");
    thread::scope(|scope| {
        let meanwhile = || {
            let state = pc.engine.get_state();
            let applied = pc.apply(vec![off("msi:1/jrgb1")]);
            (state, applied, pc.engine.request_close())
        };
        let read = || pc.engine.read_ram();
        let (read, seen) = pc.during(read, || ended(&background(scope, meanwhile)));
        let (state, applied, close) = seen;
        assert_eq!(state.lights.len(), 4);
        assert_eq!(applied.errors, []);
        assert!(find(&applied.state, "msi:1/jrgb1").look.is_off());
        assert_eq!(close, Close::Now);
        assert_eq!(read.unwrap().errors, []);
    });
}

#[test]
fn leer_durante_un_cambio_espera_a_que_acabe() {
    let pc = &Pc::with_ram("leer-despues");
    thread::scope(|scope| {
        let change = || pc.apply(vec![off("msi:1/jrgb1")]);
        let (_, read) = pc.during(change, || {
            let read = background(scope, || pc.engine.read_ram());
            assert!(is_waiting(&read), "no ha esperado");
            read
        });
        let read = ended(&read);
        assert_eq!(read.errors, []);
        assert!(find(&read.state, "msi:1/jrgb1").look.is_off());
    });
}

/// Nunca se rechaza por estar ocupado: quien cambia no sabe que se está leyendo.
#[test]
fn cambiar_la_ram_espera_a_la_lectura() {
    let pc = &Pc::with_ram("cambio-en-espera");
    thread::scope(|scope| {
        let read = || pc.engine.read_ram_quietly();
        let (_, (changed, close)) = pc.during(read, || {
            let changed = background(scope, || pc.engine.apply_looks(vec![off("ram/71")]));
            pc.hw.wait_ram_requests(2);
            (changed, pc.engine.request_close())
        });
        let changed = ended(&changed).unwrap();
        assert_eq!(changed.errors, []);
        assert!(find(&changed.state, "ram/71").look.is_off());
        // Leer no impide cerrar, pero un cambio que espera, sí.
        assert!(pc.engine.wait_to_close(waiting(close), LONG));
    });
}

/// Se leyó antes del cambio, pero llega después.
#[test]
fn lo_leido_se_descarta_si_se_ha_cambiado_la_ram() {
    let pc = &Pc::with_ram("lectura-vieja");
    let blue = || vec![change("ram/71", look("static", BLUE))];
    thread::scope(|scope| {
        let (read, changed) = pc.during(
            || pc.engine.read_ram(),
            || {
                let changed = background(scope, || pc.apply(blue()));
                pc.hw.wait_ram_requests(2);
                changed
            },
        );
        for result in [ended(&changed), read.unwrap()] {
            assert_eq!(result.errors, []);
            assert_eq!(find(&result.state, "ram/71").look.color, BLUE);
        }
    });
    let calls = pc.hw.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(asked(&calls[1..2]), [0x71]);
    assert_eq!(calls[2], Call::Ram(RamRequest::Read));
    // Y sigue constando como guardado.
    assert_eq!(pc.apply(blue()).errors, []);
    assert_eq!(pc.hw.calls(), []);
}

/// El cambio falla cuando ya podía haber escrito algo, y lo leído es de antes.
#[test]
fn lo_leido_se_descarta_tambien_si_el_cambio_queda_a_medias() {
    let pc = &Pc::with_ram("lectura-vieja-a-medias");
    thread::scope(|scope| {
        let (read, changed) = pc.during(
            || pc.engine.read_ram(),
            || {
                // Cómo acaban la lectura y, después, el cambio, que ha llegado a escribir.
                pc.hw.answer(RamCause::Ok, &[0x71, 0x73]);
                pc.hw.answer(RamCause::NotVerified, &[]);
                pc.hw.world().modules[0].look.color = BLUE;
                let blue = vec![change("ram/71", look("static", BLUE))];
                let changed = background(scope, || pc.apply(blue));
                pc.hw.wait_ram_requests(2);
                changed
            },
        );
        let seen = |result: ApplyResult| {
            let light = find(&result.state, "ram/71");
            (light.look.color, light.remembered, light.unsaved)
        };
        assert_eq!(seen(ended(&changed)), (RED, true, true));
        assert_eq!(seen(read.unwrap()), (BLUE, false, true));
    });
    assert_eq!(pc.hw.calls().len(), 3);
}

#[test]
fn con_cambios_seguidos_se_deja_de_leer_a_la_tercera() {
    let pc = &Pc::with_ram("tres-lecturas");
    thread::scope(|scope| {
        let mut held = pc.hw.hold();
        let read = background(scope, || pc.engine.read_ram());
        for color in [BLUE, RED, BLUE] {
            held.wait_start();
            let changes = vec![change("ram/71", look("static", color))];
            let changed = background(scope, || pc.apply(changes));
            pc.hw.wait_ram_requests(2);
            // Detiene la lectura siguiente y suelta esta.
            held = pc.hw.hold();
            assert_eq!(ended(&changed).errors, []);
        }
        let read = ended(&read);
        let busy = LightError::Busy.to_string();
        assert_eq!(read.errors, [DeviceError::new("Memoria RAM", busy)]);
        assert_eq!(find(&read.state, "ram/71").look.color, BLUE);
    });
    assert_eq!(pc.hw.calls().len(), 6);
}

#[test]
fn la_lectura_automatica_calla() {
    let pc = Pc::new("automatica");
    let before = pc.engine.get_state();
    for (host, game) in [
        (RamHost::None, None),
        (RamHost::DriverMissing, None),
        (RamHost::Ready, Some("VALORANT")),
    ] {
        {
            let mut world = pc.hw.world();
            (world.host, world.game) = (host, game);
        }
        assert!(!pc.engine.read_ram_quietly(), "{host:?}: no hay nada nuevo");
        assert_eq!(pc.hw.calls(), []);
    }
    pc.hw.world().game = None;
    assert_eq!(pc.engine.get_state(), before);

    // Si ha llegado a empezar, la interfaz puede estar enseñando que busca.
    for error in [no_service(), LightError::Unknown] {
        pc.hw.fail_ram(error);
        assert!(pc.engine.read_ram_quietly());
        assert_eq!(pc.engine.get_state(), before);
    }
    // Lo mismo, pedido por el usuario, se explica.
    pc.hw.fail_ram(no_service());
    let error = DeviceError::new("Memoria RAM", no_service().to_string());
    assert_eq!(pc.engine.read_ram().errors, [error]);

    // Tampoco dice nada si no se puede guardar lo leído.
    fs::create_dir(pc.data.join("settings.json")).unwrap();
    assert!(pc.engine.read_ram_quietly());
    let state = pc.engine.get_state();
    assert_eq!((state.ram, state.notices), (RamState::Ready, vec![]));
}

/// Al instalar PawnIO o cerrar el juego con la app abierta.
#[test]
fn la_lectura_automatica_que_no_se_pudo_hacer_queda_pendiente_una_vez() {
    let pc = Pc::new("pendiente");
    assert!(!pc.engine.take_pending_read(), "nada la ha impedido");
    for (host, game) in [
        (RamHost::DriverMissing, None),
        (RamHost::Ready, Some("VALORANT")),
    ] {
        let set = |host, game| {
            let mut world = pc.hw.world();
            (world.host, world.game) = (host, game);
        };
        set(host, game);
        assert!(!pc.engine.read_ram_quietly());
        assert!(!pc.engine.take_pending_read(), "sigue sin poderse");
        set(RamHost::Ready, None);
        assert!(pc.engine.take_pending_read());
        // Aunque esa lectura falle: si no, se repetiría sin fin.
        assert!(!pc.engine.take_pending_read());

        // Tampoco queda si mientras tanto la ha leído el usuario.
        set(host, game);
        pc.engine.read_ram_quietly();
        set(RamHost::Ready, None);
        assert_eq!(pc.engine.read_ram().errors, []);
        assert!(!pc.engine.take_pending_read());
    }
}

#[test]
fn buscando_solo_si_no_se_sabe_nada() {
    let mut pc = Pc::new("buscando");
    // Falla y se sigue sin saber nada; la siguiente no encuentra ninguna.
    for (cause, after) in [
        (RamCause::Bus, RamState::Unread),
        (RamCause::NotFound, RamState::Empty),
    ] {
        pc.hw.answer(cause, &[]);
        assert_eq!(pc.state_while_reading().ram, RamState::Reading);
        assert_eq!(pc.engine.get_state().ram, after);
    }
    assert_eq!(pc.state_while_reading().ram, RamState::Empty);
    assert_eq!(pc.engine.get_state().ram, RamState::Ready);
    // Queda guardado para la próxima vez que se abra la app.
    pc.restart();
    let state = pc.state_while_reading();
    assert_eq!((state.ram, state.lights.len()), (RamState::Ready, 4));
}

/// Con sus luces ya en la lista, es lo único que lo dice.
#[test]
fn leyendo_aunque_ya_se_conozcan_sus_luces() {
    let mut pc = Pc::with_ram("leyendo");
    pc.restart();
    assert!(!pc.engine.get_state().ram_reading);
    assert!(pc.state_while_reading().ram_reading);
    assert!(!pc.engine.get_state().ram_reading);
    assert!(!pc.engine.read_ram().state.ram_reading);
}

/// El usuario puede pedir una lectura antes de que acabe la automática.
#[test]
fn buscando_hasta_que_acaba_la_ultima_lectura() {
    let pc = &Pc::new("dos-lecturas");
    thread::scope(|scope| {
        let (first, second) = (pc.hw.hold(), pc.hw.hold());
        let automatic = background(scope, || pc.engine.read_ram_quietly());
        first.wait_start();
        let asked = background(scope, || pc.engine.read_ram());
        pc.hw.wait_ram_requests(2);
        pc.hw.answer(RamCause::Bus, &[]);
        drop(first);
        assert!(ended(&automatic));
        assert_eq!(pc.engine.get_state().ram, RamState::Reading);
        second.wait_start();
        drop(second);
        assert_eq!(ended(&asked).state.ram, RamState::Ready);
    });
}

#[test]
fn recordada_hasta_leerla() {
    let mut pc = Pc::with_ram("recordada");
    let remembered = |state: State| ["ram/71", "ram/73"].map(|id| find(&state, id).remembered);
    let blue = || ["ram/71", "ram/73"].map(|id| change(id, look("static", BLUE)));
    assert_eq!(remembered(pc.engine.get_state()), [false, false]);
    pc.restart();
    assert_eq!(remembered(pc.state_while_reading()), [true, true]);
    assert_eq!(remembered(pc.engine.get_state()), [false, false]);

    // Un cambio verificado dice cómo está lo que se ha cambiado, no lo demás.
    pc.restart();
    assert_eq!(
        remembered(pc.apply(vec![off("ram/71")]).state),
        [false, true]
    );
    // Una lectura a medias no ha terminado.
    pc.hw.answer(RamCause::Bus, &[0x73]);
    assert_eq!(remembered(pc.engine.read_ram().state), [false, true]);
    assert_eq!(remembered(pc.engine.read_ram().state), [false, false]);

    // Si es seguro que no se ha tocado, se sigue sabiendo cómo está; si puede haber cambiado, no.
    pc.hw.answer(RamCause::BusBusy, &[]);
    assert_eq!(remembered(pc.apply(blue().into()).state), [false, false]);
    pc.hw.answer(RamCause::NotVerified, &[0x71]);
    assert_eq!(remembered(pc.apply(blue().into()).state), [false, true]);
    assert_eq!(remembered(pc.engine.read_ram().state), [false, false]);
}

/// La petición que tiene que esperar a que acabe el cambio.
fn waiting(close: Close) -> u64 {
    match close {
        Close::Wait(request) => request,
        other => panic!("no hay que esperar: {other:?}"),
    }
}

#[test]
fn sin_cambios_se_cierra_al_momento_y_ya_no_empieza_ninguno() {
    let pc = Pc::with_ram("cerrar-ya");
    assert_eq!(pc.engine.request_close(), Close::Now);
    let apply = pc.engine.apply_looks(vec![off("msi:1/jrgb1")]);
    assert_eq!(apply, Err(LightError::Busy));
    assert_eq!(pc.hw.calls(), []);
    // Si la ventana siguiera ahí, se podría volver a cerrar.
    assert_eq!(pc.engine.request_close(), Close::Now);
}

#[test]
fn para_cerrar_se_espera_al_cambio_en_curso() {
    let pc = &Pc::with_ram("cerrar-cambio");
    thread::scope(|scope| {
        let change = || pc.apply(vec![off("msi:1/jrgb1")]);
        let (result, exit) = pc.during(change, || {
            let request = waiting(pc.engine.request_close());
            let exit = background(scope, move || {
                (pc.engine.wait_to_close(request, LONG), pc.settings())
            });
            assert!(is_waiting(&exit), "no ha esperado");
            // Que se rechace otro cambio no dice nada de cómo acaba el primero.
            let other = pc.engine.apply_looks(vec![off("msi:1/jrgb2")]);
            assert_eq!(other, Err(LightError::Busy));
            exit
        });
        assert_eq!(result.unwrap().errors, []);
        // En cuanto acaba, sin agotar el límite.
        let (exit, saved) = exit.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(exit);
        // Al volver no quedaba nada por escribir, tampoco los ajustes.
        assert_eq!(saved, pc.settings());
    });
    // Mientras la app termina no empieza nada que se pueda cortar.
    pc.hw.calls();
    let late = pc.engine.apply_looks(vec![off("msi:1/jrgb2")]);
    assert_eq!(late, Err(LightError::Busy));
    assert_eq!(pc.hw.calls(), []);
}

/// Buscar los aparatos puede tardar si uno no contesta, y un cambio en curso va antes.
#[test]
fn para_cerrar_se_espera_a_que_se_guarde_un_nombre() {
    let pc = &Pc::with_ram("cerrar-nombre");
    thread::scope(|scope| {
        let busy = pc.engine.memory();
        let naming = pc.start_naming(scope, "Derecha");
        let request = waiting(pc.engine.request_close());
        let exit = background(scope, move || {
            (pc.engine.wait_to_close(request, LONG), pc.settings())
        });
        assert!(is_waiting(&exit), "no ha esperado");
        drop(busy);
        let (exit, saved) = ended(&exit);
        assert!(exit);
        assert_eq!(saved.names["ram/71"], "Derecha");
        assert!(ended(&naming).is_ok());
    });

    let pc = &Pc::with_ram("cerrar-cambio-y-nombre");
    thread::scope(|scope| {
        let change = || pc.apply(vec![off("msi:1/jrgb1")]);
        let (_, close) = pc.during(change, || {
            pc.start_naming(scope, "Derecha");
            pc.engine.request_close()
        });
        assert!(pc.engine.wait_to_close(waiting(close), LONG));
        assert_eq!(pc.settings().names["ram/71"], "Derecha");
    });
}

/// Si no, se perdería sin decirlo.
#[test]
fn un_nombre_que_no_se_guarda_anula_el_cierre() {
    let pc = &Pc::with_ram("nombre-sin-guardar");
    pc.hw.world().modules.clear();
    pc.hw.answer(RamCause::NotFound, &[]);
    pc.engine.read_ram();
    thread::scope(|scope| {
        let busy = pc.engine.memory();
        let naming = pc.start_naming(scope, "Derecha");
        let request = waiting(pc.engine.request_close());
        drop(busy);
        assert!(!pc.engine.wait_to_close(request, LONG));
        assert!(ended(&naming).is_err());
    });
    assert_eq!(pc.engine.request_close(), Close::Now);
}

#[test]
fn un_cambio_con_errores_anula_el_cierre() {
    let pc = Pc::with_ram("cierre-anulado");
    pc.hw.world().devices[0].apply_error = Some(LightError::NotVerified);
    let (errors, close) = pc.close_during_change();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(!pc.engine.wait_to_close(waiting(close), LONG));

    // La app sigue como si nada, y se puede volver a cerrar durante otro cambio.
    pc.hw.world().devices[0].apply_error = None;
    assert_eq!(pc.apply(vec![off("msi:1/jrgb2")]).errors, []);
    let (errors, close) = pc.close_during_change();
    assert_eq!(errors, []);
    assert!(pc.engine.wait_to_close(waiting(close), LONG));
}

#[test]
fn pedir_el_cierre_varias_veces_deja_una_sola_espera() {
    let pc = Pc::with_ram("cierre-repetido");
    let change = || pc.apply(vec![off("msi:1/jrgb1")]);
    let (_, closes) = pc.during(change, || [(); 3].map(|()| pc.engine.request_close()));
    let request = waiting(closes[0]);
    assert_eq!(closes[1..], [Close::Waiting; 2]);
    // El cambio ya ha acabado, pero quien esperaba aún no se ha enterado: sale él.
    assert_eq!(pc.engine.request_close(), Close::Waiting);
    assert!(pc.engine.wait_to_close(request, LONG));
}

/// La espera de un cierre anulado puede despertar cuando ya se ha pedido otro.
#[test]
fn una_espera_antigua_no_decide_sobre_el_cierre_nuevo() {
    let pc = Pc::with_ram("cierre-antiguo");
    pc.hw.world().devices[0].apply_error = Some(LightError::NotVerified);
    let old = waiting(pc.close_during_change().1);
    pc.hw.world().devices[0].apply_error = None;
    assert_eq!(pc.apply(vec![]).errors, []);

    let change = || pc.apply(vec![off("msi:1/jrgb1")]);
    let (_, (new, exits, waited)) = pc.during(change, || {
        let new = pc.engine.request_close();
        let start = Instant::now();
        let limit = Duration::from_secs(2);
        (new, pc.engine.wait_to_close(old, limit), start.elapsed())
    });
    // El nuevo tiene quien lo espere, con su propio límite, y el antiguo se retira enseguida.
    let new = waiting(new);
    assert!(!exits, "sale con el cambio a medias");
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    assert!(!pc.engine.wait_to_close(old, LONG), "saldría dos veces");
    assert!(pc.engine.wait_to_close(new, LONG));
}

#[test]
fn un_panico_no_impide_cerrar_la_app() {
    let pc = Pc::with_ram("cierre-panico");
    pc.hw.world().panics = true;
    let change = || pc.apply(vec![off("msi:1/jrgb1")]);
    let (result, close) = pc.during(change, || pc.engine.request_close());
    assert!(result.is_err());
    assert!(!pc.engine.wait_to_close(waiting(close), LONG));
    assert_eq!(pc.apply(vec![off("msi:1/jrgb1")]).errors, []);
    assert_eq!(pc.engine.request_close(), Close::Now);
}

#[test]
fn la_espera_para_cerrar_tiene_un_limite() {
    let pc = Pc::with_ram("cierre-limite");
    pc.hw.world().devices[0].apply_error = Some(LightError::NotVerified);
    let limit = Duration::from_millis(60);
    let change = || pc.apply(vec![off("msi:1/jrgb1")]);
    let (_, (exit, waited)) = pc.during(change, || {
        let close = pc.engine.request_close();
        let start = Instant::now();
        let exit = matches!(close, Close::Wait(n) if pc.engine.wait_to_close(n, limit));
        (exit, start.elapsed())
    });
    assert!(exit && waited >= limit, "{exit} {waited:?}");
    // Ya se está saliendo: que el cambio falle después no lo anula.
    let late = pc.engine.apply_looks(vec![off("msi:1/jrgb1")]);
    assert_eq!(late, Err(LightError::Busy));
}

#[test]
fn luz_desconectada_durante_la_edicion() {
    let pc = Pc::with_ram("desconectada");
    let before = pc.engine.get_state();
    pc.hw.world().devices.clear();
    let result = pc.apply(vec![
        off("msi:1/jrgb1"),
        off("msi:1/jrgb2"),
        off("nada"),
        off("ram/71"),
    ]);
    assert!(find(&result.state, "ram/71").look.is_off());
    let errors: Vec<(&str, &str)> = result
        .errors
        .iter()
        .map(|e| (e.device.as_str(), e.message.as_str()))
        .collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    // Se le llama por su nombre, y una sola vez aunque tuviera dos luces.
    assert_eq!(errors[0].0, find(&before, "msi:1/jrgb1").device);
    assert!(errors[0].1.starts_with("Ya no se encuentra"), "{errors:?}");
    // Ni está ni se avisa de que no conteste.
    assert!(result.state.unreachable.is_empty() && result.state.notices.is_empty());
}

#[test]
fn una_luz_que_falta_no_detiene_a_las_demas_de_su_aparato() {
    let pc = Pc::with_ram("una-falta");
    let result = pc.apply(
        ["msi:1/jrgb9", "msi:1/jrgb1", "ram/70", "ram/71"]
            .map(off)
            .to_vec(),
    );
    for id in ["msi:1/jrgb1", "ram/71"] {
        assert!(find(&result.state, id).look.is_off(), "{id}");
    }
    let errors: Vec<(&str, bool)> = result
        .errors
        .iter()
        .map(|e| {
            (
                e.device.as_str(),
                e.message.contains("No se encuentra la luz"),
            )
        })
        .collect();
    assert_eq!(errors, [("Placa", true), ("Memoria RAM", true)]);
    pc.hw.calls();
    // Si no queda ninguna, no se escribe.
    assert_eq!(pc.apply(vec![off("msi:1/jrgb9")]).errors.len(), 1);
    assert_eq!(pc.hw.calls(), []);
}

const SERIAL: &str = "7E2700000000";
const DARK_BOARD: &[u8] =
    include_bytes!("../../../docs/estado-original-2026-12-21/placa-apagada.bin");

const LIT_BOARD: &[u8] =
    include_bytes!("../../../docs/estado-original-2026-12-21/placa-encendida.bin");

/// Una placa con sus dos memorias.
#[derive(Clone)]
struct Board(Arc<Mutex<Memories>>);

struct Memories {
    /// Lo que se ve.
    now: Vec<u8>,
    /// Lo que queda al apagar el PC del todo.
    saved: Vec<u8>,
    sent: usize,
}

impl Board {
    /// Apagada, salvo lo que se le ponga: posición y bytes.
    fn new(bytes: &[(usize, &[u8])]) -> Self {
        let mut now = DARK_BOARD.to_vec();
        for (at, bytes) in bytes {
            now[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        let saved = now.clone();
        Self(Arc::new(Mutex::new(Memories {
            now,
            saved,
            sent: 0,
        })))
    }

    fn memories(&self) -> MutexGuard<'_, Memories> {
        self.0.lock().unwrap()
    }

    fn engine(&self, data: &Folder) -> Engine<RealDrivers> {
        Engine::new(RealDrivers(self.clone()), data.0.clone())
    }
}

impl HidPort for Board {
    fn get_feature(&mut self, _: u8, buf: &mut [u8]) -> Result<usize, LightError> {
        let report = &self.memories().now;
        buf[..report.len()].copy_from_slice(report);
        Ok(report.len())
    }
    fn send_feature(&mut self, data: &[u8]) -> Result<(), LightError> {
        let mut memories = self.memories();
        memories.sent += 1;
        memories.now = data.to_vec();
        memories.now[184] = 0;
        if data[184] == 1 {
            memories.saved = memories.now.clone();
        }
        Ok(())
    }
    fn settle(&mut self, _: Duration) {}
}

/// El controlador de verdad, sobre una placa simulada.
struct RealDrivers(Board);

impl Hardware for RealDrivers {
    fn scan(&self) -> Scan {
        let board = Found {
            device_id: format!("msi:{SERIAL}"),
            kind: Kind::Board,
            name: "MSI PRO B650M-P".into(),
            driver: Box::new(Msi::open(self.0.clone(), SERIAL).unwrap()),
        };
        Scan {
            found: vec![board],
            ..Scan::default()
        }
    }
    fn ram_host(&self) -> RamHost {
        RamHost::Ready
    }
    fn ram(&self, _: &RamRequest) -> Result<RamReport, LightError> {
        panic!("no se usa")
    }
    fn game(&self) -> Option<&'static str> {
        None
    }
}

/// Todas las luces apagadas, como las pide «Apagar todo».
fn all_off(lights: &[Light]) -> Vec<Change> {
    lights.iter().map(|l| off(&l.id)).collect()
}

/// Todas como estaban, como las pide «Deshacer».
fn all_back(lights: &[Light]) -> Vec<Change> {
    let back = |l: &Light| change(&l.id, l.look.clone());
    lights.iter().map(back).collect()
}

/// Lo puso otro programa y, una vez quitado, la luz ya no lo tiene.
#[test]
fn un_efecto_que_ya_no_se_puede_poner_no_detiene_a_las_demas_luces() {
    let pc = Pc::with_ram("efecto-ajeno");
    pc.hw.world().modules[0].look.effect = "fx-6".into();
    pc.hw.world().modules[1].look.effect = "static".into();
    let ram: Vec<Light> = pc.engine.read_ram().state.lights.split_off(2);
    pc.engine.rename_light("ram/71", "Derecha").unwrap();
    assert_eq!(pc.apply(all_off(&ram)).errors, []);
    pc.hw.calls();
    let back = pc.apply(all_back(&ram));
    assert_eq!(asked(&pc.hw.calls()), [0x73]);
    assert_eq!(find(&back.state, "ram/73").look, ram[1].look);

    let data = Folder::new("zona-ajena");
    let red = |mode| [mode, 255, 0, 0, 0x28, 255, 0, 0, 0x80, 0];
    let zones = [(1, 1), (134, 1), (31, 10), (42, 1)].map(|(at, mode)| (at, red(mode)));
    let board = Board::new(&zones.each_ref().map(|(at, bytes)| (*at, &bytes[..])));
    let engine = board.engine(&data);
    let before = engine.get_state().lights;
    assert_eq!(engine.apply_looks(all_off(&before)).unwrap().errors, []);
    let board_back = engine.apply_looks(all_back(&before)).unwrap();
    let effects: Vec<&str> = board_back
        .state
        .lights
        .iter()
        .map(|l| l.look.effect.as_str())
        .collect();
    assert_eq!(effects, ["static", "static", OFF, "static"]);

    // Se dice cuál es, y las demás sí han cambiado.
    for (result, name) in [(back, "Derecha"), (board_back, "JARGB 1")] {
        let [error] = &result.errors[..] else {
            panic!("{:?}", result.errors);
        };
        assert!(error.message.contains(name), "{error:?}");
        assert!(!error.message.contains("No se ha cambiado"), "{error:?}");
    }
}

/// Lo que ha puesto otro programa no se sabe volver a poner: «Encender» recupera lo que había antes.
#[test]
fn un_efecto_ajeno_no_borra_el_ultimo_propio() {
    let blue = look("static", BLUE);
    let mut pc = Pc::with_ram("propio-ram");
    let ids = ["ram/71", "ram/73"];
    let all_blue = ids.map(|id| change(id, blue.clone())).to_vec();
    assert_eq!(pc.apply(all_blue).errors, []);
    for module in &mut pc.hw.world().modules {
        module.look = look(MIXED, RED);
    }
    assert_eq!(pc.engine.read_ram().errors, []);
    assert_eq!(pc.apply(ids.map(off).to_vec()).errors, []);
    pc.restart();
    for id in ids {
        assert_eq!(pc.light(id).last_on, blue, "{id}");
    }

    let data = Folder::new("propio-placa");
    let board = Board::new(&[]);
    let engine = board.engine(&data);
    let lights = engine.get_state().lights;
    let to_blue = |l: &Light| change(&l.id, blue.clone());
    let all_blue = lights.iter().map(to_blue).collect();
    assert_eq!(engine.apply_looks(all_blue).unwrap().errors, []);
    {
        let mut memories = board.memories();
        memories.now = DARK_BOARD.to_vec();
        memories.now[74..84].copy_from_slice(&[0x25, 0, 0, 0, 0xa9, 0, 0, 0, 0xbf, 0]);
    }
    let direct = engine.get_state().lights;
    assert!(direct.iter().all(|l| l.look.effect == "fx-37"));
    // Basta con cambiar una para que las demás dejen de verse.
    let first = vec![off(&direct[0].id)];
    assert_eq!(engine.apply_looks(first).unwrap().errors, []);
    let dark = board.engine(&data).get_state().lights;
    assert_eq!(dark.len(), 4);
    for light in dark {
        assert!(light.look.is_off(), "{light:?}");
        let on = &light.last_on;
        assert_eq!(
            (on.effect.as_str(), on.color),
            ("static", BLUE),
            "{light:?}"
        );
    }
}

/// Si no, al encender el PC volvería lo que hay en la memoria permanente.
#[test]
fn lo_leido_en_la_placa_no_cuenta_como_guardado() {
    let data = Folder::new("placa-sin-guardar");
    // Otro programa la ha apagado sin guardar.
    let board = Board::new(&[]);
    board.memories().saved = LIT_BOARD.to_vec();
    let mut engine = board.engine(&data);
    let lights = engine.get_state().lights;
    assert!(lights.iter().all(|l| l.look.is_off()));
    let put_out = |engine: &Engine<RealDrivers>| {
        let result = engine.apply_looks(all_off(&lights)).unwrap();
        assert_eq!(result.errors, []);
        std::mem::take(&mut board.memories().sent)
    };
    assert_eq!(put_out(&engine), 2);
    for at in [1, 134, 31, 42] {
        let saved = &board.memories().saved;
        assert_eq!(saved[at..at + 4], [1, 0, 0, 0], "{at}");
    }
    // Ya consta, también al volver a abrir la app.
    assert_eq!(put_out(&engine), 0);
    engine = board.engine(&data);
    assert_eq!(put_out(&engine), 0);

    // Otro programa la enciende y la vuelve a apagar: puede haber guardado solo lo primero. La app se
    // cierra entre una cosa y otra sin haber cambiado nada.
    for color in [255, 0] {
        board.memories().now[2] = color;
        engine = board.engine(&data);
        engine.get_state();
    }
    assert_eq!(put_out(&engine), 2);
    assert_eq!(put_out(&engine), 0);
}

#[test]
fn solo_se_reenvia_lo_que_no_consta_guardado() {
    let pc = Pc::new("reenviar");
    let both = |first: Change| vec![first, off("msi:1/jrgb2")];
    pc.hw.world().devices[0].lights[1].look = look(OFF, RED);
    let red = || change("msi:1/jrgb1", look("static", RED));
    assert_eq!(pc.apply(both(red())).errors, []);
    let keys = |keys: &[&str]| keys.iter().map(ToString::to_string).collect::<Vec<_>>();
    let all = keys(&["jrgb1", "jrgb2"]);
    let sent = Call::Apply(BOARD, all.clone());
    assert_eq!(pc.hw.calls(), [Call::Resend(BOARD, all.clone()), sent]);

    // Guardadas las dos: lo que cambia ya se envía sin pedirlo.
    for color in [RED, BLUE] {
        let changes = both(change("msi:1/jrgb1", look("static", color)));
        assert_eq!(pc.apply(changes).errors, []);
        assert_eq!(pc.hw.calls(), [Call::Apply(BOARD, all.clone())]);
    }
}

/// Lo de otro programa se conserva, pero no se guarda por él.
#[test]
fn un_efecto_ajeno_de_la_placa_no_se_reenvia() {
    let data = Folder::new("placa-ajena");
    let board = Board::new(&[(31, &[30, 255, 0, 0, 0x28])]);
    let engine = board.engine(&data);
    let lights = engine.get_state().lights;
    let kept: Vec<Light> = lights
        .into_iter()
        .filter(|l| l.look.effect == "fx-30")
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(engine.apply_looks(all_back(&kept)).unwrap().errors, []);
    assert_eq!(board.memories().sent, 0);
}

/// Los ajustes con los que se genera el ejemplo.
fn example_settings() -> Settings {
    let board = |key: &str| format!("msi:{SERIAL}/{key}");
    let ram = |module, effect: &str, brightness| RamModule {
        module,
        look: Look {
            brightness,
            ..look(effect, BLUE)
        },
    };
    let mut breathing = look("breathing", Rgb { r: 0, g: 255, b: 0 });
    breathing.length = 120;
    let mut settings = Settings::default();
    settings.rename(&board("jargb1"), "Ventiladores");
    settings.hidden = [board("jrgb2")].into();
    settings.last_on = [(board("jargb2"), breathing)].into();
    settings.ram = vec![ram(0x71, "static", 50), ram(0x73, OFF, 100)];
    settings.ram_checked = true;
    settings
}

#[test]
fn estado_igual_que_el_fixture() {
    let data = Folder::new("fixture");
    example_settings()
        .save(&data.0.join("settings.json"))
        .unwrap();
    // JRGB1: respiración naranja al 80 % y velocidad 50. JARGB 1: onda arcoíris, 60 LED.
    let board = Board::new(&[
        (1, &[2, 255, 96, 0, 8 << 2 | 1, 255, 96, 0, 0x80, 0]),
        (31, &[26, 255, 0, 0, 10 << 2 | 2, 255, 0, 0, 0, 0, 60]),
    ]);
    let state = board.engine(&data).get_state();

    assert_eq!(state.lights.len(), 6);
    assert!(state.lights.iter().any(|l| l.hidden && l.look.is_off()));
    let renamed = |l: &Light| l.kind == Kind::Board && l.name != l.port;
    assert!(state.lights.iter().any(renamed));
    assert!(state.lights.iter().any(|l| l.name == "RAM 2"));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/state.fixture.json");
    let text = fs::read_to_string(&path).unwrap_or_default();
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    assert!(
        serde_json::to_value(&state).unwrap() == saved,
        "{} ya no es lo que recibe la interfaz. Debe contener:\n{}",
        path.display(),
        serde_json::to_string_pretty(&state).unwrap()
    );
}

#[test]
fn se_dice_lo_que_hay_y_no_se_puede_configurar() {
    let pc = Pc::new("no-compatible");
    let told = |host, answer: Option<RamCause>| {
        pc.hw.world().host = host;
        if let Some(cause) = answer {
            pc.hw.answer(cause, &[]);
            pc.engine.read_ram();
        }
        pc.engine.get_state().unsupported
    };
    // Sin haberla leído no se sabe si es compatible.
    assert_eq!(told(RamHost::Ready, None), Vec::<String>::new());
    assert_eq!(told(RamHost::DriverMissing, None), Vec::<String>::new());
    assert_eq!(told(RamHost::None, None), [NO_RAM_HOST]);
    // Da igual que no conteste nada o que lo que contesta no se conozca.
    assert_eq!(
        told(RamHost::Ready, Some(RamCause::NotFound)),
        [NO_RAM_LIGHTS]
    );
    assert_eq!(
        told(RamHost::Ready, Some(RamCause::WrongDevice)),
        [NO_RAM_LIGHTS]
    );
    // La placa va primero.
    pc.hw.world().unsupported = vec!["ASUS X: no".into()];
    assert_eq!(told(RamHost::None, None), ["ASUS X: no", NO_RAM_HOST]);
}

#[test]
fn el_resultado_en_json() {
    let pc = Pc::new("json");
    pc.hw.world().host = RamHost::DriverMissing;
    let json = serde_json::to_value(pc.apply(vec![off("ram/71")])).unwrap();
    assert_eq!(json["state"]["ram"], "driverMissing");
    assert_eq!(json["errors"][0]["device"], "Memoria RAM");
    assert!(json["errors"][0]["message"].is_string());
    assert_eq!(serde_json::to_value(RamState::Reading).unwrap(), "reading");
    let change: Change = serde_json::from_value(serde_json::json!({
        "id": "ram/71",
        "look": { "effect": "static", "color": "#ff0000", "brightness": 100, "speed": 50, "length": 0 }
    }))
    .unwrap();
    assert_eq!(change, super::tests::change("ram/71", look("static", RED)));
}
