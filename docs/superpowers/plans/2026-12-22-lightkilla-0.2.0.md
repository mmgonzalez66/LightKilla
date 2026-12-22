# LightKilla 0.2.0 · Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Que LightKilla no vuelva a pedir permiso de administrador, enseñe solo hardware del PC, se actualice sola en segundo plano y cuente qué ha cambiado en cada versión.

**Architecture:** Un programa nuevo, `lightkilla-servicio.exe`, atiende dos servicios de Windows que se abren a petición y se cierran al acabar: uno habla con la RAM y otro busca e instala versiones firmadas. Una tarea programada inicia el segundo cada seis horas. La app los llama con `lightkilla-core::service` y nunca se eleva. La interfaz de actualizaciones y novedades se copia de Display00.

**Tech Stack:** lo de la 0.1.0 más `windows-service` 0.8, `windows` 0.62 (solo COM del Programador de tareas; ya está en el árbol por Tauri), `minisign-verify` 0.3 y `sha2` 0.11. Sale `hidapi`.

**Spec:** `docs/superpowers/specs/2026-12-21-lightkilla-desde-cero-design.md` (secciones «Servicios de Windows» y «Actualizaciones»: valores exactos; este plan no los repite)

## Global Constraints

- Rama `desde-cero`. Interfaz, errores, comentarios y documentación en español. Commits en Conventional Commits, sin líneas de atribución.
- **Ningún agente escribe en un aparato real**, abre PawnIO, pide elevación, crea servicios o tareas, ni ejecuta un instalador de LightKilla en este PC. Lo que lo necesite se prueba con dobles o con `TASK_VALIDATE_ONLY`, y se dice que falta por probar.
- Nada queda residente: ni bandeja, ni arranque con Windows, ni procesos en reposo. La app no usa la red ni se eleva.
- Los servicios solo aceptan las órdenes exactas de la especificación. Nunca reciben rutas, direcciones ni versiones.
- El aspecto se copia literalmente de Display00 (commit `978a6484e576e0e753caa83a8ffece33e07c2462`): sus CSS, idénticos byte a byte; lo propio, solo en `src/styles/lightkilla.css` y con sus variables.
- Autor, editor y copyright: `mmgonzalez66`. Ni nombres, ni rutas de usuario, ni números de serie reales en los archivos.
- Ninguna clave secreta en el repositorio, en las pruebas ni en los informes.
- `export PATH="$HOME/.cargo/bin:$PATH" CARGO_BUILD_JOBS=4`; `npx -y pnpm@10 <orden>`; no se instala nada global. Nada se publica ni se sube.
- Cada tarea acaba en verde: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `npx -y pnpm@10 build` y `npx -y pnpm@10 test:ui`.

## Review Focus

1. Se instala una versión nueva con cambios sin aplicar o con uno en curso: no se reinicia hasta que acaben y no se pierde nada (tareas 3 y 7).
2. La red devuelve otra cosa: portal de una wifi con 200, corte a media descarga, firma ajena. No se instala nada, se explica y se conserva la última versión conocida (tarea 5).
3. La lectura automática de la RAM acaba antes de que la interfaz escuche: la tarjeta no se queda en «Buscando luces…» (tarea 4).
4. Se cancela el instalador o el desinstalador porque la app está abierta: los servicios y sus archivos siguen como estaban (tarea 6).
5. Otro programa inicia el servicio de la RAM a la vez que la app: la app espera su turno y no confunde los resultados (tarea 2).

**Orden:** 1; después 2 y 3 a la vez; después 4 y 5 a la vez; después 6 y 7 a la vez; al final 8. Las que van a la vez no comparten archivos y se hacen en copias de trabajo separadas.

---

### Task 1: Quitar los teclados

**Files:**
- Delete: `crates/lightkilla-core/src/{via.rs,keyboards.rs}`, `crates/lightkilla-core/tests/via.rs`
- Modify: `crates/lightkilla-core/{Cargo.toml,src/{lib,detect,windows,model,port,settings,feature}.rs,examples/detectar.rs}`, `src-tauri/src/{lib.rs,engine.rs,engine/tests.rs}`, `src/lib/{types.ts,lights.ts,orders.ts,mock.ts,state.fixture.json}` y sus pruebas, `src/components/{LightPanel,LightCanvas,icons}.tsx`, `src/App.tsx`, `scripts/licenses.mjs`, `LICENSES/DEPENDENCIAS.txt`, `Cargo.lock`

**Interfaces — Produces:**

```rust
// detect.rs
pub enum Kind { Board, Ram }                 // «board», «ram»
pub fn scan() -> Scan;                       // sustituye a Scanner: sin hilos, plazos ni `on_late`
pub fn notice(name: &str, error: &LightError) -> String;   // "{name}: {error}"
```

```ts
export type Kind = "board" | "ram";
```

- [ ] **Step 1: Pruebas** que fallen antes del cambio: en `settings.rs`, `olvida_los_teclados` (un `settings.json` con claves `via:342d:e51a/keys` y `via:342d:e51a#2/underglow` en `names`, `hidden`, `last_on` y `unsaved`, más otras de `msi:` y `ram/`, se carga sin las primeras, con las demás y sin aviso); en `detect.rs`, los aparatos USB de este PC dan un solo candidato, la placa.
- [ ] **Step 2:** Quitar el protocolo, `Family::Via`, `Kind::Keyboard`, los hilos por aparato, `HidPort::{read,write}`, `hidapi`, `HidEntry::arrival`, `usage` y lo que solo usaran los teclados en `windows.rs`. Quedan `unopened` y los avisos de una placa que no contesta, `From<io::Error> for LightError` y el aviso de conexión (`watch_hid`). `IconKind` pierde `keyboard`; **`IconKeyboard` se queda**: es del botón «Atajos de teclado».
- [ ] **Step 3:** Rehacer con la placa las pruebas que usaban un teclado para probar otra cosa (un aparato mudo que no impide cambiar los demás, sin guardar, desconectado, ocupado). Se borran las del protocolo VIA, no las de esos comportamientos. En el simulador, `mudo`, `solo-mudo`, `sin-guardar` y `__desconectar` pasan a la placa. `state.fixture.json` sale otra vez de `example_settings`.
- [ ] **Step 4:** `node scripts/licenses.mjs` y revisar que `hidapi` ya no está en `LICENSES/DEPENDENCIAS.txt`. `git grep -in "teclado\|keyboard\|via:\|hidapi\|nut65"` solo da atajos de teclado, la limpieza de ajustes y documentos (tarea 8).
- [ ] **Step 5:** Todo en verde y commit `feat!: solo componentes del PC, sin teclados`.

### Task 2: El servicio de la RAM y su cliente

**Files:**
- Create: `crates/lightkilla-service/{Cargo.toml,src/main.rs,src/host.rs,src/ram.rs}`, `crates/lightkilla-core/src/service.rs`
- Delete: `crates/lightkilla-ram/{src/main.rs,build.rs}` (queda como biblioteca, con sus pruebas)
- Modify: `Cargo.toml`, `crates/lightkilla-core/{Cargo.toml,src/lib.rs,src/ram.rs}`, `src-tauri/src/elevate.rs` (solo `to_args`), `crates/lightkilla-ram/{Cargo.toml,src/pawnio.rs,tests/helper.rs}`, `src-tauri/tauri.conf.json` (`beforeDevCommand`), `src-tauri/tauri.bundle.conf.json`, `scripts/{release,licenses}.mjs`

**Interfaces — Produces:**

```rust
// lightkilla-core/src/service.rs
pub const RAM_SERVICE: &str = "LightKillaRam";
pub const UPDATE_SERVICE: &str = "LightKillaActualizar";
pub const SERVICE_EXE: &str = "lightkilla-servicio.exe";
pub mod exit { pub const DONE: u32 = 0; pub const FAILED: u32 = 1; pub const BAD_ARGS: u32 = 2; pub const UNPROTECTED: u32 = 3; }
pub enum ServiceError { Missing, Disabled, Denied, Busy, NotStarted(u32), Timeout, Lost, Crashed(u32) } // Display en español
impl ServiceError { pub fn may_have_run(&self) -> bool; }   // Timeout, Lost, Crashed
/// Inicia el servicio con esas órdenes y espera a que se pare. Si ya está en marcha, espera su turno. `limit` lo incluye todo.
pub fn run(service: &str, args: &[&str], limit: Duration) -> Result<u32, ServiceError>;

// lightkilla-service/src/host.rs
/// Atiende una petición como servicio de Windows y lo deja parado con el código que devuelva `job`.
pub fn host(name: &'static str, job: fn(&[String]) -> u32) -> windows_service::Result<()>;
// lightkilla-service/src/ram.rs
pub fn serve(args: &[String]) -> u32;       // lo que hacía `main` del auxiliar: parse_args, attend, save
// lightkilla-core/src/ram.rs
pub fn to_args(nonce: u64, req: &RamRequest) -> Vec<String>;   // antes, un texto; `elevate.rs` los junta hasta la tarea 4
```

Textos de `ServiceError`: `Missing` «Falta un servicio de LightKilla. Vuelve a instalar LightKilla.»; `Disabled` «Un servicio de LightKilla está desactivado. Vuelve a instalar LightKilla para activarlo.»; `Denied` «Windows no deja usar el servicio de LightKilla. Vuelve a instalar LightKilla.»; `Busy` «El servicio de LightKilla está ocupado. Espera unos segundos y vuelve a intentarlo.»; `NotStarted(n)` «El servicio de LightKilla no ha podido empezar (error n). Reinicia el PC y, si sigue igual, vuelve a instalar LightKilla.»; los otros tres, «El servicio de LightKilla no ha dicho cómo ha acabado. Vuelve a intentarlo.»

- [ ] **Step 1: Pruebas del cliente** con un doble del servicio (trait privado con `start` y `status`, tiempo simulado): `devuelve_el_codigo_de_salida` (0 y específico 1–3); `espera_su_turno_si_ya_esta_en_marcha` (el inicio da 1056 dos veces y luego empieza); `ocupado_hasta_el_limite` → `Busy` sin haber empezado; `otro_lo_inicia_justo_despues` (cambia el `process_id` entre consultas) → `Lost`; `no_acaba` → `Timeout`; `se_cae` (código 1067) → `Crashed(1067)`; `errores_al_abrir` (1060, 1058, 5, 1053) → `Missing`, `Disabled`, `Denied`, `NotStarted(1053)`. Una de verdad, sin efectos: `run("LightKillaNoExiste", …)` da `Missing`.
- [ ] **Step 2: Pruebas de `host`**: función pura que saca las órdenes de los argumentos que da Windows, con y sin el nombre del servicio delante, sin distinguir mayúsculas, y `None` si alguno no es Unicode; un `job` que entra en pánico cuenta como `FAILED`.
- [ ] **Step 3:** Implementar con `windows-service`: `OWN_PROCESS`, `Running` nada más empezar, sin aceptar paradas, `Stopped` siempre al final (también tras un pánico), con `ServiceExitCode::ServiceSpecific(n)` si `n != 0`. El informe se escribe **antes** de declararse parado. Consultas cada 20 ms. Dentro de un mismo programa, las llamadas a `run` para el mismo servicio van en fila.
- [ ] **Step 4:** `main.rs`: `ram` → `host(RAM_SERVICE, ram::serve)`; `actualizar`, `registrar` y `retirar` llegan en las tareas 5 y 6; cualquier otra cosa imprime «Este programa lo usa LightKilla: no hay que abrirlo.» y sale con 2. Ejecutable de consola y sin manifiesto que pida administrador. La comprobación de Archivos de programa y el límite de 15 s se conservan.
- [ ] **Step 5:** `BusLock::take` crea el cerrojo con `D:(A;;GA;;;WD)`. Prueba: `otro_programa_puede_abrirlo` lee su descriptor y comprueba que «Todos» tiene acceso completo; si el cerrojo ya existía con otros permisos, se usa el que hay.
- [ ] **Step 6:** El instalador lleva `lightkilla-servicio.exe` en vez de `lightkilla-ram.exe`; `release.mjs` lo compila y comprueba que no lleva la carpeta del usuario. Todo en verde y commit `feat: un servicio de Windows habla con la RAM`.

### Task 3: Interfaz de actualizaciones y novedades

**Files:**
- Create: `CHANGELOG.md`, `src/lib/{updates,changelog}.ts` y sus pruebas, `src/components/{WhatsNew.tsx,whatsnew.css}`
- Modify: `src/App.tsx`, `src/main.tsx`, `index.html`, `src/components/SettingsDialog.tsx`, `src/lib/{api,types,mock,uiStyle,settingsSections}.ts` y sus pruebas, `src/styles/lightkilla.css` si hace falta, `scripts/check-display00.mjs` (añade `src/components/whatsnew.css`), `package.json` (`test:ui`)

**Interfaces — Produces** (las órdenes las implementa la tarea 7 con estos nombres):

```ts
export interface UpdateInfo {
  current: string; latest: string | null; available: boolean; automatic: boolean;
  /** Segundos desde 1970; null si nunca se ha comprobado. */
  lastCheck: number | null;
  error: string | null;
  /** Versión más nueva ya instalada mientras esta seguía abierta. */
  installed: string | null;
}
export const getUpdate = () => invoke<UpdateInfo>("get_update");
export const checkUpdate = () => invoke<UpdateInfo>("check_update");
export const installUpdate = () => invoke<UpdateInfo>("install_update");
export const setAutoUpdate = (on: boolean) => invoke<UpdateInfo>("set_auto_update", { on });
export const restartApp = () => invoke<void>("restart_app");
// Evento `app-updated`, con la versión instalada (string)
export function restartBlocked(s: { dirty: boolean; busy: boolean; closing: boolean; focused: boolean }): boolean; // updates.ts
```

Referencia en Display00: `src/App.tsx` 62–78, 598–645, 776–788 y 1003–1016; `src/components/SettingsDialog.tsx` 130–232 y 478–492; `src/lib/{updates,changelog}.ts` y sus pruebas; `src/components/{WhatsNew.tsx,whatsnew.css}`; `CHANGELOG.md` para el formato. Mismos textos con «LightKilla». Sin `kind` ni `instructions`, que aquí no existen.

- [ ] **Step 1: Pruebas** portadas de Display00 para `updates` y `changelog` (clave `lightkilla.lastSeenVersion`), más: `restartBlocked` es falso solo sin cambios, sin nada en curso, sin cierre pedido y con la ventana en primer plano; `DEFAULT_UI_STYLE === "anime"`; `settingsSections` da `apariencia, luces, actualizaciones, acerca`; `CHANGELOG.md` se lee entero y su primera versión es la de `package.json` o mayor.
- [ ] **Step 2:** Apartado «Actualizaciones» de Ajustes: versión instalada; última versión y cuándo se comprobó, o «Aún no se ha comprobado», o «Todavía no hay ninguna versión publicada» (`latest` nulo con `lastCheck`); interruptor «Actualizar automáticamente»; «Buscar actualizaciones» e «Instalar ahora» (solo con `available`); el error, en `dlg-error`. Mientras trabaja, los botones no se repiten ni se pierde el foco.
- [ ] **Step 3:** Píldora «Nueva versión vX disponible» que abre ese apartado; «Novedades» en «Acerca de»; diálogo de novedades una vez tras actualizarse y nunca en la primera instalación.
- [ ] **Step 4:** Reinicio: al llegar `app-updated`, o si `getUpdate()` trae `installed` al abrir, avisa como Display00 y llama a `restartApp()` a los 1,5 s si `restartBlocked` da falso; si no, espera a que lo dé, también tras cambiar de ventana. Un aviso, no uno por intento. Si falla, el texto de Display00 para cerrarla y abrirla a mano.
- [ ] **Step 5:** Anime de serie en `uiStyle.ts` e `index.html` (el tema ya es Sistema). Quien viene de la 0.1.0 debe ver las novedades de la 0.2.0: en `main.tsx`, **antes** de `storedTheme()`, si falta `lightkilla.lastSeenVersion` y existe `lightkilla.themeMigrated`, se anota `0.1.0`; función con nombre y prueba en `changelog.ts`.
- [ ] **Step 6:** Abrir Ajustes cierra los avisos de error y el aviso breve que hubiera, para que no lo tapen; los que salgan con Ajustes abierto se ven.
- [ ] **Step 7:** `CHANGELOG.md` con `## [0.2.0] - 2026-12-22` y `## [0.1.0] - 2026-12-22`, escrito para quien usa la app: sin permisos de administrador, actualizaciones automáticas, novedades, RAM que se lee sola, sin teclados, Anime de serie. Simulador: `actualizacion` (hay una nueva), `sin-actualizar` (nunca comprobado), `sin-publicar`, `error-actualizacion`, y en consola `__actualizada("0.3.0")`.
- [ ] **Step 8:** Verlo en el navegador a 375 px y en escritorio, en los tres estilos, con teclado y sin errores en la consola; capturas al informe. Todo en verde y commit `feat: actualizaciones y novedades en la interfaz`.

### Task 4: La app usa el servicio y lee la RAM sola

**Files:**
- Create: `src-tauri/src/{ram.rs,site.rs}`
- Delete: `src-tauri/src/elevate.rs`
- Modify: `src-tauri/{Cargo.toml,src/lib.rs,src/engine.rs,src/engine/tests.rs}`, `crates/lightkilla-core/src/{model,ram}.rs` (fuera `PermissionDenied` y `HELPER`), `src/App.tsx`, `src/components/{LightPanel,LightCanvas,SettingsDialog}.tsx`, `src/lib/{types,api,orders,mock}.ts`, `state.fixture.json`

**Interfaces:**
- Consumes: `service::{run, RAM_SERVICE, ServiceError, exit}`, `ram::{to_args, REPORT_FILE, RamReport}`.
- Produces:

```rust
// src-tauri/src/ram.rs
pub fn call(req: &RamRequest) -> Result<RamReport, LightError>;    // límite 60 s
// engine.rs
pub enum RamState { None, DriverMissing, Reading, Unread, Empty, Ready }   // interfaz: "reading"
pub fn read_ram(&self) -> ApplyResult;        // la que pide el usuario: sus fallos se explican
pub fn read_ram_quietly(&self) -> bool;       // al abrir: calla sus fallos; `true` si hay que volver a pedir el estado
```

- [ ] **Step 1: Pruebas de `call`** con la función que traduce el resultado: 0 con informe del mismo `nonce` → informe; 0 con otro `nonce` o sin informe → `Unknown`; 1 → `Unknown`; 2 y 3 → informe con `BadArgs` y `Unprotected`; error con `may_have_run()` → el informe si es el suyo y, si no, `Unknown`; los demás errores → `Explained` con su texto (asegura que no se ha tocado nada).
- [ ] **Step 2: Pruebas del motor**: `leer_no_impide_cambiar_la_placa_ni_cerrar` (con una lectura parada, `get_state` y `apply_looks` de la placa acaban y `request_close` da `Now`); `lo_leido_se_descarta_si_se_ha_cambiado_la_ram` (una lectura vieja que acaba después de un cambio no lo pisa y se repite, como mucho 3 veces); `cambiar_la_ram_espera_a_la_lectura` (nunca «ocupado»); `la_lectura_automatica_calla` (juego abierto, sin PawnIO, servicio ausente: sin errores ni avisos); `buscando_solo_si_no_se_sabe_nada` (`Reading` si no hay módulos conocidos; `Ready` si los hay); `recordada_hasta_leerla` (`remembered` pasa a falso tras una lectura completa o, en los módulos cambiados, tras un cambio verificado, y vuelve a verdadero si un cambio acaba sin saberse).
- [ ] **Step 3:** `read_ram*` no toma el turno ni retiene `memory` durante la llamada. `Memory` lleva un contador de cambios enviados y los módulos vistos en esta sesión. En `setup`, un hilo llama a `read_ram_quietly` y, si da `true`, emite `devices-changed`. `CLOSE_LIMIT` 90 s.
- [ ] **Step 4:** Interfaz: el primer estado se pide cuando los `listen` ya han contestado. «Volver a leer los componentes» y F5 leen también la RAM si se puede. `reading` → tarjeta «Memoria RAM» con «Buscando luces…»; `unread` → la de ahora, con «Buscar luces». Fuera todos los textos de permiso de Windows, el modo `rechazo` y su prueba; entra el modo `leyendo`. La nota de la RAM recordada queda en «Según lo último que se leyó o cambió» con «Volver a leer».
- [ ] **Step 5:** `git grep -in "permiso\|administrador\|runas\|elev"` en `src` y `src-tauri` solo da lo que sigue siendo verdad. Todo en verde, interfaz vista con el simulador y commit `feat: la RAM se lee sola y sin pedir permiso`.

### Task 5: El actualizador

**Files:**
- Create: `crates/lightkilla-core/src/update.rs`, `crates/lightkilla-service/src/{update.rs,http.rs}`, `packaging/minisign.pub`, `crates/lightkilla-service/tests/data/{SHA256SUMS,SHA256SUMS.minisig,prueba.pub}`
- Modify: `crates/lightkilla-core/src/lib.rs`, `crates/lightkilla-service/{Cargo.toml,src/main.rs}`

**Interfaces — Produces:**

```rust
// lightkilla-core/src/update.rs
pub const FOLDER: &str = "actualizaciones";   pub const STATUS_FILE: &str = "estado.json";
pub struct Version(pub u32, pub u32, pub u32); // Ord; FromStr acepta «1.2.3» y nada más; Display
pub struct UpdateStatus { pub last_check: Option<u64>, pub latest: Option<String>, pub error: Option<String>, pub installed: Option<String> } // camelCase, campos que falten = None, los de más se ignoran
pub fn read_status(folder: &Path) -> UpdateStatus;      // sin archivo o dañado: vacío
pub fn write_status(folder: &Path, status: &UpdateStatus) -> io::Result<()>;   // write_whole
pub fn automatic() -> bool;                             // sin valor o ilegible: true
pub fn set_automatic(on: bool) -> io::Result<()>;
// lightkilla-service/src/update.rs
pub enum Order { Check, Install, Automatic(bool), Scheduled }
pub fn parse(args: &[String]) -> Option<Order>;
pub fn serve(args: &[String]) -> u32;
// lightkilla-service/src/http.rs
pub fn text(url: &str, limit: usize) -> Result<Option<Vec<u8>>, String>;       // None: 404
pub fn download(url: &str, to: &Path, limit: u64) -> Result<(), String>;
```

- [ ] **Step 1: Pruebas de `core::update`**: versiones (`v1.2.3`, `1.2`, `1.2.3-beta`, `01.2.3`, `4294967296.0.0` no valen; 0.10.0 > 0.9.9); estado que falta, dañado, con campos de más.
- [ ] **Step 2: Pruebas de la firma y las sumas** con una clave de prueba hecha con minisign 0.12 (la secreta no se guarda): buena; un byte cambiado; otra clave; firma de otro archivo; sin la línea del instalador; con dos; huella corta; `../` o otra arquitectura en el nombre. `packaging/minisign.pub` se puede leer y no es la de prueba.
- [ ] **Step 3: Pruebas de `http`** contra un servidor local en un hilo (la función interna acepta `http` solo en pruebas; la pública rechaza lo que no sea `https`): 200; 404 → `None`; 500 → error; cuerpo mayor que el tope, con y sin `Content-Length`; cuerpo cortado; servidor que no contesta (plazo corto en la prueba). Una descarga fallida no deja archivo.
- [ ] **Step 4: Pruebas del recorrido** con un doble de la red y del instalador: `buscar` no instala; `programada` instala solo si es automática; igual o más vieja no se instala; sin publicar → `latest` nulo, sin error y con `last_check`; error de red → conserva `latest`, apunta el error y sale con 1; huella distinta → no se ejecuta nada; el instalador falla → vuelven los nombres apartados y lo dice con su código; bien → `installed`, sin error y sin el archivo descargado; al empezar cualquier orden, si falta `lightkilla.exe` o `lightkilla-servicio.exe` y hay uno apartado, recupera su nombre (el del número más alto), y después se borran los demás `*.viejo` y las descargas que se dejen.
- [ ] **Step 5:** Implementar según la especificación. Textos de `releases/latest/download/`; instalador de `releases/download/v<versión>/`. WinHTTP con proxy automático, `User-Agent: LightKilla/<versión>`, 30 s por operación y 10 min en total. Instalador con `/S /UPDATE`, `TEMP` y `TMP` en la carpeta protegida y 5 min como mucho. El estado se escribe antes de acabar. Errores en español que dicen qué hacer. `main.rs`: `actualizar` → `host(UPDATE_SERVICE, update::serve)`.
- [ ] **Step 6:** Todo en verde y commit `feat: buscar e instalar versiones firmadas`.

### Task 6: Registro, tarea programada e instalador

**Files:**
- Create: `crates/lightkilla-service/src/{setup.rs,tarea.xml}`, `scripts/prueba-instalador.ps1`
- Modify: `crates/lightkilla-service/{Cargo.toml,src/main.rs}`, `src-tauri/installer.nsh`

**Interfaces — Produces:** `lightkilla-servicio.exe registrar` y `retirar`: 0 si todo ha ido bien, 1 si no, con el motivo en la salida.

- [ ] **Step 1: Pruebas**: `permisos_de_los_servicios` (el SDDL se convierte y, con `AccessCheck` y la sesión actual sin elevar, se puede consultar e iniciar, y no parar, borrar, cambiar la configuración ni los permisos; si la prueba corre como administrador, esa parte se salta y lo dice); `windows_acepta_la_tarea` (el XML con `TASK_VALIDATE_ONLY`, y uno con el intervalo mal, no); los nombres y órdenes del XML son los de las constantes; la línea de órdenes lleva la ruta entre comillas.
- [ ] **Step 2:** `registrar`: crea `actualizaciones\`; para cada servicio, abrir y cambiar su configuración o crearlo; descripción y permisos; registrar la tarea por COM con `TASK_CREATE_OR_UPDATE`. `retirar`: quita la tarea y los servicios aunque falte alguno y espera hasta 30 s a que se cierren. Los dos siguen con lo demás si algo falla y lo cuentan todo.
- [ ] **Step 3: Ganchos.** `PREINSTALL`, tras comprobar la carpeta: borra `lightkilla-ram.exe` (0.1.0) y los `*.viejo` que se dejen; si es una actualización en silencio, aparta `lightkilla.exe` y `lightkilla-servicio.exe` como `….N.viejo`; si no, primero `CheckIfAppIsRunning` y después aparta solo el del servicio. `POSTINSTALL`: `registrar`; si falla, lo dice y sale con código distinto de 0. `PREUNINSTALL`: primero `CheckIfAppIsRunning`, después `retirar`, y borra `ram-estado.*`, `*.viejo` y `actualizaciones\`. Sin ventanas de consola a la vista.
- [ ] **Step 4:** Probar los ganchos sin elevar con un guion NSIS mínimo en el directorio temporal que incluya una copia de `installer.nsh` con la carpeta permitida cambiada y un `lightkilla-servicio.exe` de mentira que apunte sus órdenes: instalar limpio, actualizar en silencio con los dos programas en uso, cancelar con la app abierta, fallo de `registrar` y desinstalar.
- [ ] **Step 5:** `scripts/prueba-instalador.ps1 -Instalador <exe> [-Nuevo <exe>]`, solo con `CI=true` y como administrador: instala en silencio; comprueba servicios, cuenta, permisos y tarea; un usuario sin privilegios puede iniciarlos y no cambiarlos; `leer` da un informe con su `nonce`; una orden mala sale con 2; actualiza con la app abierta y el proceso viejo sigue vivo; desinstala y no queda ningún servicio, tarea ni archivo.
- [ ] **Step 6:** Todo en verde, `npx -y pnpm@10 release` genera el instalador (sin ejecutarlo) y commit `feat: el instalador deja listos los servicios y la tarea`.

### Task 7: La app y las actualizaciones

**Files:**
- Create: `src-tauri/src/update.rs`
- Modify: `src-tauri/{Cargo.toml,build.rs,capabilities/default.json,src/lib.rs}`

**Interfaces:**
- Consumes: `UpdateInfo` y las cinco órdenes de la tarea 3; `update::*` y `service::*` del núcleo.
- Produces: `get_update`, `check_update`, `install_update`, `set_auto_update(on)`, `restart_app`; evento `app-updated`.

- [ ] **Step 1: Pruebas**: `UpdateInfo` se arma bien (nueva, igual, más vieja, `latest` ilegible → `available` falso; `installed` solo si es más nueva que esta); JSON con los nombres de la tarea 3; `las_ordenes_coinciden` con 11; el vigilante avisa una vez cuando `estado.json` se sustituye con otra versión, no avisa con la misma y mira una vez al empezar.
- [ ] **Step 2:** `check_update` 90 s, `install_update` 20 min y `set_auto_update` 30 s como límites de `service::run`. Un servicio que acaba con 1 devuelve el `UpdateInfo` con su error, no un rechazo; un `ServiceError` sí es un rechazo con su texto. `restart_app` solo si `request_close()` da `Now`; si no, «Hay un cambio en curso: LightKilla se reiniciará cuando termine.»
- [ ] **Step 3:** Vigilante con `FindFirstChangeNotificationW` sobre `actualizaciones\`, sin sondeos; sin carpeta (en desarrollo) no hace nada. Se compara con la versión de esta app.
- [ ] **Step 4:** Todo en verde y commit `feat: la app busca, instala y estrena las versiones nuevas`.

### Task 8: Versión 0.2.0, documentación y publicación

**Files:**
- Create: `.github/workflows/{ci.yml,release.yml}`
- Modify: `Cargo.toml`, `Cargo.lock`, `package.json`, `src-tauri/tauri.conf.json` (0.2.0), `README.md`, `THIRD-PARTY.md`, `LICENSES/`, `scripts/licenses.mjs`

- [ ] **Step 1:** Versión 0.2.0 en los tres sitios y una comprobación de que coinciden, junto con la primera entrada de `CHANGELOG.md` (en `scripts/release.mjs` y en `ci.yml`).
- [ ] **Step 2:** README para quien no sabe de esto: qué componentes; sin permisos al usarla; qué deja en el PC (dos servicios que solo se abren cuando hacen falta y una tarea), qué hace cada uno, cómo se apagan las actualizaciones y cómo se quita todo; qué se conecta a internet y a dónde; contrapartida de seguridad; tabla de fallos al día; cómo publicar una versión. Nada que siga hablando del teclado, del aviso de la RAM ni de `lightkilla-ram.exe`. Licencias de los paquetes nuevos.
- [ ] **Step 3:** `ci.yml` (en cada cambio, Windows): formato, `clippy`, pruebas, `tsc`, `test:ui`, copia de Display00 en su commit y `check-display00`, instalador y `prueba-instalador.ps1`. `release.yml` (etiqueta `v*`), adaptado del de Display00: la etiqueta coincide con la versión; mismas pruebas; notas desde `CHANGELOG.md`; un trabajo aparte, sin código del proyecto, crea y firma `SHA256SUMS` con el secreto `MINISIGN_SECRET_KEY`, comprueba la firma con `packaging/minisign.pub` y publica. Acciones fijadas por hash; permisos mínimos.
- [ ] **Step 4:** `npx -y pnpm@10 release`: instalador 0.2.0, tamaño, huella SHA-256 y contenido revisado. Todo en verde y commit `chore: LightKilla 0.2.0`.
