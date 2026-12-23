//! El motor: une los aparatos USB, la RAM y los ajustes. No sabe nada de ventanas.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lightkilla_core::detect::{Found, Kind, Scan, Unopened, notice};
use lightkilla_core::ram::{RamCause, RamReport, RamRequest, ram_light, same_ram_look};
use lightkilla_core::settings::{RamModule, Settings, retry, write_whole};
use lightkilla_core::{Driver, Effect, LightError, LightState, Look, Rgb};
use serde::{Deserialize, Serialize};

/// La RAM cuenta como un solo aparato, con una luz por módulo.
const RAM_ID: &str = "ram";
const RAM_NAME: &str = "Memoria RAM";
/// Por qué no salen luces de la RAM. No dicen que las tenga: sin preguntarle, no se sabe.
const NO_RAM_HOST: &str = "Memoria RAM: LightKilla solo puede configurarla en placas AMD.";
const NO_RAM_LIGHTS: &str = "Memoria RAM: no ha contestado ninguna luz que LightKilla conozca.";
/// Va en lugar del aparato cuando lo que falla son los ajustes.
const SETTINGS_NAME: &str = "Ajustes";
/// Para un aparato o una luz que estaba y ya no aparece.
const GONE: &str = "Ya no se encuentra, así que no se ha cambiado. Vuelve a intentarlo y, si sigue \
                    igual, reinicia el PC.";
/// Para un aparato que no se ha podido abrir porque no responde.
const MUTE: &str = "No responde, así que no se ha cambiado. Cierra otros programas de luces y \
                    vuelve a intentarlo.";
/// Lecturas de la RAM que se hacen, como mucho, si se va cambiando a la vez.
const READ_ATTEMPTS: usize = 3;

/// Lo que el motor necesita del PC.
pub trait Hardware: Send + Sync {
    /// Los aparatos USB, recién abiertos, y los que no se han podido abrir.
    fn scan(&self) -> Scan;
    fn ram_host(&self) -> RamHost;
    /// Hace una petición al servicio de la RAM, que las atiende de una en una. Con
    /// [`LightError::Unknown`] no se sabe qué ha llegado a hacer; cualquier otro error asegura que
    /// no ha empezado.
    fn ram(&self, req: &RamRequest) -> Result<RamReport, LightError>;
    /// El juego con antitrampas que está abierto.
    fn game(&self) -> Option<&'static str>;
}

/// Si este PC permite configurar la RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamHost {
    /// La placa no es AMD.
    None,
    /// Falta PawnIO.
    DriverMissing,
    Ready,
}

/// Una luz, como la recibe la interfaz.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Light {
    /// `<aparato>/<clave>`
    pub id: String,
    pub device_id: String,
    pub kind: Kind,
    /// Nombre del aparato.
    pub device: String,
    /// Dónde está conectada.
    pub port: String,
    /// El que le ha puesto el usuario o, si no, el de serie.
    pub name: String,
    pub hidden: bool,
    /// No se ha comprobado que siga así: es el aspecto que se leyó o cambió por última vez.
    pub remembered: bool,
    /// El último cambio que se le pidió falló cuando ya podía haberse escrito algo: puede verse como
    /// se pidió y no estar guardado. Lo quita un cambio verificado.
    pub unsaved: bool,
    pub effects: Vec<Effect>,
    pub brightness_step: u8,
    pub speed_step: u8,
    pub max_length: u8,
    pub look: Look,
    /// El que recupera «Encender». Su efecto siempre está en `effects`.
    pub last_on: Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RamState {
    /// La placa no es AMD.
    None,
    /// Falta PawnIO.
    DriverMissing,
    /// Aún no se sabe qué hay y se está buscando.
    Reading,
    /// Aún no se sabe qué hay.
    Unread,
    /// Se ha buscado y no hay ningún módulo con luz.
    Empty,
    /// Sus luces están en la lista.
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub lights: Vec<Light>,
    pub ram: RamState,
    /// Se está leyendo la RAM: lo que se sabe de ella puede cambiar en cuanto acabe.
    pub ram_reading: bool,
    /// Los aparatos conectados que no se han podido abrir o leer: sus luces no están en la lista.
    pub unreachable: Vec<String>,
    /// No se ha podido buscar ningún aparato USB.
    pub search_failed: bool,
    /// Lo que hay en el PC y no se puede configurar, o no del todo: puede haber más luces que las de
    /// la lista.
    pub unsupported: Vec<String>,
    /// Lo que pasa ahora: el de los ajustes sale en toda la sesión; el de un aparato, mientras le
    /// pase.
    pub notices: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Change {
    pub id: String,
    pub look: Look,
}

/// Algo que no se ha podido hacer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceError {
    /// El mismo texto que [`Light::device`]: dice a la interfaz qué cambios siguen pendientes.
    /// Si no es cosa de un aparato, uno que no lleva ninguna luz.
    pub device: String,
    pub message: String,
}

impl DeviceError {
    fn new(device: &str, message: String) -> Self {
        Self {
            device: device.into(),
            message,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ApplyResult {
    pub state: State,
    pub errors: Vec<DeviceError>,
}

/// Clave de una luz dentro de su aparato y aspecto que se le pide.
type Changes = Vec<(String, Look)>;

/// Un aparato ya leído.
struct Device {
    id: String,
    kind: Kind,
    name: String,
    lights: Vec<LightState>,
}

/// Lo que se saca de una pasada por los aparatos USB.
struct Visit {
    devices: Vec<Device>,
    problems: Problems,
    errors: Vec<DeviceError>,
}

/// Lo que no se ha podido abrir o leer.
struct Problems {
    unopened: Vec<Unopened>,
    unsupported: Vec<String>,
    /// Por qué no se ha podido buscar nada.
    failure: Option<LightError>,
}

impl Problems {
    fn notices(&self) -> impl Iterator<Item = String> {
        let devices = self.unopened.iter();
        let failure = self.failure.iter().map(search_failed);
        failure.chain(devices.map(|d| notice(&d.name, &d.error)))
    }

    /// Por qué no se ha cambiado nada en el aparato con ese nombre, que no se ha podido usar.
    fn why_missing(&self, name: &str) -> String {
        let unopened = self.unopened.iter().find(|d| d.name == name);
        match (unopened.map(|d| &d.error), &self.failure) {
            (Some(LightError::NotResponding), _) => MUTE.into(),
            (Some(error), _) => error.to_string(),
            (None, Some(error)) => search_failed(error),
            (None, None) => GONE.into(),
        }
    }
}

fn search_failed(error: &LightError) -> String {
    format!("No se han podido buscar los aparatos USB. {error}")
}

/// Lo que recuerda la app.
struct Memory {
    /// Siempre el objeto que dio `Settings::load`: sabe si puede sustituir el archivo.
    settings: Settings,
    /// Lo que hay en el archivo, para no escribirlo sin motivo.
    saved: Settings,
    path: PathBuf,
    /// Aviso de la carga.
    warning: Option<String>,
    /// Nombre de los aparatos vistos, por si se desconectan con cambios sin aplicar.
    names: BTreeMap<String, String>,
    /// Módulos de la RAM que se sabe cómo están, por haberlos leído o cambiado desde que se abrió
    /// la app.
    ram_seen: BTreeSet<u8>,
    /// Cambios enviados a la RAM. Si aumenta durante una lectura, lo leído puede ser de antes.
    ram_sends: usize,
}

impl Memory {
    fn load(path: PathBuf) -> Self {
        let (settings, warning) = Settings::load(&path);
        Self {
            saved: settings.clone(),
            settings,
            path,
            warning,
            names: BTreeMap::new(),
            ram_seen: BTreeSet::new(),
            ram_sends: 0,
        }
    }

    fn save(&mut self) -> io::Result<()> {
        if self.settings != self.saved {
            self.settings.save(&self.path)?;
            self.saved.clone_from(&self.settings);
        }
        Ok(())
    }

    /// El nombre de un aparato, aunque ya no esté.
    fn name(&self, device: &str) -> &str {
        self.names.get(device).map_or("Componente", String::as_str)
    }
}

/// Qué hay que hacer cuando se pide cerrar la app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// Se puede cerrar ya.
    Now,
    /// Hay un cambio en curso: hay que llamar a [`Engine::wait_to_close`] con este número.
    Wait(u64),
    /// Ya hay quien espera para cerrarla.
    Waiting,
}

/// En qué punto está el cierre de la app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Closing {
    #[default]
    No,
    /// Cuando acabe el cambio en curso, si acaba bien. El número distingue esta petición de las
    /// anuladas, cuya espera puede no haberse enterado aún.
    Asked(u64),
    /// Ya no se anula.
    Leaving,
}

/// Quién puede cambiar algo. El cierre va con el mismo cerrojo, para que no empiece un cambio
/// que se pueda cortar.
#[derive(Default)]
struct TurnState {
    taken: bool,
    /// Nombres y luces ocultas que se están guardando.
    edits: usize,
    closing: Closing,
    /// Cierres pedidos durante un cambio.
    requests: u64,
}

impl TurnState {
    /// Hay algo a medias que se perdería al cerrar.
    fn is_busy(&self) -> bool {
        self.taken || self.edits > 0
    }
}

/// El turno para cambiar algo. Solo lo tiene uno.
#[derive(Default)]
struct Turn {
    state: Mutex<TurnState>,
    freed: Condvar,
}

impl Turn {
    /// No espera: si lo tiene otro o la app se va a cerrar, está ocupado.
    fn take(&self) -> Result<TurnGuard<'_>, LightError> {
        let mut state = self.lock();
        if state.taken || state.closing != Closing::No {
            return Err(LightError::Busy);
        }
        state.taken = true;
        Ok(TurnGuard {
            turn: self,
            edit: false,
            clean: false,
        })
    }

    /// Para guardar algo que no toca los aparatos: puede haber varios y no se rechaza ninguno.
    fn edit(&self) -> TurnGuard<'_> {
        self.lock().edits += 1;
        TurnGuard {
            turn: self,
            edit: true,
            clean: false,
        }
    }

    fn lock(&self) -> MutexGuard<'_, TurnState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Devuelve el turno al acabar, sea como sea.
struct TurnGuard<'a> {
    turn: &'a Turn,
    /// Viene de [`Turn::edit`].
    edit: bool,
    /// El cambio ha acabado sin errores. Si no, la app no se cierra, para que se puedan leer.
    clean: bool,
}

impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.turn.lock();
        match self.edit {
            true => state.edits -= 1,
            false => state.taken = false,
        }
        if !self.clean && matches!(state.closing, Closing::Asked(_)) {
            state.closing = Closing::No;
        }
        drop(state);
        self.turn.freed.notify_all();
    }
}

/// Cuenta una lectura de la RAM hasta que acaba, sea como sea.
struct ReadingGuard<'a>(&'a AtomicUsize);

impl<'a> ReadingGuard<'a> {
    fn start(readings: &'a AtomicUsize) -> Self {
        readings.fetch_add(1, Ordering::SeqCst);
        Self(readings)
    }
}

impl Drop for ReadingGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Engine<H: Hardware> {
    hw: H,
    data_dir: PathBuf,
    /// Lo tiene quien está cambiando algo. Un segundo cambio no espera: se rechaza.
    turn: Turn,
    /// Solo usa los aparatos quien lo tiene, salvo para leer la RAM, que puede tardar mucho.
    memory: Mutex<Memory>,
    /// Lecturas de la RAM en curso.
    readings: AtomicUsize,
    /// La lectura automática no se pudo hacer: faltaba PawnIO o había un juego abierto.
    pending_read: AtomicBool,
}

impl<H: Hardware> Engine<H> {
    pub fn new(hw: H, data_dir: PathBuf) -> Self {
        Self {
            memory: Mutex::new(Memory::load(data_dir.join("settings.json"))),
            turn: Turn::default(),
            readings: AtomicUsize::new(0),
            pending_read: AtomicBool::new(false),
            hw,
            data_dir,
        }
    }

    pub fn get_state(&self) -> State {
        let mut memory = self.memory();
        let visit = self.visit(&mut memory, BTreeMap::new());
        // Lo que deja de constar como guardado no puede volver al abrir la app otra vez.
        let _ = memory.save();
        self.state(&memory, visit.devices, &visit.problems)
    }

    /// Escribe y guarda los cambios en los aparatos: primero los USB y al final la RAM, que es la que
    /// más tarda. Lo que falla en uno no detiene a los demás.
    pub fn apply_looks(&self, changes: Vec<Change>) -> Result<ApplyResult, LightError> {
        let mut turn = self.turn.take()?;
        let result = self.apply(&mut self.memory(), changes);
        turn.clean = result.errors.is_empty();
        Ok(result)
    }

    /// Lee la RAM porque lo pide el usuario: si falla, se explica.
    pub fn read_ram(&self) -> ApplyResult {
        let result = self.check_ram().and_then(|()| self.update_ram(true));
        let mut memory = self.memory();
        let mut visit = self.visit(&mut memory, BTreeMap::new());
        if let Err(error) = result {
            let error = DeviceError::new(RAM_NAME, error.to_string());
            visit.errors.push(error);
        }
        self.finish(&mut memory, visit)
    }

    /// Lee la RAM sin que nadie lo haya pedido, así que no dice si falla. Con `true`, hay que volver
    /// a pedir el estado: aunque no se sepa nada nuevo, puede decir aún que se está buscando.
    pub fn read_ram_quietly(&self) -> bool {
        if self.check_ram().is_err() {
            self.pending_read.store(true, Ordering::SeqCst);
            return false;
        }
        let _ = self.update_ram(false);
        let _ = self.memory().save();
        true
    }

    /// Con `true` hay que llamar a [`Engine::read_ram_quietly`]: ya se puede hacer la lectura
    /// automática que algo impidió. Lo dice una sola vez.
    pub fn take_pending_read(&self) -> bool {
        self.pending_read.load(Ordering::SeqCst)
            && self.check_ram().is_ok()
            && self.pending_read.swap(false, Ordering::SeqCst)
    }

    fn apply(&self, memory: &mut Memory, changes: Vec<Change>) -> ApplyResult {
        let mut wanted: BTreeMap<String, Changes> = BTreeMap::new();
        for Change { id, look } in changes {
            let (device, key) = id.rsplit_once('/').unwrap_or((&id, ""));
            let changes = wanted.entry(device.into()).or_default();
            changes.push((key.into(), look));
        }
        let ram = wanted.remove(RAM_ID);
        let mut visit = self.visit(memory, wanted);
        let failures = ram.map(|changes| self.change_ram(memory, changes));
        for message in failures.into_iter().flatten() {
            visit.errors.push(DeviceError::new(RAM_NAME, message));
        }
        self.finish(memory, visit)
    }

    /// Pone nombre a una luz; uno vacío devuelve el de serie.
    pub fn rename_light(&self, id: &str, name: &str) -> Result<State, String> {
        self.edit(id, |settings| settings.rename(id, name))
    }

    pub fn hide_light(&self, id: &str, hidden: bool) -> Result<State, String> {
        self.edit(id, |settings| {
            if hidden {
                settings.hidden.insert(id.into());
            } else {
                settings.hidden.remove(id);
            }
        })
    }

    /// Pide cerrar la app. Desde aquí no empieza ningún cambio de luces, salvo que lo que hay en curso,
    /// también un nombre o una luz oculta sin guardar, acabe con errores: entonces el cierre se anula.
    pub fn request_close(&self) -> Close {
        let mut state = self.turn.lock();
        match state.closing {
            Closing::Asked(_) => Close::Waiting,
            Closing::No if state.is_busy() => {
                state.requests += 1;
                state.closing = Closing::Asked(state.requests);
                Close::Wait(state.requests)
            }
            Closing::No | Closing::Leaving => {
                state.closing = Closing::Leaving;
                Close::Now
            }
        }
    }

    /// Espera a que acabe del todo lo que hay en curso, como mucho `limit`, y dice si hay que
    /// salir de la app. `false` si esa petición de cierre se ha anulado.
    pub fn wait_to_close(&self, request: u64, limit: Duration) -> bool {
        let asked = Closing::Asked(request);
        let waiting = |state: &mut TurnState| state.is_busy() && state.closing == asked;
        let (mut state, _) = self
            .turn
            .freed
            .wait_timeout_while(self.turn.lock(), limit, waiting)
            .unwrap_or_else(PoisonError::into_inner);
        let leave = state.closing == asked;
        if leave {
            state.closing = Closing::Leaving;
        }
        leave
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cambia los ajustes de una luz presente. Si no se pueden guardar, los deja como estaban.
    fn edit(&self, id: &str, change: impl FnOnce(&mut Settings)) -> Result<State, String> {
        let mut turn = self.turn.edit();
        let result = self.save_edit(id, change);
        turn.clean = result.is_ok();
        result
    }

    fn save_edit(&self, id: &str, change: impl FnOnce(&mut Settings)) -> Result<State, String> {
        let mut memory = self.memory();
        let visit = self.visit(&mut memory, BTreeMap::new());
        let settings = &mut memory.settings;
        let is_here = |device: &Device| {
            let mut lights = device.lights.iter();
            lights.any(|light| light_id(&device.id, &light.key) == id)
        };
        let ram = self.usable_ram(settings);
        if !visit.devices.iter().chain(&ram).any(is_here) {
            let device = id.rsplit_once('/').map_or(id, |(device, _)| device);
            return Err(visit.problems.why_missing(memory.name(device)));
        }
        let (names, hidden) = (settings.names.clone(), settings.hidden.clone());
        change(settings);
        if let Err(error) = memory.save() {
            memory.settings.names = names;
            memory.settings.hidden = hidden;
            return Err(not_saved(&memory.path, &error));
        }
        Ok(self.state(&memory, visit.devices, &visit.problems))
    }

    /// Guarda los ajustes tras un cambio. Si no se puede, el cambio sigue contando como hecho.
    fn finish(&self, memory: &mut Memory, visit: Visit) -> ApplyResult {
        let Visit {
            devices,
            problems,
            mut errors,
        } = visit;
        if let Err(error) = memory.save() {
            let cause = not_saved(&memory.path, &error);
            // La RAM puede haberlo explicado ya.
            if !errors.iter().any(|e| e.message.starts_with(&cause)) {
                let message = format!(
                    "{cause} Las luces no dependen de ellos: conservan lo que se ha cambiado."
                );
                errors.push(DeviceError::new(SETTINGS_NAME, message));
            }
        }
        ApplyResult {
            state: self.state(memory, devices, &problems),
            errors,
        }
    }

    /// Añade la RAM a los aparatos leídos y lo prepara todo para la interfaz.
    fn state(&self, memory: &Memory, devices: Vec<Device>, problems: &Problems) -> State {
        let settings = &memory.settings;
        let ram = self.usable_ram(settings);
        let doubts = ram
            .as_ref()
            .map(|_| module_names(memory, &settings.ram_unsure))
            .filter(|names| !names.is_empty())
            .map(|names| {
                format!(
                    "No se sabe si se ha guardado el último cambio de {names}: vuelve a aplicarlo."
                )
            });
        let devices = devices.into_iter().chain(ram);
        let ram = self.ram_state(settings);
        let no_ram = match ram {
            RamState::None => Some(NO_RAM_HOST),
            RamState::Empty => Some(NO_RAM_LIGHTS),
            _ => None,
        };
        let unsupported = problems.unsupported.iter().cloned();
        State {
            lights: devices.flat_map(|d| shown_lights(d, memory)).collect(),
            ram,
            ram_reading: self.is_reading(),
            unreachable: problems.unopened.iter().map(|d| d.name.clone()).collect(),
            search_failed: problems.failure.is_some(),
            unsupported: unsupported.chain(no_ram.map(String::from)).collect(),
            notices: memory
                .warning
                .iter()
                .cloned()
                .chain(problems.notices())
                .chain(doubts)
                .collect(),
        }
    }

    /// Abre los aparatos USB, hace en cada uno los cambios que le tocan y los deja leídos.
    fn visit(&self, memory: &mut Memory, mut wanted: BTreeMap<String, Changes>) -> Visit {
        let Scan {
            found,
            mut unopened,
            unsupported,
            failure,
        } = self.hw.scan();
        let (mut devices, mut errors) = (Vec::new(), Vec::new());
        for found in found {
            let Found {
                device_id: id,
                kind,
                name,
                mut driver,
            } = found;
            memory.names.insert(id.clone(), name.clone());
            let read = match wanted.remove(&id) {
                None => read_usb(&mut *driver, &id, &mut memory.settings),
                Some(changes) => {
                    let settings = &mut memory.settings;
                    let (read, failures) = self.change(&mut *driver, &id, changes, settings);
                    errors.extend(failures.into_iter().map(|m| DeviceError::new(&name, m)));
                    read
                }
            };
            match read {
                Ok(lights) => devices.push(Device {
                    id,
                    kind,
                    name,
                    lights,
                }),
                Err(error) => unopened.push(Unopened { name, error }),
            }
        }
        let problems = Problems {
            unopened,
            unsupported,
            failure,
        };
        // Lo que queda es de aparatos que no se han podido abrir o que ya no están.
        for id in wanted.keys() {
            let name = memory.name(id);
            errors.push(DeviceError::new(name, problems.why_missing(name)));
        }
        Visit {
            devices,
            problems,
            errors,
        }
    }

    /// Hace los cambios de un aparato USB. Devuelve sus luces releídas y lo que ha fallado.
    fn change(
        &self,
        driver: &mut dyn Driver,
        id: &str,
        mut changes: Changes,
        settings: &mut Settings,
    ) -> (Result<Vec<LightState>, LightError>, Vec<String>) {
        let lights = match read_usb(driver, id, settings) {
            Ok(lights) => lights,
            // Sin saber cómo está no se escribe.
            Err(error) => return (Err(error.clone()), vec![error.to_string()]),
        };
        remember_lit(settings, id, &lights);
        let can = |index: usize, look: &Look| lights[index].fit(look).is_ok();
        let mut failures = drop_impossible(&mut changes, id, &lights, settings, can);
        if changes.is_empty() {
            return (Ok(lights), failures);
        }
        // Aunque ya se vean así: pudo fallar al guardarse o haberlo dejado otro programa solo en la
        // memoria temporal, y al encender el PC volvería lo anterior.
        let doubtful = |(key, look): &&(String, Look)| {
            let id = light_id(id, key);
            let known = look.is_foreign() || settings.board_saved.contains_key(&id);
            !known || settings.unsaved.contains(&id)
        };
        let resend = changes.iter().filter(doubtful);
        let resend: Vec<String> = resend.map(|(key, _)| key.clone()).collect();
        driver.resend(&resend);
        let result = self.keep_copy(driver).and_then(|()| driver.apply(&changes));
        match result {
            Ok(lights) => {
                remember_lit(settings, id, &lights);
                let done = |light: &&LightState| changes.iter().any(|(key, _)| *key == light.key);
                for light in lights.iter().filter(done) {
                    let id = light_id(id, &light.key);
                    settings.unsaved.remove(&id);
                    if !light.look.is_foreign() {
                        settings.board_saved.insert(id, light.look.clone());
                    }
                }
                (Ok(lights), failures)
            }
            Err(error) => {
                failures.push(error.to_string());
                if driver.may_have_written() {
                    let ids = changes.iter().map(|(key, _)| light_id(id, key));
                    settings.unsaved.extend(ids);
                }
                (read_usb(driver, id, settings), failures)
            }
        }
    }

    /// Guarda la memoria del aparato antes de escribir en él. La copia que ya exista no se toca:
    /// es la de cómo estaba la primera vez.
    fn keep_copy(&self, driver: &mut dyn Driver) -> Result<(), LightError> {
        let (name, data) = driver.backup()?;
        let path = self.data_dir.join("copias").join(name);
        let kept = path.try_exists().and_then(|exists| match exists {
            true => Ok(()),
            false => retry(|| write_whole(&path, &data)),
        });
        kept.map_err(|error| {
            LightError::Explained(format!(
                "No se ha podido guardar una copia de la memoria del aparato: {error}. No se ha \
                 cambiado nada."
            ))
        })
    }

    fn is_reading(&self) -> bool {
        self.readings.load(Ordering::SeqCst) > 0
    }

    fn ram_state(&self, settings: &Settings) -> RamState {
        match self.hw.ram_host() {
            RamHost::None => RamState::None,
            RamHost::DriverMissing => RamState::DriverMissing,
            RamHost::Ready if !settings.ram.is_empty() => RamState::Ready,
            RamHost::Ready if settings.ram_checked => RamState::Empty,
            RamHost::Ready if self.is_reading() => RamState::Reading,
            RamHost::Ready => RamState::Unread,
        }
    }

    /// La RAM recordada, si se puede configurar.
    fn usable_ram(&self, settings: &Settings) -> Option<Device> {
        (self.ram_state(settings) == RamState::Ready).then(|| ram_device(settings))
    }

    fn check_ram_host(&self) -> Result<(), LightError> {
        match self.hw.ram_host() {
            RamHost::None => Err(LightError::WrongDevice(
                "solo se admite la RAM de las placas AMD".into(),
            )),
            RamHost::DriverMissing => Err(LightError::DriverMissing),
            RamHost::Ready => Ok(()),
        }
    }

    fn check_game(&self) -> Result<(), LightError> {
        match self.hw.game() {
            Some(game) => Err(LightError::GameRunning(game.into())),
            None => Ok(()),
        }
    }

    /// Si tiene sentido pedirle algo a la RAM.
    fn check_ram(&self) -> Result<(), LightError> {
        self.check_ram_host()?;
        self.check_game()
    }

    /// Lee la RAM y apunta lo que tiene. Que no haya ningún módulo no es un error. Mientras espera
    /// al servicio no retiene nada, para que se puedan cambiar otras luces o cerrar la app. `asked`: lo
    /// ha pedido el usuario.
    fn update_ram(&self, asked: bool) -> Result<(), LightError> {
        let _reading = ReadingGuard::start(&self.readings);
        self.pending_read.store(false, Ordering::SeqCst);
        for _ in 0..READ_ATTEMPTS {
            let sends = self.memory().ram_sends;
            let report = self.hw.ram(&RamRequest::Read)?;
            let mut memory = self.memory();
            if memory.ram_sends == sends {
                return record_read(&mut memory, report, asked);
            }
        }
        Err(LightError::Busy)
    }

    /// Cambia las luces de la RAM con una sola petición. Devuelve lo que ha fallado.
    fn change_ram(&self, memory: &mut Memory, mut changes: Changes) -> Vec<String> {
        if let Err(error) = self.check_ram_host() {
            return vec![error.to_string()];
        }
        let settings = &memory.settings;
        let lights = ram_device(settings).lights;
        let can = |index: usize, look: &Look| {
            // Con una duda habría que volver a escribirlo.
            let doubtful = settings.ram_unsure.contains(&settings.ram[index].module);
            lights[index].fit(look).is_ok() && !(doubtful && look.is_foreign())
        };
        let mut failures = drop_impossible(&mut changes, RAM_ID, &lights, settings, can);
        let modules = plan_ram(memory, &changes);
        if !modules.is_empty() {
            let result = match self.check_game() {
                Ok(()) => self.send_ram(memory, modules),
                Err(error) => Err(error.to_string()),
            };
            failures.extend(result.err());
        }
        failures
    }

    /// Pide los cambios al servicio y apunta los que ha verificado.
    fn send_ram(&self, memory: &mut Memory, modules: Vec<RamModule>) -> Result<(), String> {
        let lights = ram_device(&memory.settings).lights;
        remember_lit(&mut memory.settings, RAM_ID, &lights);
        let mut pending: BTreeSet<u8> = modules.iter().map(|m| m.module).collect();
        let unsure = memory.settings.ram_unsure.clone();
        // Por si la app se cierra antes de saber cómo acaba. Sin poder apuntarlo no se escribe: al
        // volver a abrirla se daría por bueno el aspecto anterior.
        memory.settings.ram_unsure.extend(&pending);
        if let Err(error) = memory.save() {
            memory.settings.ram_unsure = unsure;
            return Err(format!(
                "{} La RAM no se ha cambiado, porque antes hay que dejarlo apuntado.",
                not_saved(&memory.path, &error)
            ));
        }
        memory.ram_sends += 1;
        let result = self.hw.ram(&RamRequest::Set(modules));
        let settings = &mut memory.settings;
        settings.ram_unsure = unsure;

        let (error, may_have_written, done) = match result {
            Ok(RamReport { cause, modules, .. }) => {
                (cause_error(cause), may_have_written(cause), modules)
            }
            Err(error) => {
                let unknown = error == LightError::Unknown;
                (Some(error), unknown, Vec::new())
            }
        };
        for module in done {
            if pending.remove(&module.module) {
                memory.ram_seen.insert(module.module);
                settings.ram_unsure.remove(&module.module);
                settings
                    .ram_saved
                    .insert(module.module, module.look.clone());
                record(settings, module);
            }
        }
        let lights = ram_device(settings).lights;
        remember_lit(settings, RAM_ID, &lights);

        let error = match error {
            None if pending.is_empty() => return Ok(()),
            None => LightError::Unknown,
            Some(error) => error,
        };
        if pending.is_empty() || !may_have_written {
            return Err(error.to_string());
        }
        settings.ram_unsure.extend(&pending);
        memory.ram_seen.retain(|module| !pending.contains(module));
        Err(format!(
            "{error} Puede haber quedado a medias: {}.",
            module_names(memory, &pending)
        ))
    }
}

fn light_id(device: &str, key: &str) -> String {
    format!("{device}/{key}")
}

fn not_saved(path: &Path, error: &io::Error) -> String {
    let advice = match error.kind() {
        io::ErrorKind::PermissionDenied => " Comprueba que ese archivo no sea de solo lectura.",
        _ => "",
    };
    let path = path.display();
    format!("No se han podido guardar los ajustes en {path}: {error}.{advice}")
}

/// Los nombres de esos módulos, de los que se conocen.
fn module_names(memory: &Memory, modules: &BTreeSet<u8>) -> String {
    let settings = &memory.settings;
    let lights = shown_lights(ram_device(settings), memory);
    let named = settings.ram.iter().zip(lights);
    let names: Vec<String> = named
        .filter(|(known, _)| modules.contains(&known.module))
        .map(|(_, light)| light.name)
        .collect();
    names.join(", ")
}

/// Los módulos que hay que cambiar, ya ajustados. Ninguno si todo está como se pide.
fn plan_ram(memory: &Memory, changes: &[(String, Look)]) -> Vec<RamModule> {
    let settings = &memory.settings;
    let mut plan = Vec::new();
    for known in &settings.ram {
        let light = ram_light(known);
        // Si una luz se repite, vale lo último pedido.
        let want = changes.iter().rfind(|(key, _)| *key == light.key);
        let Some(Ok(look)) = want.map(|(_, want)| light.fit(want)) else {
            continue;
        };
        let module = known.module;
        // Lo que ya está guardado así no se vuelve a escribir, si se ha visto: lo de otra sesión puede
        // haberlo cambiado otro programa.
        let done = memory.ram_seen.contains(&module)
            && !settings.ram_unsure.contains(&module)
            && same_ram_look(&look, &known.look)
            && (settings.ram_saved.get(&module)).is_some_and(|saved| same_ram_look(saved, &look));
        // Uno que puso otro programa solo se puede pedir a quien ya lo tiene.
        if !done && !look.is_foreign() {
            plan.push(RamModule { module, look });
        }
    }
    plan
}

fn ram_device(settings: &Settings) -> Device {
    Device {
        id: RAM_ID.into(),
        kind: Kind::Ram,
        name: RAM_NAME.into(),
        lights: settings.ram.iter().map(ram_light).collect(),
    }
}

/// El nombre que le ha puesto el usuario a una luz o, si no, el de serie. `index`: cuál es en su
/// aparato.
fn light_name(settings: &Settings, device: &str, index: usize, light: &LightState) -> String {
    let own = settings.names.get(&light_id(device, &light.key)).cloned();
    own.unwrap_or_else(|| match device {
        RAM_ID => format!("RAM {}", index + 1),
        _ => light.port.clone(),
    })
}

/// Las luces de un aparato, como las recibe la interfaz.
fn shown_lights(device: Device, memory: &Memory) -> Vec<Light> {
    let settings = &memory.settings;
    let shown = |(index, light): (usize, LightState)| {
        let id = light_id(&device.id, &light.key);
        let module = match device.kind {
            Kind::Ram => u8::from_str_radix(&light.key, 16).ok(),
            Kind::Board => None,
        };
        Light {
            device_id: device.id.clone(),
            kind: device.kind,
            device: device.name.clone(),
            name: light_name(settings, &device.id, index, &light),
            hidden: settings.hidden.contains(&id),
            remembered: module.is_some_and(|module| !memory.ram_seen.contains(&module)),
            unsaved: match module {
                Some(module) => settings.ram_unsure.contains(&module),
                None => settings.unsaved.contains(&id),
            },
            last_on: last_on(&light, settings.last_on.get(&id)),
            id,
            port: light.port,
            effects: light.effects,
            brightness_step: light.brightness_step,
            speed_step: light.speed_step,
            max_length: light.max_length,
            look: light.look,
        }
    };
    device.lights.into_iter().enumerate().map(shown).collect()
}

/// El aspecto que recupera «Encender»: el que tiene, el último que tuvo o el de serie.
fn last_on(light: &LightState, remembered: Option<&Look>) -> Look {
    if !light.look.is_off() {
        return light.look.clone();
    }
    let available = |look: &&Look| light.effects.iter().any(|e| e.id == look.effect);
    remembered
        .filter(available)
        .cloned()
        .unwrap_or_else(|| Look {
            effect: "static".into(),
            color: Rgb::WHITE,
            brightness: 100,
            ..light.look.clone()
        })
}

/// Apunta el aspecto de las luces encendidas, para que «Encender» lo recupere. El de otro programa, que
/// no se sabe volver a poner, no sustituye a uno propio.
fn remember_lit(settings: &mut Settings, device: &str, lights: &[LightState]) {
    for light in lights.iter().filter(|light| !light.look.is_off()) {
        let id = light_id(device, &light.key);
        let own = settings.last_on.get(&id).is_some_and(|l| !l.is_foreign());
        if !(own && light.look.is_foreign()) {
            settings.last_on.insert(id, light.look.clone());
        }
    }
}

/// Lee un aparato USB. En las luces que haya cambiado otro programa deja de constar lo guardado.
fn read_usb(
    driver: &mut dyn Driver,
    id: &str,
    settings: &mut Settings,
) -> Result<Vec<LightState>, LightError> {
    let lights = driver.read()?;
    for light in &lights {
        let id = light_id(id, &light.key);
        let saved = settings.board_saved.get(&id);
        if saved.is_some_and(|saved| !light.same(saved, &light.look)) {
            settings.board_saved.remove(&id);
        }
    }
    Ok(lights)
}

/// Quita los cambios que no se pueden hacer y los explica, para que no detengan a los demás: los de
/// luces que el aparato no tiene y aquellos a los que `can`, con su posición y aspecto, diga que no.
fn drop_impossible(
    changes: &mut Changes,
    device: &str,
    lights: &[LightState],
    settings: &Settings,
    can: impl Fn(usize, &Look) -> bool,
) -> Vec<String> {
    let (mut failures, mut names) = (Vec::new(), Vec::new());
    changes.retain(|(key, look)| {
        let Some(index) = lights.iter().position(|light| light.key == *key) else {
            failures.push(LightError::UnknownLight(key.clone()).to_string());
            return false;
        };
        let possible = can(index, look);
        if !possible {
            names.push(light_name(settings, device, index, &lights[index]));
        }
        possible
    });
    if !names.is_empty() {
        let names = names.join(", ");
        failures.push(format!(
            "LightKilla no sabe poner el efecto que se pide en {names}. Elige otro."
        ));
    }
    failures
}

/// Apunta lo leído en la RAM. `asked`: lo ha pedido el usuario.
fn record_read(memory: &mut Memory, report: RamReport, asked: bool) -> Result<(), LightError> {
    let settings = &mut memory.settings;
    let complete = match report.cause {
        RamCause::Ok | RamCause::NotFound => true,
        // Hay otra cosa, pero un fallo suelto también puede hacer que un módulo lo parezca: los
        // conocidos no se olvidan sin que nadie lo pida.
        RamCause::WrongDevice => asked || settings.ram.is_empty(),
        _ => false,
    };
    if complete {
        settings.ram.clear();
        settings.ram_checked = true;
        memory.ram_seen = report.modules.iter().map(|m| m.module).collect();
        let found = |module: &u8| memory.ram_seen.contains(module);
        settings.ram_saved.retain(|module, _| found(module));
    }
    for module in report.modules {
        // Lo leído puede estar solo en la memoria temporal: no demuestra que esté guardado.
        let saved = settings.ram_saved.get(&module.module);
        if saved.is_some_and(|saved| !same_ram_look(saved, &module.look)) {
            settings.ram_saved.remove(&module.module);
        }
        record(settings, module);
    }
    match cause_error(report.cause) {
        Some(error) if report.cause != RamCause::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Apunta cómo está un módulo. La lista va siempre por orden de dirección.
fn record(settings: &mut Settings, module: RamModule) {
    settings.ram.retain(|known| known.module != module.module);
    settings.ram.push(module);
    settings.ram.sort_by_key(|known| known.module);
}

/// Lo que se le dice al usuario según cómo ha acabado el servicio de la RAM.
fn cause_error(cause: RamCause) -> Option<LightError> {
    let explained = |text: &str| LightError::Explained(text.into());
    Some(match cause {
        RamCause::Ok => return None,
        RamCause::BadArgs => explained(
            "El servicio de LightKilla no ha entendido la orden. Vuelve a instalar LightKilla.",
        ),
        RamCause::Unprotected => explained(
            "Las luces de la RAM solo se pueden cambiar con LightKilla instalada: usa el \
             instalador y ábrela desde el menú Inicio.",
        ),
        RamCause::DriverMissing => LightError::DriverMissing,
        RamCause::AccessDenied => explained(
            "Windows no deja usar el controlador PawnIO. Reinicia el PC y vuelve a intentarlo.",
        ),
        RamCause::BusBusy => LightError::Busy,
        RamCause::GameRunning => LightError::GameRunning("Un juego con antitrampas".into()),
        // El servicio los busca todos antes de escribir en el primero.
        RamCause::NotFound => explained(
            "Un módulo de la RAM no contesta y no se ha cambiado ninguno. Pulsa «Volver a leer \
             los componentes» para actualizar la lista.",
        ),
        RamCause::WrongDevice => {
            LightError::WrongDevice("lo que contesta no es un módulo de RAM conocido".into())
        }
        RamCause::NotVerified => LightError::NotVerified,
        RamCause::Bus => explained("Ha fallado la comunicación con la RAM. Vuelve a intentarlo."),
        RamCause::Timeout => {
            explained("La RAM ha tardado demasiado en contestar. Vuelve a intentarlo.")
        }
    })
}

/// ¿Puede haber quedado a medias un módulo que no vuelve en el informe?
fn may_have_written(cause: RamCause) -> bool {
    match cause {
        RamCause::Ok | RamCause::NotVerified | RamCause::Bus | RamCause::Timeout => true,
        RamCause::BadArgs
        | RamCause::Unprotected
        | RamCause::DriverMissing
        | RamCause::AccessDenied
        | RamCause::BusBusy
        | RamCause::GameRunning
        | RamCause::NotFound
        | RamCause::WrongDevice => false,
    }
}

#[cfg(test)]
mod tests;
