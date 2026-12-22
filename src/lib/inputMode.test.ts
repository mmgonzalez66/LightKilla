// Pruebas de la modalidad de entrada (teclado o puntero): pnpm test:ui
import assert from "node:assert/strict";
import { KBD_NAV, KBD_SETTLE_MS, isModifierKey, keyboardDriven, trackInputMode } from "./inputMode.ts";

// Raíz y destino de eventos falsos.
const makeEnv = () => {
  const classes = new Set<string>();
  const root = {
    classList: {
      add: (c: string) => { classes.add(c); },
      remove: (c: string) => { classes.delete(c); },
      contains: (c: string) => classes.has(c),
    },
  };
  const listeners = new Map<string, { fn: (e: { key?: string }) => void; capture: unknown }>();
  const target = {
    addEventListener: (type: string, fn: (e: { key?: string }) => void, capture: unknown) => { listeners.set(type, { fn, capture }); },
    removeEventListener: (type: string, fn: unknown) => { if (listeners.get(type)?.fn === fn) listeners.delete(type); },
  };
  const emit = (type: string, e: { key?: string } = {}) => listeners.get(type)?.fn(e);
  // Reloj y temporizadores falsos: `t` avanza a mano y `run` dispara lo que ha vencido.
  let t = 0;
  const timers: { fn: () => void; at: number }[] = [];
  const clock = {
    now: () => t,
    schedule: (fn: () => void, ms: number) => {
      const h = { fn, at: t + ms };
      timers.push(h);
      return h;
    },
    cancel: (h: unknown) => {
      const i = timers.indexOf(h as (typeof timers)[number]);
      if (i >= 0) timers.splice(i, 1);
    },
  };
  const advance = (ms: number) => {
    t += ms;
    for (const h of [...timers]) if (h.at <= t) { timers.splice(timers.indexOf(h), 1); h.fn(); }
  };
  return { classes, root, target, listeners, emit, clock, advance };
};

assert.equal(KBD_NAV, "kbd-nav");

// teclas modificadoras solas: no cuentan como navegar con el teclado
for (const k of ["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock"]) assert.ok(isModifierKey(k), k);
for (const k of ["Tab", "Enter", " ", "ArrowDown", "a", "Escape", "F1"]) assert.ok(!isModifierKey(k), k);

// una tecla marca la raíz; el puntero la desmarca
{
  const e = makeEnv();
  trackInputMode(e.target, e.root, e.clock);
  assert.equal(keyboardDriven(e.root), false);
  e.emit("keydown", { key: "Tab" });
  assert.ok(e.classes.has(KBD_NAV));
  assert.equal(keyboardDriven(e.root), true);
  e.advance(KBD_SETTLE_MS);
  e.emit("pointerdown");
  assert.ok(!e.classes.has(KBD_NAV));
  assert.equal(keyboardDriven(e.root), false);
}

// pulsar solo un modificador (Ctrl para no enganchar, Mayús+clic) no cambia la modalidad
{
  const e = makeEnv();
  trackInputMode(e.target, e.root);
  e.emit("keydown", { key: "Control" });
  e.emit("keydown", { key: "Shift" });
  assert.ok(!e.classes.has(KBD_NAV));
  e.emit("keydown", { key: "ArrowRight" });
  e.emit("keydown", { key: "Shift" });
  assert.ok(e.classes.has(KBD_NAV), "un modificador no debe quitar la marca");
}

// un clic justo después de una tecla no quita la marca en el acto: la coreografía anulada
// (duración 0) reviviría a medias al recuperar su duración. Se quita cuando ya habría
// terminado (KBD_SETTLE_MS desde la última tecla); otra tecla antes la mantiene.
{
  const e = makeEnv();
  trackInputMode(e.target, e.root, e.clock);
  e.emit("keydown", { key: "Enter" });
  e.advance(60);
  e.emit("pointerdown");
  assert.ok(e.classes.has(KBD_NAV), "a los 60 ms de la tecla sigue en modo teclado");
  e.advance(KBD_SETTLE_MS - 61);
  assert.ok(e.classes.has(KBD_NAV), "aún no ha vencido");
  e.advance(1);
  assert.ok(!e.classes.has(KBD_NAV), "vencido el plazo, modo puntero");

  e.emit("keydown", { key: "Tab" });
  e.advance(100);
  e.emit("pointerdown");
  e.advance(50);
  e.emit("keydown", { key: "a" });
  e.advance(KBD_SETTLE_MS);
  assert.ok(e.classes.has(KBD_NAV), "una tecla después del clic cancela la retirada pendiente");
  e.emit("pointerdown");
  assert.ok(!e.classes.has(KBD_NAV), "pasado el plazo, el puntero la quita en el acto");
}

// escucha en captura, para marcar antes de que React atienda el evento
{
  const e = makeEnv();
  trackInputMode(e.target, e.root);
  assert.equal(e.listeners.get("keydown")?.capture, true);
  assert.equal(e.listeners.get("pointerdown")?.capture, true);
}

// la función devuelta deja de escuchar
{
  const e = makeEnv();
  const stop = trackInputMode(e.target, e.root);
  stop();
  assert.equal(e.listeners.size, 0);
  e.emit("keydown", { key: "Tab" });
  assert.ok(!e.classes.has(KBD_NAV));
}

// sin DOM (node): keyboardDriven es falso y trackInputMode no hace nada
assert.equal(keyboardDriven(), false);
assert.doesNotThrow(() => trackInputMode()());

console.log("inputMode.test ok");
