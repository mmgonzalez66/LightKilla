/** Lo que se dice y lo que queda en el borrador cuando el motor responde a una orden. */
import { canShow, changes, isOff, sameLook, withLook } from "./lights.ts";
import type { ApplyResult, Change, DeviceError, Light, State } from "./types.ts";

/** «Aplicar cambios», «Apagar todo», «Encender todo» y el «Deshacer» de estas dos. */
export type Order = "apply" | "off" | "on" | "back";

/** Así llama el motor a un aparato que ya no está y del que no recuerda el nombre. */
const UNKNOWN = "Componente";
export const NOT_BACK = "Las luces no han vuelto a como estaban";
const NO_SEARCH = "No se han podido buscar los aparatos USB";

/** Lo que hace el botón de todas las luces: las enciende si se ven todas apagadas y, si no, las apaga.
 *  Se mira cómo están de verdad, no lo que se esté editando. Con una sin guardar sigue apagando, para
 *  poder repetirlo. */
export function lightsNext(lights: Light[]): "off" | "on" {
  const visible = lights.filter((l) => !l.hidden);
  return visible.length > 0 && visible.every(isOff) && !lights.some((l) => l.unsaved) ? "on" : "off";
}

/** «A», «A y B», «A, B y C». */
const listed = (names: string[]) =>
  names.length < 2 ? names.join() : `${names.slice(0, -1).join(", ")} y ${names[names.length - 1]}`;

/** «MSI PRO B650M-P no responde», «A y B no responden»; `null` si no hay ninguno. */
const mute = (names: string[]): string | null =>
  names.length === 0 ? null : `${listed(names)} ${names.length === 1 ? "no responde" : "no responden"}`;

/** Por qué no hay ninguna luz en pantalla. */
export function emptyText({ unreachable, searchFailed }: State): string {
  if (searchFailed) return "No se han podido buscar los componentes.";
  const text = mute(unreachable);
  return text ? `${text}.` : "No se ha encontrado ningún componente compatible.";
}

/** Aviso al volver a leer los componentes. La placa va primero: si falta, no es por la RAM ni por PawnIO. */
export function rereadText(state: State): string {
  const { lights, ram, unreachable, searchFailed } = state;
  if (ram === "none") {
    const all = lights.length > 0 && unreachable.length === 0 && !searchFailed;
    return all ? "Componentes leídos" : emptyText(state).slice(0, -1); // los avisos van sin punto final
  }
  const seen = lights.some((l) => l.kind === "board");
  const board = searchFailed ? NO_SEARCH : (mute(unreachable) ?? (seen ? null : "No se ha encontrado ninguna placa compatible"));
  return [board, ramText(ram, lights.filter((l) => l.kind === "ram").length)].filter((s) => s !== null).join(". ");
}
function ramText(ram: State["ram"], n: number): string {
  if (ram === "driverMissing") return "Sigue faltando PawnIO";
  if (n === 0) return "No se ha encontrado ninguna luz en la memoria RAM";
  return `Memoria RAM leída: ${n} ${n === 1 ? "luz" : "luces"}`;
}

/** La lista con esos aspectos puestos. */
export function withLooks(lights: Light[], list: Change[]): Light[] {
  return lights.map((l) => {
    const c = list.find((x) => x.id === l.id);
    return c ? withLook(l, c.look) : l;
  });
}

/** Lo que hay que mandar para volver a `before`. `stuck`: los nombres de las que no pueden, por tener un
 *  efecto de otro programa. Mandarlo haría que se rechazara el aparato entero. */
export function wayBack(before: Light[], lights: Light[]): { sent: Change[]; stuck: string[] } {
  const all = changes(withLooks(lights, before), lights);
  const stuck = lights.filter((l) => all.some((c) => c.id === l.id && !canShow(l, c.look)));
  return { sent: all.filter((c) => !stuck.some((l) => l.id === c.id)), stuck: stuck.map((l) => l.name) };
}

/** Qué luces conservan lo que se estaba editando: las que no se han mandado y, solo al aplicar,
 *  las de los aparatos que han fallado, para reintentarlo. Las demás órdenes son inmediatas: si
 *  algo falla, su tarjeta enseña cómo está de verdad y se reintenta volviendo a pulsar. */
export function survives(kind: Order, sent: Change[], errors: DeviceError[]): (l: Light) => boolean {
  const ids = new Set(sent.map((c) => c.id));
  const failed = new Set(errors.map((e) => e.device));
  return (l) => !ids.has(l.id) || (kind === "apply" && failed.has(l.device));
}

/** Por qué esas luces no pueden volver; `null` si no hay ninguna. */
export function stuckText(names: string[]): string | null {
  if (names.length === 0) return null;
  const [can, was, had] = names.length === 1 ? ["puede", "estaba", "tenía"] : ["pueden", "estaban", "tenían"];
  return `${listed(names)} no ${can} volver a como ${was}: ${had} un efecto que LightKilla no sabe poner`;
}

export interface Outcome {
  /** Aviso, además de los errores; `null` si no hay nada más que decir: al apagar o encender, que ha
   *  fallado y no ha cambiado nada. */
  text: string | null;
  /** Con «Deshacer». */
  undo: boolean;
}

/** Aviso de una orden. Solo dice «todo» si se sabe que es todo. `before`: las luces antes de la
 *  orden; `draft`: el borrador que ha quedado; `stuck`: las que no podían volver (`wayBack`). */
export function outcome(
  kind: Order, sent: Change[], before: Light[], { state, errors }: ApplyResult, draft: Light[], stuck: string[] = [],
): Outcome {
  const failed = new Set(errors.map((e) => e.device));
  const touched = before.filter((l) => sent.some((c) => c.id === l.id));
  const partial = failed.has(UNKNOWN) || touched.some((l) => failed.has(l.device));
  const others = touched.some((l) => !failed.has(l.device));

  if (kind === "apply") return { text: partial ? null : "Guardado en los componentes", undo: false };
  if (kind === "back") {
    const rest = partial || stuck.length > 0;
    const head = others ? `Las ${rest ? "demás " : ""}luces vuelven a estar como antes` : NOT_BACK;
    return { text: [head, stuckText(stuck)].filter((s) => s !== null).join(". "), undo: partial };
  }

  const undo = state.lights.some((l) => {
    const b = before.find((x) => x.id === l.id);
    return b !== undefined && !sameLook(b.look, l.look, l.effects);
  });
  if (partial && !undo) return { text: null, undo };
  if (partial && !others) return { text: "Algunas luces sí han cambiado", undo };

  const off = kind === "off";
  const rest = [
    state.ram === "unread" && "Las de la RAM aún no se conocen",
    state.ram === "reading" && "Las de la RAM aún se están buscando",
    state.ram === "driverMissing" && "Las de la RAM no: falta PawnIO",
    state.lights.some((l) => l.remembered && !failed.has(l.device)) &&
      "Las de la RAM, según lo último que se leyó: pulsa F5 para comprobarlas",
    state.lights.some((l) => l.unsaved && !failed.has(l.device)) && "Quedan luces sin guardar",
    state.searchFailed && NO_SEARCH,
    mute(state.unreachable.filter((name) => !failed.has(name))),
    changes(draft, state.lights).length > 0 && "Quedan otros cambios sin aplicar",
  ].filter((s) => typeof s === "string");
  const seenAll = !state.searchFailed && state.unreachable.length === 0 && state.unsupported.length === 0;
  const all = seenAll && (off ? state.lights.every(isOff) : !state.lights.some((l) => !l.hidden && isOff(l)));
  const head = partial
    ? `${off ? "Apagadas" : "Encendidas"} las demás luces`
    : all && rest.length === 0
      ? `Todo ${off ? "apagado" : "encendido"} y guardado`
      : off
        ? "Apagadas y guardadas las luces encontradas"
        : "Encendidas y guardadas las luces que estaban apagadas";
  return { text: [head, ...rest].join(". "), undo };
}
