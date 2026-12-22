# LightKilla desde cero · Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** App de Windows 11 que detecta los componentes con luces, las configura por separado (efecto, color, brillo, velocidad, apagado) y guarda el ajuste en la memoria de cada componente, sin depender de ningún otro programa de luces.

**Architecture:** `lightkilla-core` contiene el modelo, los protocolos USB detrás del trait `HidPort` y la detección. `lightkilla-ram.exe` es el único programa elevado y el único que toca el bus de la RAM. `src-tauri` los une y la interfaz React copia literalmente Display00: cada «pantalla» es aquí una luz, y se conserva su ciclo editar → «Tienes cambios sin aplicar» → aplicar.

**Tech Stack:** Tauri 2, Rust edición 2024, React 19, TypeScript ~6.0.3, Vite 8, pnpm 10, `hidapi` 2.6 (`windows-native`, sin las funciones de serie), `windows-sys`, `tauri-plugin-single-instance` 2.

**Spec:** `docs/superpowers/specs/2026-12-21-lightkilla-desde-cero-design.md` (tablas de efectos, bytes y registros: son la fuente única; este plan no las repite)

## Global Constraints

- Proyecto en la carpeta `LightKilla`, rama `desde-cero`. Identificador `net.apfutura.lightkilla`. Licencia MIT. Versión `0.1.0`.
- **Código escrito desde cero.** No se consulta la rama `primera-version` ni el código de OpenRGB. Los valores necesarios están en el diseño.
- **Ningún agente escribe en un aparato real** ni ejecuta el auxiliar de la RAM con órdenes válidas (`leer`, `poner`). Leer placa y teclado por USB sí está permitido (tarea 2).
- **El aspecto se copia literalmente de Display00** (commit `978a6484e576e0e753caa83a8ffece33e07c2462`). Los CSS copiados quedan idénticos byte a byte; lo propio va solo en `src/styles/lightkilla.css`, con las variables de Display00 y sin colores escritos a mano.
- Autor, editor y copyright: `mmgonzalez66` (https://github.com/mmgonzalez66).
- Nada de servicio, bandeja, arranque con Windows, telemetría ni red. La app normal nunca se eleva. Nada se publica ni se sube.
- Interfaz, errores, comentarios y documentación en español. Commits en Conventional Commits.
- Rust está en `~/.cargo/bin` (añádelo al PATH en Bash). No hay `pnpm` global: `npx -y pnpm@10 <orden>`. No instales nada global. Exporta `CARGO_BUILD_JOBS=4`: el usuario está usando el PC.
- Cada tarea acaba con `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace` en verde.

## Review Focus

1. Se conecta o desconecta un aparato con cambios a medio editar: los de las demás luces se conservan (tarea 5, `mergeStates`).
2. El usuario rechaza el permiso de Windows en «Apagar todo»: placa y teclado cambian, la RAM conserva su estado conocido y se explica (tarea 4).
3. El cable del teclado se suelta a mitad del cambio: error claro, nunca «guardado» (tarea 1).
4. Otro programa dejó un efecto que no está en la tabla: se enseña, se conserva, y cambiar otra zona no lo altera (tarea 1).
5. `settings.json` dañado: la app abre con valores de serie, avisa y conserva una copia (tarea 2).

---

### Task 1: Modelo y protocolos USB

**Files:**
- Create: `Cargo.toml`, `.gitignore`, `.gitattributes`, `LICENSE`, `crates/lightkilla-core/{Cargo.toml,src/lib.rs,src/model.rs,src/port.rs,src/msi.rs,src/via.rs}`
- Test: `crates/lightkilla-core/tests/{msi.rs,via.rs}`, pruebas de `model.rs` en el propio archivo. Los tres `.bin` se leen con `include_bytes!` desde `docs/estado-original-2026-12-21/`.

**Interfaces — Produces:**

```rust
// model.rs — serde camelCase en todo; Rgb se serializa como "#rrggbb"
pub struct Rgb { pub r: u8, pub g: u8, pub b: u8 }
impl Rgb { pub const WHITE: Rgb; pub fn vivid(self) -> Rgb; pub fn scaled(self, percent: u8) -> Rgb; } // vivid: componente mayor a 255, negro → blanco
pub struct Look { pub effect: String, pub color: Rgb, pub brightness: u8, pub speed: u8, pub length: u8 }
impl Look { pub fn is_off(&self) -> bool; } // effect == "off"
pub struct Effect { pub id: String, pub name: String, pub color: bool, pub brightness: bool, pub speed: bool }
pub struct LightState { pub key: String, pub port: String, pub effects: Vec<Effect>, pub brightness_step: u8, pub speed_step: u8, pub max_length: u8, pub look: Look }
impl LightState { pub fn fit(&self, want: &Look) -> Result<Look, LightError>; }
pub enum LightError { NotConnected, WrongDevice(String), Busy, Io(String), NotVerified, UnknownEffect(String), UnknownLight(String), GameRunning(String), PermissionDenied, DriverMissing, Unknown }
// Display en español: qué pasó y qué hacer. WrongDevice y UnknownEffect dicen que no se ha cambiado nada: solo valen antes de escribir.
pub trait Driver: Send {
    fn read(&mut self) -> Result<Vec<LightState>, LightError>;
    fn apply(&mut self, changes: &[(String, Look)]) -> Result<Vec<LightState>, LightError>; // clave, aspecto; devuelve lo releído
    fn backup(&mut self) -> Result<Option<(String, Vec<u8>)>, LightError> { Ok(None) }       // nombre de archivo, bytes
}
// port.rs
pub trait HidPort: Send { fn get_feature(&mut self, id: u8, buf: &mut [u8]) -> Result<usize, LightError>; fn send_feature(&mut self, data: &[u8]) -> Result<(), LightError>; fn write(&mut self, data: &[u8]) -> Result<(), LightError>; fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize, LightError>; fn settle(&mut self, d: Duration); } // read: 0 si se agota el tiempo
// msi.rs / via.rs — ambos implementan Driver
impl<P: HidPort> Msi<P> { pub fn open(port: P, serial: &str) -> Result<Self, LightError>; }
impl<P: HidPort> Via<P> { pub fn open(port: P) -> Result<Self, LightError>; }
```

`fit`: `off` siempre vale; otro efecto debe estar en `effects` (si no, `UnknownEffect`). Color con `vivid`; brillo y velocidad al múltiplo más cercano de su paso (brillo mínimo = un paso); `length` entre 1 y `max_length` (0 si `max_length` es 0). Lo que el efecto no admite, o lo que no importa al apagar, se toma de `self.look`.

- [ ] **Step 1:** Espacio de trabajo: resolver 3, `[workspace.package]` con los datos de las restricciones, `serde` y `serde_json` compartidos, perfil `release` con `codegen-units = 1, lto = true, opt-level = 3, strip = true` (sin `panic = "abort"`: si algo falla a mitad de un cambio, el motor tiene que soltar su turno). `.gitattributes`: `* text=auto eol=lf` y binarios `bin png ico icns webp`. `.gitignore`: `/target/`, `node_modules`, `dist`, `*.log`, `*.local`, `/.superpowers/`, `src-tauri/gen/schemas`.
- [ ] **Step 2: Pruebas del modelo:** `vivid` de `#800000` → `#ff0000`, `#000000` → `#ffffff`, `#102030` → `#55aaff`; `scaled(50)` de `#ff0080` → `#800040`; `"#FF00aa"` se lee, `"ff00aa"`, `"#ff00a"` y `"#gg0000"` no; `fit` con pasos 10 y 50: brillo 4 → 10, 96 → 100, velocidad 30 → 50; efecto ajeno → `UnknownEffect`.
- [ ] **Step 3: Pruebas de la placa** con un `FakeBoard: HidPort` (guarda 185 bytes, aplica el último informe con el byte 184 a 0, anota lo enviado y sabe ignorar escrituras, devolver informes cortos y fallar en la relectura n):

```rust
fn lee_los_tres_estados_reales()      // encendida: 4 × "factory"; apagada y tras-apagado-completo: 4 × "off"
fn las_jrgb_solo_ofrecen_efectos_simples() // jrgb: static…lightning y factory; jargb: la tabla entera; max_length 0 y 200
fn escribe_cada_efecto_de_la_tabla()  // para cada zona y efecto: bytes exactos según el diseño, y read() devuelve el mismo Look
fn apagar_y_fabrica_usan_los_bytes_comprobados()
fn cambiar_una_zona_no_toca_las_demas() // difieren solo bytes de la zona y, si es JRGB, de 74..=83
fn zona_comun_sigue_a_la_primera_jrgb_encendida() // JRGB1 roja + JRGB2 apagada; JRGB1 apagada + JRGB2 azul; las dos apagadas
fn efecto_desconocido_se_ensena_y_se_conserva() // modo 30 en JARGB 1 → "fx-30" / «Efecto n.º 30» en su lista; cambiar JARGB 2 no lo altera; reaplicarlo vale
fn brillo_cero_cuenta_como_apagada()  // modo 26 con brillo 0
fn envia_lo_leido_y_despues_lo_nuevo() // 2 informes de 185 bytes, los dos con [184] == 1
fn varias_zonas_en_una_sola_escritura()
fn ya_estaba_asi_no_escribe()
fn modelo_antiguo_o_serie_ilegible_no_se_abre() // "7C91…" y "xyz" → WrongDevice
fn informe_corto_no_escribe()         // 162 bytes → WrongDevice y nada enviado
fn si_no_obedece_es_error()           // NotVerified tras 5 relecturas
fn fallo_al_releer_no_dice_que_no_ha_cambiado() // Io o NotVerified, nunca WrongDevice; si la 3.ª relectura acierta, Ok
fn luz_ajena_no_escribe()             // clave "nada" → UnknownLight
fn copia_de_seguridad()               // ("placa-<serie>.bin", 185 bytes)
```

- [ ] **Step 4: Pruebas del teclado** con un `FakeKeyboard` (versión, canales admitidos, valores por canal, valores guardados, cola de respuestas atrasadas, tope de efectos, desconexión en la orden n):

```rust
fn tramas_de_33_bytes_con_informe_0()
fn lee_teclas_y_luz_inferior()        // canales 3 y 2 → "keys" y "underglow"; si uno responde ff, no aparece
fn sin_ningun_canal_de_luz_no_se_abre() // WrongDevice
fn color_ida_y_vuelta()               // los 8 colores #ff0000 #ff8000 #ffff00 #00ff00 #00ffff #0000ff #8000ff #ff00ff: el Look releído es estable al reaplicarlo (la segunda vez no manda ningún 07, solo el 09)
fn porcentajes_ida_y_vuelta()         // 1..=100
fn apagar_solo_pone_el_brillo_a_cero_y_guarda() // 07 03 01 00 y 09 03, nada más
fn encender_escribe_efecto_color_velocidad_y_brillo_y_guarda_una_vez()
fn solo_escribe_lo_que_cambia()
fn efecto_que_el_teclado_no_tiene()   // el teclado se queda en otro → NotVerified
fn descarta_respuestas_atrasadas()
fn version_10_no_se_abre()
fn cable_suelto_a_mitad_es_error()    // en cada orden posible del cambio: nunca Ok
fn sin_respuesta_es_error()
```

- [ ] **Step 5:** `cargo test -p lightkilla-core` → FALLA (no compila). Implementa → PASA. En el teclado, «releído igual» se decide con los bytes (tono, saturación, brillo, velocidad), no con el color convertido.
- [ ] **Step 6:** Commit `feat: modelo y protocolos de placas MSI y teclados VIA`.

### Task 2: Detección en Windows y ajustes

**Files:**
- Create: `crates/lightkilla-core/src/{detect.rs,windows.rs,settings.rs}`, `crates/lightkilla-core/examples/detectar.rs`
- Modify: `crates/lightkilla-core/{Cargo.toml,src/lib.rs}`

**Interfaces — Consumes:** `Driver`, `HidPort`, `Msi`, `Via`, `Look`. **Produces:**

```rust
// detect.rs
pub enum Kind { Board, Ram, Keyboard } // serde minúsculas
pub struct HidEntry { pub path: String, pub vendor: u16, pub product: u16, pub usage_page: u16, pub usage: u16, pub serial: String, pub name: String }
pub enum Family { Msi, Via }
pub fn candidates(entries: &[HidEntry]) -> Vec<(Family, String, &HidEntry)>; // familia, device_id, entrada
pub struct Found { pub device_id: String, pub kind: Kind, pub name: String, pub driver: Box<dyn Driver> }
pub fn scan() -> (Vec<Found>, Vec<String>); // avisos en español de los aparatos que fallaron al abrirse
// windows.rs
pub fn board_name() -> String;            // registro HKLM\HARDWARE\DESCRIPTION\System\BIOS: «MSI PRO B650M-P»; sin datos, «Placa base»
pub fn amd_smbus_present() -> bool;       // CM_Get_Device_ID_List, enumerador PCI, solo presentes: empieza por PCI\VEN_1022&DEV_790B
pub fn running_game() -> Option<&'static str>; pub fn blocking_game<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'static str>;
pub struct HidWatch; pub fn watch_hid(on_change: impl Fn() + Send + Sync + 'static) -> Option<HidWatch>; // CM_Register_Notification, clase HID; se da de baja en Drop
pub fn program_files() -> Option<PathBuf>; pub fn is_protected(exe: &Path, program_files: &Path) -> bool;
// settings.rs
pub struct Settings { pub names: BTreeMap<String, String>, pub hidden: BTreeSet<String>, pub last_on: BTreeMap<String, Look>, pub ram: Vec<RamModule>, pub ram_checked: bool } // serde camelCase, default
pub struct RamModule { pub module: u8, pub look: Look }
impl Settings { pub fn load(path: &Path) -> (Settings, Option<String>); pub fn save(&self, path: &Path) -> io::Result<()>; pub fn rename(&mut self, id: &str, name: &str); }
```

`device_id`: `msi:<serie>` y `via:<vvvv>:<pppp>` en hexadecimal; si hay dos iguales, el segundo añade `#2`. La luz se identifica como `<device_id>/<clave>`.

- [ ] **Step 1: Pruebas:**
  - `candidates`: con la lista real de este PC (placa `0DB0:0076` página 1 uso 0; NUT65 `342D:E51A` con `FF60:0061` y sus otras interfaces; ratón `373B:1278`; cascos `046D:0B1C`) salen exactamente 2. Placa con página `FF00` → ninguna. Dos teclados iguales → `via:342d:e51a` y `via:342d:e51a#2`.
  - `blocking_game`, sin distinguir mayúsculas: bloquean `VALORANT-Win64-Shipping.exe`, `League of Legends.exe`, `LeagueClient.exe`, `LeagueClientUx.exe`, `cs2.exe`, `FACEIT.exe`, `faceitclient.exe`; no bloquean `vgtray.exe`, `vgc.exe`, `RiotClientServices.exe`.
  - `is_protected`: `C:\Program Files\LightKilla\x.exe` sí; `C:\Program Files Falso\x.exe` y `C:\Program Files\..\Temp\x.exe` no; sin distinguir mayúsculas.
  - Ajustes: ida y vuelta; no existe → valores de serie sin aviso; `{"names":` → valores de serie, aviso y copia `settings.json.danado-<segundos>` con el contenido original; campos desconocidos se ignoran; guardar no deja `.tmp`; `rename` recorta espacios, corta a 40 caracteres y vacío borra el nombre.
- [ ] **Step 2:** FALLA → implementa → PASA. `hidapi` con `default-features = false, features = ["windows-native"]`; `HidApi::new()` en cada `scan`. El nombre del teclado es el del producto USB; vacío → «Teclado».
- [ ] **Step 3:** `examples/detectar.rs` llama a `scan`, `read`, `amd_smbus_present` y `running_game`, e imprime todo. **Solo lee.** Ejecútalo y pega la salida en el informe. Esperado: `msi:<serie>` con 4 luces apagadas, `via:342d:e51a` con las teclas apagadas y AMD `true`.
- [ ] **Step 4:** Commit `feat: detección de aparatos y ajustes`.

### Task 3: Luces de la RAM

**Files:**
- Create: `crates/lightkilla-core/src/ram.rs`, `crates/lightkilla-ram/{Cargo.toml,build.rs,src/lib.rs,src/ene.rs,src/pawnio.rs,src/main.rs}`, `crates/lightkilla-ram/assets/SmbusPIIX4.bin`, `THIRD-PARTY.md`, `LICENSES/LGPL-2.1.txt`
- Modify: `Cargo.toml` (miembro), `crates/lightkilla-core/src/lib.rs`
- Test: `crates/lightkilla-ram/tests/{ene.rs,helper.rs}`; las de `ram.rs`, en su archivo

**Interfaces — Consumes:** `Look`, `Effect`, `LightState`, `RamModule`, `running_game`, `program_files`, `is_protected`. **Produces:**

```rust
// core/ram.rs
pub enum RamRequest { Read, Set(Vec<RamModule>) }
pub fn to_args(nonce: u64, req: &RamRequest) -> String; pub fn parse_args(args: &[String]) -> Option<(u64, RamRequest)>;
pub enum RamCause { Ok, BadArgs, Unprotected, DriverMissing, AccessDenied, BusBusy, GameRunning, NotFound, WrongDevice, NotVerified, Bus, Timeout } // serde camelCase
pub struct RamReport { pub nonce: String, pub cause: RamCause, pub modules: Vec<RamModule> } // solo módulos leídos o verificados
pub fn ram_light(m: &RamModule) -> LightState; // clave "70".."77", puerto «Módulo 0x71», pasos 10 y 25, max_length 0
pub const REPORT_FILE: &str = "ram-estado.json"; pub const HELPER: &str = "lightkilla-ram.exe";
// ram/ene.rs
pub struct RamAddr(u8); // TryFrom<u8>: solo 0x70..=0x77
pub trait Smbus { fn read_byte(&mut self, a: RamAddr) -> Result<u8, BusError>; fn read_data(&mut self, a: RamAddr, cmd: u8) -> Result<u8, BusError>; fn write_data(&mut self, a: RamAddr, cmd: u8, v: u8) -> Result<(), BusError>; fn write_word(&mut self, a: RamAddr, cmd: u8, v: u16) -> Result<(), BusError>; fn settle(&mut self, d: Duration); }
pub fn run(bus: &mut dyn Smbus, req: &RamRequest, expired: &dyn Fn() -> bool) -> (RamCause, Vec<RamModule>);
```

- [ ] **Step 1: Pruebas de argumentos:** ida y vuelta de `leer` y de `poner` con 1 a 4 módulos (`poner 00000000000000ff 71=static,ff0000,100,0 73=off,ffffff,100,0`). `None` con: vacío, número de 15 cifras, módulo `78` o `6f`, módulo repetido, efecto fuera de la tabla, color de 5 cifras, brillo 0 o 101, velocidad 101, campo de más, `poner` sin módulos, `leer` con algo detrás, mayúsculas en la orden.
- [ ] **Step 2: Pruebas de `ene`** con un `FakeBus` que simula módulos por ranura (dirección, registros, valor guardado) y anota las escrituras:

```rust
fn direcciones_fuera_de_rango_no_existen() // 0x4F 0x50 0x6F 0x78
fn lee_sin_escribir_datos()          // 0x71 y 0x73: solo se escribe el selector 0x00
fn reparte_tras_un_apagado_completo() // ranuras 1 y 3 en 0x77 → 0x71 y 0x73
fn no_pisa_una_direccion_ocupada()
fn no_reparte_si_0x77_no_es_ene()    // cero escrituras de datos
fn version_ajena_no_escribe()        // WrongDevice
fn sin_modulos()                     // NotFound
fn modulo_pedido_que_no_esta()       // NotFound y no se toca ninguno
fn escribe_cada_efecto()             // colores en 0x8160 en orden rojo-azul-verde para todos los LED, 80A0=01, modo, velocidad, dirección 0, 80A0=01, 8020=0, 80A0=01, relee y 80A0=AA
fn brillo_multiplica_el_color()      // #ff8000 al 50 % → 80 00 40
fn lectura_deduce_brillo_y_color()   // 80 00 40 → #ff8000, 50
fn modo_directo_o_desconocido()      // 0x8020 == 1 o modo 6 → "fx-N" conservable, nunca "off"
fn ya_estaba_asi_solo_guarda()       // registros iguales → solo 80A0=01 y 80A0=AA
fn reintento_tras_fallo_al_guardar() // el 0xAA falla → Bus; la segunda petición guarda de verdad
fn numero_de_led_imposible_no_escribe() // 0 y 11 en 0x1C02 → WrongDevice
fn si_no_obedece_no_guarda()         // NotVerified y ningún 0xAA
fn falla_el_segundo()                // Bus y solo el primero en la lista
fn tiempo_agotado_no_empieza_otro()  // Timeout
```

- [ ] **Step 3:** FALLA → implementa. `expired` se consulta entre módulos, nunca a mitad de uno. Los registros escribibles son un `enum` cerrado; el de color solo acepta LED 0–9. Esperas: 20 ms tras aplicar, 100 ms tras guardar.
- [ ] **Step 4: Pruebas del auxiliar** (`tests/helper.rs`): SHA-256 del módulo incluido (dependencia de desarrollo `sha2`) igual al del diseño; `lightkilla-ram.exe basura` termina con código 2 y no crea archivos; `pack(addr, read, cmd, protocol, data) -> [u64; 9]` de la palabra `0x2180` a `0x71` da `[0x71, 0, 0x00, 3, 0x2180, 0, 0, 0, 0]`. **No lo ejecutes con `leer` ni `poner`.**
- [ ] **Step 5:** Implementa `pawnio.rs` y `main.rs`:
  - El módulo sale de https://github.com/namazso/PawnIO.Modules/releases/download/0.2.12/release_0_2_12.zip; ya está descargado y la ruta va en el encargo.
  - `LoadLibraryExW` de `<Archivos de programa>\PawnIO\PawnIOLib.dll` con `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`; no existe → `DriverMissing`. Funciones (`HRESULT`, `extern "system"`): `pawnio_open(*mut HANDLE)`, `pawnio_load(HANDLE, *const u8, usize)`, `pawnio_execute(HANDLE, *const c_char, *const u64, usize, *mut u64, usize, *mut usize)`, `pawnio_close(HANDLE)`. `E_ACCESSDENIED` → `AccessDenied`.
  - Con el cerrojo tomado (`WAIT_ABANDONED` vale; 5 s → `BusBusy`): `ioctl_identity` (0 entradas, 3 salidas; `out[2] & 0xFFFF == 0x1022` y `out[2] >> 16 & 0xFFFF == 0x790B`, si no `WrongDevice`); `ioctl_piix4_port_sel` (entrada `[0]`, 1 salida: el puerto anterior, que se repone al terminar); `ioctl_smbus_xfer` (entradas `[dirección, 1 leer | 0 escribir, orden, protocolo, datos…]`; 5 salidas; protocolo 1 byte suelto, 2 byte con orden, 3 palabra; el dato leído está en el byte bajo de `out[0]`).
  - `main`: `#![cfg_attr(not(test), windows_subsystem = "windows")]`; argumentos (→ código 2) → en compilación final, `is_protected` → juego abierto → abrir → `run` con límite de 15 s → escribir `ram-estado.json` junto al ejecutable (temporal y renombrado) → código 0.
  - `build.rs`: manifiesto con `requireAdministrator` incrustado solo en el binario, sin afectar a las pruebas. Si `cargo test` no puede lanzar el ejecutable por ello (error 740), incrústalo solo en el perfil `release` y dilo en el informe.
  - `THIRD-PARTY.md`: PawnIO.Modules (LGPL-2.1, origen y versión), Display00 (MIT) y las tipografías (OFL).
- [ ] **Step 6:** PASA. Commit `feat: luces de la RAM con programa auxiliar`.

### Task 4: App Tauri

**Files:**
- Create: `src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/default.json,src/main.rs,src/lib.rs,src/engine.rs,src/elevate.rs}`, iconos provisionales de Display00 en `src-tauri/icons/`, `src/lib/state.fixture.json`, `dist/` no se versiona
- Modify: `Cargo.toml` (miembro)
- Test: en `engine.rs` y `lib.rs`

**Interfaces — Consumes:** todo lo anterior. **Produces, órdenes y JSON (`camelCase`), contrato con la tarea 5:**

```ts
interface Look { effect: string; color: string; brightness: number; speed: number; length: number }
interface Effect { id: string; name: string; color: boolean; brightness: boolean; speed: boolean }
interface Light { id: string; deviceId: string; kind: "board" | "ram" | "keyboard"; device: string; port: string; name: string; hidden: boolean; remembered: boolean; effects: Effect[]; brightnessStep: number; speedStep: number; maxLength: number; look: Look; lastOn: Look }
interface State { lights: Light[]; ram: "none" | "driverMissing" | "unread" | "empty" | "ready"; notices: string[] }
interface ApplyResult { state: State; errors: { device: string; message: string }[] }
get_state(): State;  apply_looks({ changes: { id: string; look: Look }[] }): ApplyResult;  read_ram(): ApplyResult
rename_light({ id, name }): State;  hide_light({ id, hidden }): State;  open_driver_site(): void
// evento "devices-changed", sin datos: se conectó o desconectó un aparato
```

```rust
// engine.rs
pub trait Hardware: Send + Sync { fn scan(&self) -> (Vec<Found>, Vec<String>); fn ram_host(&self) -> RamHost; fn ram(&self, req: &RamRequest) -> Result<RamReport, LightError>; fn game(&self) -> Option<&'static str>; }
pub enum RamHost { None, DriverMissing, Ready } // sin AMD; sin PawnIOLib.dll; listo
pub struct Engine<H: Hardware>; impl<H: Hardware> Engine<H> { pub fn new(hw: H, data_dir: PathBuf) -> Self; /* get_state, apply_looks, read_ram, rename_light, hide_light */ }
```

- [ ] **Step 1: Pruebas de `Engine`** con un `FakeHardware`:

```rust
fn agrupa_por_aparato_y_deja_la_ram_para_el_final() // una llamada a apply por aparato y una sola a ram
fn la_ram_ya_guardada_no_se_vuelve_a_pedir() // aspecto pedido == recordado → ram() no se llama
fn permiso_rechazado_no_estropea_lo_demas() // placa y teclado cambiados; RAM con su último estado; un error que menciona el permiso
fn un_aparato_falla_y_los_demas_siguen()
fn la_ram_solo_recuerda_lo_verificado()     // informe con un módulo de dos → cambia ese y hay un error
fn informe_de_otra_peticion_se_descarta()   // nonce distinto → Unknown
fn ram_sin_leer_vacia_y_lista()             // unread → read_ram con NotFound → empty; con módulos → ready
fn juego_abierto_no_pide_permiso()          // ram() no se llama; el error nombra el juego
fn recuerda_el_ultimo_aspecto_encendido()   // rojo → off → lastOn rojo, también tras recrear Engine
fn last_on_de_serie()                       // luz apagada sin historial: static, #ffffff, 100
fn copia_de_la_placa_una_sola_vez()         // antes de la primera escritura; si no se puede guardar, no se escribe y se explica
fn ocultas_y_nombres()                      // hidden se marca; las ocultas también se apagan si se piden
fn cambio_a_la_vez_es_ocupado()             // segundo apply durante el primero → Busy; get_state espera
fn luz_desconectada_durante_la_edicion()    // id que ya no existe → error claro, el resto se aplica
fn estado_igual_que_el_fixture()            // serializa y compara con src/lib/state.fixture.json (placa, teclado y 2 módulos)
fn las_ordenes_coinciden()                  // generate_handler!, build.rs y capabilities enumeran las mismas
```

- [ ] **Step 2:** FALLA → implementa:
  - `tauri-plugin-single-instance` el primero: otra copia enfoca la ventana. Órdenes `async` con `spawn_blocking`. `watch_hid` agrupa avisos durante 400 ms y emite `devices-changed`.
  - `elevate.rs`: hilo con `CoInitializeEx(COINIT_APARTMENTTHREADED)`, `ShellExecuteExW` con `runas`, `hwnd` de la ventana y `SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS`; espera 40 s; lee `ram-estado.json` junto al auxiliar y comprueba el número. `ERROR_CANCELLED` → `PermissionDenied`. En compilación final exige `is_protected`.
  - `RamCause` → `LightError` con texto propio en cada caso. El número de petición sale de `BCryptGenRandom` o equivalente.
  - `tauri.conf.json`: ventana 1200×760, mínimo 640×600, `zoomHotkeysEnabled`, la misma CSP de Display00, `backgroundColor` `#0b0b0b`, `bundle.active: false`, `beforeDevCommand` y `beforeBuildCommand` con `npx -y pnpm@10`. Datos en `%APPDATA%\LightKilla\`.
  - `open_driver_site` abre solo la constante `https://pawnio.eu`.
- [ ] **Step 3:** `cargo test --workspace` PASA (usa un `dist/index.html` mínimo si Tauri lo exige; no se versiona). Commit `feat: motor y órdenes de la aplicación`.

### Task 5: Interfaz

**Files:**
- Origen: copia de Display00 con finales LF; la ruta va en el encargo
- Create sin cambios: `src/App.css`, `src/components/{dialogs,themepicker}.css`, `src/styles/{theme,themes,vision,vision-dialogs,anime}.css`, `src/assets/anime/*`, `src/lib/{motion,inputMode,keys,useDialog,useSlidingIndicator,themes}.ts` y sus pruebas, `tsconfig*.json`, `vite.config.ts`, `src/vite-env.d.ts`
- Create cambiando solo nombre y claves (`display00.` → `lightkilla.`): `index.html`, `package.json`, `src/main.tsx`, `src/lib/{theme,uiStyle,settingsSections}.ts` y sus pruebas, `src/components/{ErrorBoundary,ThemePicker,icons}.tsx`
- Create: `src/App.tsx`, `src/components/{LightCanvas,LightPanel,SettingsDialog,ShortcutsDialog}.tsx`, `src/lib/{types,api,lights,mock}.ts`, `src/lib/lights.test.ts`, `src/styles/lightkilla.css` (la última en cargarse), `public/logo.svg`, `scripts/check-display00.mjs`

**Interfaces — Consumes:** el contrato de la tarea 4. **Produces, `lights.ts`:**

```ts
fitLook(l: Light, patch: Partial<Look>): Look              // pasos, y al cambiar de efecto conserva color, brillo y velocidad
sameLook(a: Look, b: Look, effects: Effect[]): boolean      // solo lo que el efecto usa; dos apagadas son iguales
toggled(l: Light): Look                                     // off ↔ lastOn
changes(draft: Light[], original: Light[]): { id: string; look: Look }[]
mergeStates(draft: Light[], original: Light[], next: Light[]): Light[] // conserva lo editado de las luces que siguen
describe(l: Light): string                                  // «Fijo», «Respiración», «Apagada»
placeLights(lights: Light[], w: number, h: number): Map<string, Rect>  // juntas por aparato, sin solaparse, mínimo 120×80
```

Correspondencia con Display00 (mismas clases, orden y marcado; léelo allí en `App.tsx`, `LayoutCanvas.tsx`, `MonitorPanel.tsx`, `SettingsDialog.tsx`):

| Display00 | LightKilla |
|---|---|
| `.tab` por pantalla, `.off` | una por luz visible, con icono de su clase (placa, RAM, teclado); `.off` si está apagada |
| `.monitor` del lienzo, `.disabled` | la luz, con `placeLights` y sin arrastre; `.disabled` apagada; `.monitor-port` = conector, `.monitor-name` = nombre, `.monitor-info` = efecto. Encendida brilla con su color (`--light`), o con un degradado arcoíris si el efecto no usa color |
| pista del lienzo | «Elige una luz. Con doble clic o Espacio la enciendes o la apagas.» |
| lienzo vacío | «No se ha encontrado ningún componente compatible.» y «Volver a buscar» |
| `.auto-btn` | «Apagar todo»: se aplica al momento, incluidas las ocultas; aviso «Todo apagado y guardado» con «Deshacer» |
| Organizar | «Encender todo» (su `lastOn`), también al momento |
| Deshacer, Releer, Atajos, Tema, Ajustes | iguales; el de ver configuración desaparece |
| panel: título, `.chip`, `.panel-sub` | nombre, Encendida/Apagada (`chip-off`), conector y componente |
| `Switch` «Usar esta pantalla» | «Encender esta luz» |
| sección «Imagen» | «Luz»: Efecto (`select`), Color (8 muestras y «Otro color»), Brillo y Velocidad (deslizador con su valor), y con `maxLength` > 0 «Número de LED»; solo lo que admita el efecto; punto de modificado en cada campo |
| sección «Posición» | «Nombre» (40 caracteres; se guarda con Intro o al salir) y, en la placa, `Switch` «Ocultar: no hay nada conectado» |
| «Información del monitor» | «Información del componente»: componente, conector, dónde se guarda |
| — | RAM: nota `.hint` «Según el último cambio. Windows te pedirá permiso al aplicar.» y «Volver a leer»; `ram: "unread"`: tarjeta y panel «Memoria RAM» con «Buscar luces»; `driverMissing`: `.warn` y «Abrir pawnio.eu» |
| barra «Tienes cambios sin aplicar» | igual; al aplicar, «Guardado en los componentes» |
| Ajustes: Apariencia, Pantallas, Actualizaciones, Acerca de | Apariencia (igual), Luces (volver a mostrar ocultas; buscar luces en la RAM si `empty`), Acerca de |

- [ ] **Step 1: Pruebas de `lights.ts`** (con `node`, como Display00): las siete funciones con el fixture, incluidos los casos: `mergeStates` cuando se desconecta el teclado con la placa a medio editar; `sameLook` ignora el color en un efecto arcoíris; `placeLights` con 1 a 12 luces en 375×300, 640×500 y 860×700, sin solapes ni salirse (si no caben a 120×80, baja el tamaño por igual). El fixture cumple `State`.
- [ ] **Step 2:** FALLA → implementa → `npx -y pnpm@10 test:ui` y `npx -y pnpm@10 build` PASAN.
- [ ] **Step 3: Comportamiento.** Mientras se aplica, «Aplicando…» y nada acepta otra orden. Se pinta lo que devuelve el backend, nunca lo supuesto. Cada elemento de `errors` y de `notices` sale en `.toast.error`. `devices-changed` y recuperar el foco releen y pasan por `mergeStates`, salvo con una orden en curso. Atajos: Ctrl+Intro o Ctrl+S aplicar, Ctrl+Z deshacer, Esc descartar, flechas cambiar de luz, Espacio encender o apagar.
- [ ] **Step 4:** `mock.ts`: `installMock()` con `mockIPC`, solo con `import.meta.env.DEV` y fuera de Tauri; no llega a la compilación final (compruébalo buscando `mockIPC` en `dist`). Situaciones por `?mock=`: `normal`, `vacio`, `sin-pawnio`, `ram-sin-leer`, `rechazo`, `lento`; en la consola, `__desconectar()` quita el teclado.
- [ ] **Step 5:** `scripts/check-display00.mjs <carpeta>` compara los CSS y fondos copiados y falla si alguno difiere: `0 diferencias`. Logotipo: el fondo degradado y el trazo blanco de Display00 con una bombilla; iconos con `tauri icon`.
- [ ] **Step 6: Míralo en el navegador** con las herramientas de Chrome DevTools a 375, 640 y 1200 px: los 3 estilos, los temas `grafito`, `claro` y `vision`, y todas las situaciones. Consola limpia, sin desplazamiento horizontal, y `lighthouse_audit` sin rojos en accesibilidad. Capturas fuera del repositorio; rutas en el informe.
- [ ] **Step 7:** Commit `feat: interfaz de LightKilla`.

### Task 6: Instalador y documentación

**Files:**
- Create: `src-tauri/{tauri.bundle.conf.json,installer.nsh}`, `scripts/release.mjs`, `README.md`
- Modify: `package.json` (orden `release`)

- [ ] **Step 1:** `release.mjs`: borra el auxiliar anterior, lo compila (`cargo build --release -p lightkilla-ram`), falla si no existe y ejecuta `tauri build --config src-tauri/tauri.bundle.conf.json`. Esa configuración activa el paquete NSIS `perMachine` en español y añade los recursos `../target/release/lightkilla-ram.exe` → `lightkilla-ram.exe`, `THIRD-PARTY.md` y `LICENSES/`. `installer.nsh` borra `ram-estado.json` al desinstalar.
- [ ] **Step 2:** Ejecuta `npx -y pnpm@10 release`. En el informe: tamaño del instalador (< 10 MB) y de los dos ejecutables; contenido del instalador (con 7-Zip si está; si no, con el `installer.nsi` generado); `requireAdministrator` presente en el auxiliar y ausente en la app. **No lo instales.**
- [ ] **Step 3:** `README.md`: qué hace, componentes admitidos y por qué no más, PawnIO, instalar, desarrollar, cómo añadir una familia (`Driver`), licencias y enlaces al diseño y al plan.
- [ ] **Step 4:** Commit `build: instalador de Windows y documentación`.

### Task 7: Pruebas con los aparatos (la sesión principal, con el usuario delante)

- [ ] **Step 1: Teclado:** color, efecto (confirmar nombres), brillo, apagar; soltar y conectar el cable.
- [ ] **Step 2: Placa:** JRGB1, JRGB2, JARGB 1 y JARGB 2, de una en una; ponerles nombre. Si una JRGB no obedece sola, se ajusta la zona común con su prueba.
- [ ] **Step 3: RAM**, con los juegos cerrados: «Buscar luces», cada módulo, rechazar el permiso una vez.
- [ ] **Step 4:** Dejarlo a gusto del usuario, cerrar la app (ningún proceso `lightkilla*`), apagar el PC del todo y encenderlo: sigue igual y sin destello.
