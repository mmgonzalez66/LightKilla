/** Motor simulado para ver la interfaz en el navegador (`pnpm dev`). Solo se carga en desarrollo
 *  y fuera de Tauri: ver main.tsx. Situaciones: `?mock=normal`, `vacio` (nada compatible), `otra-placa` (lo
 *  mismo y sin PawnIO), `sin-comprobar` (una placa de conectores sin confirmar), `sin-pawnio` (se instala al
 *  abrir su página), `leyendo` (aún no se sabe qué RAM hay y se está buscando), `ram-sin-leer` y
 *  `ram-vacia` (tampoco, pero no se ha leído sola, como con un juego abierto), `fallo`, `sin-guardar`
 *  (la placa falla al guardar la primera vez), `mudo` (la placa no responde), `solo-mudo` (y no hay
 *  nada más) o `lento`. */
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { fitLook, withLook } from "./lights";
import fixture from "./state.fixture.json";
import type { ApplyResult, Change, DeviceError, Light, RamState, State, UpdateInfo } from "./types";
import { installsNow, RESTARTED_KEY } from "./updates";

const BOARD = fixture.lights.find((l) => l.kind === "board")?.device ?? "Placa base";
const RAM_BUSY: DeviceError = {
  device: "Memoria RAM",
  message: "El servicio de LightKilla está ocupado. Espera unos segundos y vuelve a intentarlo.",
};
const GONE: DeviceError = {
  device: BOARD,
  message: "Ya no se encuentra, así que no se ha cambiado. Vuelve a intentarlo y, si sigue igual, reinicia el PC.",
};
const NOT_SAVED: DeviceError = {
  device: BOARD,
  message: "El aparato no ha confirmado el cambio. Mira cómo ha quedado y vuelve a aplicarlo.",
};
const MUTE = `${BOARD}: El aparato no responde. Cierra otros programas de luces y vuelve a intentarlo.`;
const OTHER_BOARD =
  "ASUS TUF GAMING B650-PLUS: no se ha encontrado en ella un controlador de luces compatible. LightKilla solo conoce algunas placas MSI.";
const UNSURE_BOARD = `${BOARD}: LightKilla no tiene comprobados los conectores de este modelo. En la lista puede faltar alguno o salir uno que la placa no tenga.`;
const NO_RAM_HOST = "Memoria RAM: LightKilla solo puede configurarla en placas AMD.";
const NO_RAM_LIGHTS = "Memoria RAM: no ha contestado ninguna luz que LightKilla conozca.";
const BUSY = "El aparato está ocupado. Espera unos segundos y vuelve a intentarlo.";
const NO_SERVICE = "No se ha podido abrir el servicio de actualizaciones. Reinicia el PC y vuelve a intentarlo.";

const isRam = (l: Light) => l.kind === "ram";

/** Versión de package.json, que pone Vite (`define` en vite.config.ts). */
declare const __APP_VERSION__: string;
const NEW_VERSION = "1.0.0";

/** Las actualizaciones, también simuladas. Situaciones: `?mock=actualizacion` (hay una nueva y las
 *  automáticas están apagadas: con ellas no se avisa), `recien-publicada` (al abrir se encuentra una y
 *  se instala sola), `sin-actualizar` (nunca se ha comprobado), `sin-publicar`, `error-actualizacion`
 *  (las automáticas han fallado: se avisa) o `sin-estrenar` (hay una instalada, pero al reiniciar sigue
 *  abriéndose la de antes). Con `fallo` se rechazan las órdenes. Desde la consola,
 *  `__actualizada("1.0.0")`: se ha instalado sola; `__publicada("1.0.0")`: hay una nueva. */
function mockUpdates(mode: string, wait: (ms: number) => Promise<unknown>) {
  const now = () => Math.floor(Date.now() / 1000);
  const modes: Record<string, Partial<UpdateInfo>> = {
    actualizacion: { latest: NEW_VERSION, available: true, automatic: false },
    "recien-publicada": { latest: NEW_VERSION, available: true },
    "sin-actualizar": { latest: null, lastCheck: null },
    "sin-publicar": { latest: null },
    "error-actualizacion": {
      latest: NEW_VERSION,
      available: true,
      error: `No se ha podido descargar la versión ${NEW_VERSION}. Comprueba la conexión a internet y vuelve a intentarlo.`,
    },
    "sin-estrenar": { latest: NEW_VERSION, available: true, installed: NEW_VERSION },
  };
  let info: UpdateInfo = {
    current: __APP_VERSION__,
    latest: __APP_VERSION__,
    available: false,
    automatic: true,
    lastCheck: now() - 2 * 3600,
    error: null,
    installed: null,
    ...modes[mode],
  };
  const set = (patch: Partial<UpdateInfo>) => (info = { ...info, ...patch });
  const reject = (why: string) => {
    if (mode === "fallo") throw why;
  };
  const installed = (version: string) => {
    set({ latest: version, available: true, installed: version });
    return emit("app-updated");
  };
  const look = () => set({ lastCheck: now(), latest: info.latest ?? (mode === "sin-publicar" ? null : info.current) });
  Object.assign(window, {
    __actualizada: (version: string) => {
      localStorage.removeItem(RESTARTED_KEY); // con la marca de la vez anterior no se reiniciaría
      return installed(version);
    },
    __publicada: (version: string) => {
      set({ latest: version, available: true });
      return emit("app-updated");
    },
  });

  return async (cmd: string, payload: unknown) => {
    switch (cmd) {
      case "get_update":
        await wait(20);
        return info;
      case "refresh_update":
        await wait(1000);
        reject(NO_SERVICE);
        look();
        if (installsNow(info) && !info.error) await wait(1500).then(() => installed(info.latest!));
        return info;
      case "check_update":
        await wait(1000);
        reject(NO_SERVICE);
        return look();
      case "install_update":
        await wait(1500);
        reject(NO_SERVICE);
        if (info.available && !info.error) await installed(info.latest!);
        return info;
      case "set_auto_update":
        await wait(300);
        reject(NO_SERVICE);
        return set({ automatic: (payload as { on: boolean }).on });
      case "restart_app":
        reject("el último cambio ha fallado");
        console.info("LightKilla se reiniciaría");
        if (mode === "sin-estrenar") location.reload();
        return null;
    }
  };
}

export function installMock() {
  const mode = new URLSearchParams(location.search).get("mock") ?? "normal";
  const all = structuredClone(fixture) as State;
  const ramLights = all.lights.filter(isRam);
  const mute = mode === "mudo" || mode === "solo-mudo";
  let notices = mute ? [MUTE] : [];
  let unplugged = false;
  let failsToSave = mode === "sin-guardar";
  const noRam: Partial<Record<string, RamState>> = {
    vacio: "none",
    "solo-mudo": "none",
    "sin-pawnio": "driverMissing",
    "otra-placa": "driverMissing",
    leyendo: "unread",
    "ram-sin-leer": "unread",
    "ram-vacia": "unread",
  };
  let ram: RamState = noRam[mode] ?? "ready";
  const board = mode === "vacio" || mode === "otra-placa" ? [OTHER_BOARD] : mode === "sin-comprobar" ? [UNSURE_BOARD] : [];
  let readings = 0;
  let lights = ["vacio", "solo-mudo", "otra-placa"].includes(mode) ? [] : ram === "ready" ? all.lights : all.lights.filter((l) => !isRam(l));

  const state = (): State =>
    structuredClone({
      lights: unplugged || mute ? lights.filter(isRam) : lights,
      ram: ram === "unread" && readings > 0 ? "reading" : ram,
      ramReading: readings > 0,
      unreachable: mute ? [BOARD] : [],
      searchFailed: false,
      unsupported: [...board, ...(ram === "none" ? [NO_RAM_HOST] : ram === "empty" ? [NO_RAM_LIGHTS] : [])],
      notices,
    });
  const update = (id: string, change: (l: Light) => Light) => {
    if (!lights.some((l) => l.id === id)) throw "Ya no se encuentra esa luz.";
    lights = lights.map((l) => (l.id === id ? change(l) : l));
  };
  const apply = (changes: Change[]): ApplyResult => {
    // Uno por aparato, como el motor, aunque fallen varias de sus luces.
    const errors = new Set<DeviceError>();
    for (const { id, look } of changes) {
      const l = lights.find((x) => x.id === id);
      const onBoard = l?.kind === "board";
      if (onBoard && unplugged) errors.add(GONE);
      else {
        const unsaved = onBoard && failsToSave;
        update(id, (x) => ({ ...withLook(x, fitLook(x, look)), unsaved, remembered: false }));
        if (unsaved) errors.add(NOT_SAVED);
      }
    }
    if (errors.has(NOT_SAVED)) failsToSave = false;
    return { state: state(), errors: [...errors] };
  };
  const read = () => {
    if (mode === "fallo") return [RAM_BUSY];
    if (mode === "ram-vacia") ram = "empty";
    else {
      if (ram === "unread") lights = [...lights, ...ramLights];
      ram = "ready";
      lights = lights.map((l) => (isRam(l) ? { ...l, remembered: false } : l));
    }
    return [];
  };

  const wait = (ms: number) => new Promise((r) => setTimeout(r, mode === "lento" ? 2500 : ms));
  /** El servicio atiende las peticiones a la RAM de una en una: un cambio espera a la lectura. */
  let service: Promise<unknown> = Promise.resolve();
  const onRam = <T>(ms: number, job: () => T): Promise<T> => {
    const answer = service.then(() => wait(ms)).then(job);
    service = answer.catch(() => {});
    return answer;
  };
  const readRam = async (ms: number): Promise<ApplyResult> => {
    readings++;
    const errors = await onRam(ms, read);
    readings--;
    return { state: state(), errors };
  };
  const updates = mockUpdates(mode, wait);
  mockIPC(
    async (cmd, payload) => {
      const args = payload as { changes: Change[]; id: string; name: string; hidden: boolean };
      switch (cmd) {
        case "get_state":
          await wait(40);
          return state();
        case "apply_looks": {
          if (mode === "fallo") {
            await wait(250);
            throw BUSY;
          }
          const job = () => apply(args.changes);
          return args.changes.some((c) => ramLights.some((l) => l.id === c.id)) ? onRam(250, job) : wait(250).then(job);
        }
        case "read_ram":
          return readRam(600);
        case "rename_light":
          await wait(20);
          update(args.id, (l) => ({ ...l, name: args.name.trim().slice(0, 40) || (isRam(l) ? `RAM ${l.port.slice(-1)}` : l.port) }));
          return state();
        case "hide_light":
          await wait(20);
          update(args.id, (l) => ({ ...l, hidden: args.hidden }));
          return state();
        case "open_driver_site":
          console.info("Se abriría https://pawnio.eu");
          ram = "unread";
          return null;
      }
      return updates(cmd, payload);
    },
    { shouldMockEvents: true },
  );
  // Al abrirse, la app lee la RAM sola.
  if (ram === "ready" || mode === "leyendo") {
    void readRam(mode === "leyendo" ? 4000 : 1000).then(() => emit("devices-changed"));
  }

  // Desde la consola: lo que en la app de verdad llega de Windows.
  Object.assign(window, {
    __desconectar: (off = true) => {
      unplugged = off;
      return emit("devices-changed");
    },
    __avisar: (...texts: string[]) => {
      notices = texts;
      return emit("devices-changed");
    },
    __cerrar: () => emit("closing"),
  });
}
