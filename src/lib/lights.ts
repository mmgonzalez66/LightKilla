/** Lógica de las luces, sin interfaz: lo que se puede pedir, qué ha cambiado y dónde se dibuja. */
import { contrast } from "./themes.ts";
import type { Change, Effect, Light, Look } from "./types.ts";

/** Efecto de una luz apagada. */
export const OFF = "off";

export const isOff = (l: { look: Look }) => l.look.effect === OFF;

const effectOf = (effects: Effect[], id: string) => effects.find((e) => e.id === id);

/* ------------------------------------------------------- Lo que se puede pedir
   Las mismas cuentas que `LightState::fit` (crates/lightkilla-core/src/model.rs). */

const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));

/** El mismo tono a plena intensidad; el negro pasa a blanco. */
export function vivid(color: string): string {
  const rgb = channels(color);
  const max = Math.max(...rgb);
  if (max === 0) return "#ffffff";
  const full = rgb.map((c) => Math.min(255, Math.floor((c * 255 + Math.floor(max / 2)) / max)));
  return `#${full.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

/** El múltiplo de `step` más cercano que no pase de 100. */
const snap = (value: number, step: number) =>
  Math.min(Math.floor((Math.min(value, 100) + Math.floor(step / 2)) / step) * step, maxOf(step));

/** Lo más alto que admite un ajuste que va de `step` en `step`. */
export const maxOf = (step: number) => Math.floor(100 / step) * step;

/** ¿Se le puede pedir ese aspecto? Un efecto de otro programa solo está entre los de la luz mientras lo
 *  lleva puesto. */
export const canShow = (l: Light, { effect }: Look) => effect === OFF || effectOf(l.effects, effect) !== undefined;

/** Aspecto que quedaría al cambiar `patch` en esta luz. Lo que el efecto no admite se queda como
 *  estaba, para recuperarlo al volver a uno que sí. */
export function fitLook(l: Light, patch: Partial<Look>): Look {
  const want = { ...l.look, ...patch };
  const fit = { ...l.look, effect: want.effect };
  const effect = effectOf(l.effects, want.effect);
  if (!effect) return fit;
  if (effect.color) fit.color = vivid(want.color);
  if (effect.brightness) {
    fit.brightness = Math.max(snap(want.brightness, l.brightnessStep), l.brightnessStep);
    fit.length = l.maxLength === 0 ? 0 : Math.min(Math.max(want.length, 1), l.maxLength);
  }
  if (effect.speed) fit.speed = snap(want.speed, l.speedStep);
  return fit;
}

/** ¿Se ven igual? Solo cuenta lo que usa el efecto. */
export function sameLook(a: Look, b: Look, effects: Effect[]): boolean {
  if (a.effect !== b.effect) return false;
  const effect = effectOf(effects, a.effect);
  if (!effect) return true;
  return (
    (!effect.color || a.color === b.color) &&
    (!effect.brightness || (a.brightness === b.brightness && a.length === b.length)) &&
    (!effect.speed || a.speed === b.speed)
  );
}

/** Aspecto al pulsar «Encender esta luz»: apagada ↔ lo último encendido. */
export const toggled = (l: Light): Look => (isOff(l) ? l.lastOn : { ...l.look, effect: OFF });

/** La luz con ese aspecto. Encendida, es también lo que vuelve al apagarla y encenderla. */
export const withLook = (l: Light, look: Look): Light =>
  look.effect === OFF ? { ...l, look } : { ...l, look, lastOn: look };

/** Aspecto de `from` para `to`, o `null` si no tiene ese efecto. El número de LED es de cada
 *  conector. */
export function copyLook(from: Light, to: Light): Look | null {
  const { effect, color, brightness, speed } = from.look;
  return effectOf(to.effects, effect) ? fitLook(to, { effect, color, brightness, speed }) : null;
}

export const describe = (l: Light): string =>
  isOff(l) ? "Apagada" : (effectOf(l.effects, l.look.effect)?.name ?? "Otro efecto");

/** Lo que se lee en su tarjeta. */
export const tileInfo = (l: Light): string => (l.unsaved ? "Sin guardar" : describe(l));

/** Lo que se puede ajustar en el efecto que tiene puesto; `undefined` si está apagada. */
export const currentEffect = (l: Light): Effect | undefined => effectOf(l.effects, l.look.effect);

/* ------------------------------------------------------ Lo que se está editando */

/** Lo que hay que mandar para que `original` quede como el borrador. */
export function changes(draft: Light[], original: Light[]): Change[] {
  return draft.flatMap((d) => {
    const o = original.find((x) => x.id === d.id);
    return o && !sameLook(d.look, o.look, d.effects) ? [{ id: d.id, look: d.look }] : [];
  });
}

/** Para volver a aplicar una luz sin guardar, aunque se vea como se pidió: `changes` no la cuenta. */
export const reapply = ({ id, look }: Light): Change => ({ id, look });

/** Una luz editada. Se guarda esto, y no la lista entera, para que deshacer no reponga lo que
 *  entretanto haya cambiado fuera de la app. */
export interface Edit {
  id: string;
  look: Look;
  lastOn: Look;
}

/** También cuenta lo editado en una luz que se ha vuelto a apagar: se recupera al encenderla. */
export function edits(draft: Light[], original: Light[]): Edit[] {
  return draft.flatMap(({ id, look, lastOn, effects }) => {
    const o = original.find((x) => x.id === id);
    const same = !o || (sameLook(look, o.look, effects) && sameLook(lastOn, o.lastOn, effects));
    return same ? [] : [{ id, look, lastOn }];
  });
}

/** `lights` con esas ediciones puestas; las de luces que no están no cuentan. */
export function withEdits(lights: Light[], list: Edit[]): Light[] {
  if (list.length === 0) return lights;
  return lights.map((l) => {
    const e = list.find((x) => x.id === l.id);
    return e ? { ...l, look: e.look, lastOn: e.lastOn } : l;
  });
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** La lista `next` con los objetos de `prev` que no han cambiado: sus tarjetas no se repintan. */
export function reuse(prev: Light[], next: Light[]): Light[] {
  const list = next.map((n) => {
    const p = prev.find((x) => x.id === n.id);
    return p && same(p, n) ? p : n;
  });
  return list.length === prev.length && list.every((l, i) => l === prev[i]) ? prev : list;
}

/** Incorpora lo que ha devuelto el motor sin perder lo que se está editando, salvo en las luces
 *  en las que `keep` diga que no. `away`: lo editado en luces que no estaban, que vuelve con ellas. */
export function mergeStates(
  draft: Light[],
  original: Light[],
  next: Light[],
  keep: (l: Light) => boolean = () => true,
  away: Edit[] = [],
): Light[] {
  const kept = new Set(next.filter(keep).map((l) => l.id));
  return reuse(draft, withEdits(next, [...edits(draft, original).filter((e) => kept.has(e.id)), ...away]));
}

/** Las ediciones de luces que no están en `lights`. */
export const absent = (list: Edit[], lights: Light[]) => list.filter((e) => !lights.some((l) => l.id === e.id));

/** Lo que hay que guardar aparte para `mergeStates`: lo editado en las luces que ya no están, porque
 *  un aparato puede dejar de responder un momento. `before`: lo que ya se guardaba. */
export function awayEdits(
  draft: Light[],
  original: Light[],
  next: Light[],
  keep: (l: Light) => boolean = () => true,
  before: Edit[] = [],
): Edit[] {
  const kept = new Set(original.filter(keep).map((l) => l.id));
  return absent([...before, ...edits(draft, original).filter((e) => kept.has(e.id))], next);
}

/* ------------------------------------------------------------ Color de la tarjeta */

/** Colores a mano en el panel. */
export const SWATCHES = [
  { name: "Rojo", color: "#ff0000" },
  { name: "Naranja", color: "#ff8000" },
  { name: "Amarillo", color: "#ffff00" },
  { name: "Verde", color: "#00ff00" },
  { name: "Cian", color: "#00ffff" },
  { name: "Azul", color: "#0000ff" },
  { name: "Violeta", color: "#8000ff" },
  { name: "Blanco", color: "#ffffff" },
] as const;

/** Un efecto sin color propio se dibuja con este degradado: tonos claros, para que el texto negro
 *  se lea en todo su recorrido. */
export const RAINBOW = ["#ff8a80", "#ffc46b", "#f5ea62", "#7be38b", "#63d2f5", "#a3aeff", "#f09bf0"];

export interface Led {
  color: string;
  /** Segundo color del resplandor: el mismo, o el otro extremo del arcoíris. */
  color2: string;
  /** Negro o blanco, el que más contraste da sobre `color`. */
  ink: string;
  /** Brillo, de 0 a 1: solo atenúa el resplandor. */
  level: number;
  rainbow: boolean;
}

/** Cómo se enciende la tarjeta de una luz; `null` si está apagada. */
export function ledOf(l: Light): Led | null {
  if (isOff(l)) return null;
  const effect = currentEffect(l);
  const level = effect?.brightness ? l.look.brightness / 100 : 1;
  if (!effect?.color) return { color: RAINBOW[0], color2: RAINBOW[4], ink: "#000000", level, rainbow: true };
  const { color } = l.look;
  const ink = contrast("#000000", color) >= contrast("#ffffff", color) ? "#000000" : "#ffffff";
  return { color, color2: color, ink, level, rainbow: false };
}

/* ------------------------------------------------------------------- Lienzo */

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Alto reservado encima de cada grupo para el nombre del aparato. */
export const LABEL_H = 26;

const LARGE = { w: 208, h: 116 };
const SMALL = { w: 120, h: 80 };
/** Márgenes del lienzo. Arriba está la indicación (en un lienzo estrecho, de dos líneas) y abajo,
 *  si hay alto, la barra de cambios. */
const SIDE = 14;
const margins = (w: number, h: number) => ({ top: w < 460 ? 70 : 56, bottom: h < 420 ? 12 : 76 });

type Placeable = Pick<Light, "id" | "deviceId">;

const byDevice = (lights: Placeable[]) => {
  const groups = new Map<string, string[]>();
  for (const l of lights) groups.set(l.deviceId, [...(groups.get(l.deviceId) ?? []), l.id]);
  return [...groups.values()];
};

/** Reparte los grupos en filas con tarjetas de `w`×`h`; `null` si no caben en `room`. */
function flow(groups: string[][], w: number, h: number, scale: number, room: Rect) {
  const gap = Math.max(2, Math.round(12 * scale));
  const between = Math.max(4, Math.round(28 * scale));
  const cols = Math.floor((room.w + gap) / (w + gap));
  if (cols < 1) return null;
  const rows: { ids: string[]; cols: number; w: number; h: number }[][] = [];
  let used = Infinity;
  for (const ids of groups) {
    const n = Math.min(cols, ids.length);
    const lines = Math.ceil(ids.length / n);
    const block = { ids, cols: n, w: n * (w + gap) - gap, h: LABEL_H + lines * (h + gap) - gap };
    if (used + between + block.w > room.w) {
      rows.push([]);
      used = -between;
    }
    rows[rows.length - 1].push(block);
    used += between + block.w;
  }
  const rowH = rows.map((r) => Math.max(...r.map((b) => b.h)));
  const total = rowH.reduce((a, b) => a + b, 0) + between * (rows.length - 1);
  return { gap, between, rows, rowH, total };
}

/** Sitio de cada luz en un lienzo de `w`×`h`: juntas por aparato, centradas y con el mayor tamaño
 *  que quepa. Si no caben a 120×80, encogen todas por igual. */
export function placeLights(lights: Placeable[], w: number, h: number): Map<string, Rect> {
  const places = new Map<string, Rect>();
  const groups = byDevice(lights);
  if (groups.length === 0) return places;
  const { top, bottom } = margins(w, h);
  const room = { x: SIDE, y: top, w: Math.max(w - 2 * SIDE, 0), h: Math.max(h - top - bottom, 0) };
  let size = LARGE;
  let plan: ReturnType<typeof flow> = null;
  for (let step = 0; step < 58; step++) {
    // Veinte pasos de grande a pequeña y, a partir de ahí, la pequeña a escala.
    const t = Math.min(step / 20, 1);
    const scale = step <= 20 ? 1 : 1 - (step - 20) / 40;
    size = {
      w: Math.floor((LARGE.w + (SMALL.w - LARGE.w) * t) * scale),
      h: Math.floor((LARGE.h + (SMALL.h - LARGE.h) * t) * scale),
    };
    plan = flow(groups, size.w, size.h, scale, room) ?? plan;
    if (plan && plan.total <= room.h) break;
  }
  if (!plan) return new Map(lights.map((l) => [l.id, { x: 0, y: 0, ...size }]));
  const { between } = plan;
  // El conjunto va centrado; las filas, alineadas por la izquierda.
  const left = Math.floor((w - Math.max(...plan.rows.map((r) => r.reduce((sum, b) => sum + b.w + between, -between)))) / 2);
  let y = Math.max(room.y, Math.floor((h - plan.total) / 2));
  y = Math.min(y, Math.max(room.y, room.y + room.h - plan.total));
  for (const [i, row] of plan.rows.entries()) {
    let x = left;
    for (const block of row) {
      block.ids.forEach((id, n) => {
        places.set(id, {
          x: x + (n % block.cols) * (size.w + plan.gap),
          y: y + LABEL_H + Math.floor(n / block.cols) * (size.h + plan.gap),
          ...size,
        });
      });
      x += block.w + between;
    }
    y += plan.rowH[i] + between;
  }
  return places;
}

/** Nombre de cada aparato y la franja que le toca encima de sus luces. */
export function deviceLabels(lights: (Placeable & Pick<Light, "device">)[], places: Map<string, Rect>) {
  return byDevice(lights).map((ids) => {
    const rects = ids.flatMap((id) => places.get(id) ?? []);
    const x = Math.min(...rects.map((r) => r.x));
    const { deviceId, device } = lights.find((l) => l.id === ids[0])!;
    return {
      deviceId,
      device,
      x,
      y: Math.min(...rects.map((r) => r.y)) - LABEL_H,
      w: Math.max(...rects.map((r) => r.x + r.w)) - x,
    };
  });
}
