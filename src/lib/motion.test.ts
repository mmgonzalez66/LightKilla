import assert from "node:assert/strict";
import { fadeThemeChange, prefersReducedMotion, themeVeil, THEME_SWAP, THEME_VEIL_MS } from "./motion.ts";

const counter = () => {
  const c = { n: 0, fn: () => { c.n++; } };
  return c;
};

// Entorno falso: raíz y velo que registran en orden, y temporizador manual.
const makeEnv = () => {
  const log: string[] = [];
  const root = {
    classList: {
      add: (c: string) => { log.push(`add:${c}`); },
      remove: (c: string) => { log.push(`remove:${c}`); },
    },
  };
  let made = 0;
  const veil = (ms: number) => {
    const id = ++made;
    log.push(`veil${id}(${ms})`);
    return { remove: () => { log.push(`remove${id}`); } };
  };
  type Timer = { id: number; fn: () => void; ms: number; live: boolean };
  const timers: Timer[] = [];
  const cancelled: unknown[] = [];
  let nextId = 1;
  const schedule = (fn: () => void, ms: number) => {
    const t: Timer = { id: nextId++, fn, ms, live: true };
    timers.push(t);
    return t.id;
  };
  const cancel = (h: unknown) => {
    cancelled.push(h);
    const t = timers.find((x) => x.id === h);
    if (t) t.live = false;
  };
  const fire = (t: Timer) => {
    if (!t.live) return;
    t.live = false;
    t.fn();
  };
  const fireAll = () => timers.forEach(fire);
  const opts = { reduced: false, root, veil, schedule, cancel };
  return { log, root, timers, cancelled, schedule, cancel, fire, fireAll, veil, opts };
};

// sin opciones bajo node: sin document ni matchMedia
assert.equal(prefersReducedMotion(), false);
{
  const u = counter();
  fadeThemeChange(u.fn);
  assert.equal(u.n, 1);
}

// la duración por defecto es corta (fundido de 200-250 ms)
assert.ok(THEME_VEIL_MS >= 200 && THEME_VEIL_MS <= 250, `THEME_VEIL_MS=${THEME_VEIL_MS}`);

// reduced: update síncrono, sin velo ni temporizador
{
  const e = makeEnv();
  const u = counter();
  fadeThemeChange(u.fn, { ...e.opts, reduced: true });
  assert.equal(u.n, 1);
  assert.deepEqual(e.log, []);
  assert.equal(e.timers.length, 0);
  assert.equal(e.cancelled.length, 0);
}

// sin velo posible (sin DOM): update síncrono, sin marcar la raíz y nada programado
{
  const e = makeEnv();
  const u = counter();
  fadeThemeChange(u.fn, { ...e.opts, veil: () => undefined });
  assert.equal(u.n, 1);
  assert.deepEqual(e.log, []);
  assert.equal(e.timers.length, 0);
}

// el velo (aspecto anterior) y la marca sin transiciones van antes de pintar el tema nuevo,
// y se quitan juntos al acabar el fundido
assert.equal(THEME_SWAP, "theme-swap");
{
  const e = makeEnv();
  const order: string[] = [];
  fadeThemeChange(() => { order.push(`update(log=${e.log.join(",")})`); }, e.opts);
  assert.deepEqual(order, [`update(log=veil1(${THEME_VEIL_MS}),add:theme-swap)`]);
  assert.equal(e.timers.length, 1);
  assert.equal(e.timers[0].ms, THEME_VEIL_MS);
  assert.ok(!e.log.includes("remove1"), "el velo no debe quitarse antes de tiempo");
  assert.ok(!e.log.includes("remove:theme-swap"), "la marca no debe quitarse antes de tiempo");
  e.fireAll();
  assert.deepEqual(e.log, [`veil1(${THEME_VEIL_MS})`, "add:theme-swap", "remove1", "remove:theme-swap"]);
  assert.equal(e.cancelled.length, 0);
}

// duración personalizada: la reciben el velo (su animación) y el temporizador
{
  const e = makeEnv();
  const u = counter();
  fadeThemeChange(u.fn, { ...e.opts, duration: 750 });
  assert.equal(u.n, 1);
  assert.deepEqual(e.log, ["veil1(750)", "add:theme-swap"]);
  assert.equal(e.timers[0].ms, 750);
  e.fireAll();
}

// dos cambios rápidos: el segundo cancela el temporizador y quita ya el primer velo
{
  const e = makeEnv();
  const u = counter();
  fadeThemeChange(u.fn, e.opts);
  const firstHandle = e.timers[0].id;
  fadeThemeChange(u.fn, e.opts);
  assert.equal(u.n, 2);
  assert.deepEqual(e.cancelled, [firstHandle]);
  assert.deepEqual(e.log, [
    `veil1(${THEME_VEIL_MS})`, "add:theme-swap", "remove1", "remove:theme-swap",
    `veil2(${THEME_VEIL_MS})`, "add:theme-swap",
  ]);
  e.fireAll(); // el primero está cancelado: solo quita el segundo velo y su marca
  assert.deepEqual(e.log.slice(6), ["remove2", "remove:theme-swap"]);
}

// update lanza: el error se propaga y el velo se quita igualmente
{
  const e = makeEnv();
  assert.throws(() => fadeThemeChange(() => { throw new Error("boom"); }, e.opts), /boom/);
  assert.equal(e.timers.length, 1);
  e.fireAll();
  assert.deepEqual(e.log, [`veil1(${THEME_VEIL_MS})`, "add:theme-swap", "remove1", "remove:theme-swap"]);
}

// tras quitar el velo, un cambio nuevo no cancela nada ni lo quita dos veces
{
  const e = makeEnv();
  const u = counter();
  fadeThemeChange(u.fn, e.opts);
  e.fireAll();
  fadeThemeChange(u.fn, e.opts);
  assert.equal(u.n, 2);
  assert.equal(e.cancelled.length, 0);
  e.fireAll();
  assert.deepEqual(e.log.filter((x) => !x.endsWith("theme-swap")), [`veil1(${THEME_VEIL_MS})`, "remove1", `veil2(${THEME_VEIL_MS})`, "remove2"]);
}

// themeVeil: capa fija con el --bg actual, animada lo que se pida, que se puede quitar
{
  const appended: unknown[] = [];
  let removed = 0;
  let bg = " #123456";
  type El = { tag: string; className: string; style: Record<string, string>; attrs: Record<string, string>; setAttribute(k: string, v: string): void; remove(): void };
  const root = {};
  const doc = {
    documentElement: root,
    body: { append: (el: unknown) => { appended.push(el); } },
    defaultView: {
      getComputedStyle: (el: unknown) => ({ getPropertyValue: (k: string) => (el === root && k === "--bg" ? bg : "") }),
    },
    createElement: (tag: string): El => ({
      tag, className: "", style: {}, attrs: {},
      setAttribute(k, v) { this.attrs[k] = v; },
      remove() { removed++; },
    }),
  } as unknown as Document;
  const v = themeVeil(230, doc);
  assert.ok(v);
  assert.equal(appended.length, 1);
  const el = appended[0] as El;
  assert.equal(el.tag, "div");
  assert.equal(el.className, "theme-veil");
  assert.equal(el.attrs["aria-hidden"], "true");
  assert.equal(el.style.background, "#123456");
  assert.equal(el.style.animationDuration, "230ms");
  v.remove();
  assert.equal(removed, 1);
  // sin --bg legible no hay velo (el cambio es inmediato)
  bg = "";
  assert.equal(themeVeil(230, doc), undefined);
  // sin documento o sin body, tampoco
  assert.equal(themeVeil(230, undefined), undefined);
  assert.equal(themeVeil(230, { ...doc, body: null } as unknown as Document), undefined);
}

// matchMedia stub
{
  const g = globalThis as Record<string, unknown>;
  const had = Object.prototype.hasOwnProperty.call(g, "matchMedia");
  const prev = g.matchMedia;
  try {
    g.matchMedia = () => ({ matches: true });
    assert.equal(prefersReducedMotion(), true);
    g.matchMedia = () => ({ matches: false });
    assert.equal(prefersReducedMotion(), false);
    g.matchMedia = () => { throw new Error("nope"); };
    assert.equal(prefersReducedMotion(), false);
  } finally {
    if (had) g.matchMedia = prev; else delete g.matchMedia;
  }
  assert.equal(prefersReducedMotion(), false);
}

console.log("motion.test ok");
