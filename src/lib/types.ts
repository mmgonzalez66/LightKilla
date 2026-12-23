/** Lo que se intercambia con el motor (JSON exacto; `state.fixture.json` es un `State` suyo). */

/** Aspecto de una luz. Apagada: `effect` es "off". */
export interface Look {
  effect: string;
  /** `#rrggbb`, siempre a plena intensidad: la atenúa `brightness`. */
  color: string;
  brightness: number;
  speed: number;
  /** Número de LED; 0 si no se aplica. */
  length: number;
}

/** Un efecto y lo que se puede ajustar en él. */
export interface Effect {
  id: string;
  name: string;
  color: boolean;
  brightness: boolean;
  speed: boolean;
}

export type Kind = "board" | "ram";

export interface Light {
  /** Texto opaco: no se descompone. */
  id: string;
  deviceId: string;
  kind: Kind;
  device: string;
  port: string;
  name: string;
  hidden: boolean;
  /** Solo en la RAM: es lo último que se leyó o cambió, no lo que hay ahora. */
  remembered: boolean;
  /** El último cambio falló cuando ya podía haberse escrito algo: puede verse bien y no estar
   *  guardado. Lo quita un cambio correcto. */
  unsaved: boolean;
  /** Sin "off". */
  effects: Effect[];
  brightnessStep: number;
  speedStep: number;
  /** 0: esta luz no tiene número de LED. */
  maxLength: number;
  look: Look;
  /** Lo que hay que mandar para encenderla. */
  lastOn: Look;
}

/** `unread` y `reading`: aún no se sabe qué luces tiene; con `reading`, se están buscando. */
export type RamState = "none" | "driverMissing" | "unread" | "reading" | "empty" | "ready";

export interface State {
  lights: Light[];
  ram: RamState;
  /** Se está leyendo la RAM, también si ya se conocen sus luces. */
  ramReading: boolean;
  /** Aparatos conectados que no se han podido abrir o leer: sus luces no están en la lista. */
  unreachable: string[];
  /** No se ha podido buscar ningún aparato USB. */
  searchFailed: boolean;
  /** Lo que hay en el PC y no se puede configurar, o no del todo: puede haber más luces que las de la lista. */
  unsupported: string[];
  notices: string[];
}

export interface Change {
  id: string;
  look: Look;
}

export interface DeviceError {
  /** El mismo texto que `Light.device`, o "Ajustes" o "Componente". */
  device: string;
  message: string;
}

export interface ApplyResult {
  state: State;
  errors: DeviceError[];
}

/** Las actualizaciones: lo que sabe el servicio que las busca y las instala. */
export interface UpdateInfo {
  /** La versión abierta. */
  current: string;
  /** null si no se conoce ninguna: sin comprobar o sin publicar. */
  latest: string | null;
  /** `latest` es más nueva que `current`, también si ya está instalada. */
  available: boolean;
  /** Se instalan solas. */
  automatic: boolean;
  /** Segundos desde 1970; null si nunca se ha comprobado. */
  lastCheck: number | null;
  error: string | null;
  /** La que hay instalada, si es más nueva que `current`: falta reiniciar. */
  installed: string | null;
}
