// Pruebas de la lógica de las luces: pnpm test:ui
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  awayEdits, canShow, changes, copyLook, describe, deviceLabels, edits, fitLook, LABEL_H, ledOf, mergeStates, OFF, placeLights,
  RAINBOW, reapply, type Rect, sameLook, SWATCHES, tileInfo, toggled, withEdits, withLook,
} from "./lights.ts";
import { contrast } from "./themes.ts";
import type { Light, Look, State } from "./types.ts";

const state: State = JSON.parse(readFileSync(new URL("./state.fixture.json", import.meta.url), "utf8"));
const light = (id: string, from: Light[] = state.lights): Light => {
  const l = from.find((x) => x.id === id);
  assert.ok(l, `el fixture tiene ${id}`);
  return l;
};
const JRGB1 = "msi:7E2700000000/jrgb1"; // Respiración, #ff6000, 80 %
const OCULTA = "msi:7E2700000000/jrgb2";
const VENT = "msi:7E2700000000/jargb1"; // Onda arcoíris, 60 LED de 200
const JARGB2 = "msi:7E2700000000/jargb2"; // apagada; lastOn, Respiración verde
const RAM1 = "ram/71"; // Fijo, azul, 50 %
const RAM2 = "ram/73"; // apagada
/** La lista con el aspecto de una luz cambiado, como lo hace la interfaz. */
const edit = (ls: Light[], id: string, patch: Partial<Look>) =>
  ls.map((l) => (l.id === id ? withLook(l, fitLook(l, patch)) : l));

let n = 0;
const t = (name: string, fn: () => void) => {
  try { fn(); n++; console.log("ok  ", name); }
  catch (e) { process.exitCode = 1; console.log("FAIL", name, "\n", (e as Error).message); }
};

t("el fixture cumple State", () => {
  const look = (l: Look) => {
    assert.deepEqual(Object.keys(l).sort(), ["brightness", "color", "effect", "length", "speed"]);
    assert.match(l.color, /^#[0-9a-f]{6}$/);
    for (const v of [l.brightness, l.speed, l.length]) assert.ok(Number.isInteger(v) && v >= 0 && v <= 255);
  };
  assert.deepEqual(Object.keys(state).sort(), ["lights", "notices", "ram", "ramReading", "searchFailed", "unreachable", "unsupported"]);
  assert.ok(["none", "driverMissing", "unread", "reading", "empty", "ready"].includes(state.ram));
  assert.ok(Array.isArray(state.notices));
  assert.ok(Array.isArray(state.unreachable));
  assert.equal(typeof state.searchFailed, "boolean");
  assert.equal(typeof state.ramReading, "boolean");
  assert.equal(new Set(state.lights.map((l) => l.id)).size, state.lights.length);
  for (const l of state.lights) {
    assert.deepEqual(Object.keys(l).sort(), [
      "brightnessStep", "device", "deviceId", "effects", "hidden", "id", "kind", "lastOn", "look",
      "maxLength", "name", "port", "remembered", "speedStep", "unsaved",
    ]);
    assert.ok(["board", "ram"].includes(l.kind));
    for (const e of l.effects) assert.deepEqual(Object.keys(e).sort(), ["brightness", "color", "id", "name", "speed"]);
    assert.ok(!l.effects.some((e) => e.id === OFF), "effects no trae el apagado");
    look(l.look);
    look(l.lastOn);
    assert.ok(l.effects.some((e) => e.id === l.lastOn.effect), "lastOn siempre es un efecto de la luz");
  }
});

/* ---------------------------------------------------------------- fitLook */
t("fitLook: el color va a plena intensidad y el negro pasa a blanco", () => {
  const color = (c: string) => fitLook(light(JRGB1), { color: c }).color;
  assert.equal(color("#804020"), "#ff8040");
  assert.equal(color("#000000"), "#ffffff");
  assert.equal(color("#FF6000"), "#ff6000");
  assert.equal(color("#010101"), "#ffffff");
  assert.equal(color("#030201"), "#ffaa55");
});
t("fitLook: brillo y velocidad van al paso de la luz", () => {
  const b = (v: number) => fitLook(light(JRGB1), { brightness: v }).brightness;
  assert.deepEqual([0, 4, 14, 15, 99, 100, 255].map(b), [10, 10, 10, 20, 100, 100, 100]);
  const s = (v: number, id: string) => fitLook(light(id), { effect: "breathing", speed: v }).speed;
  assert.deepEqual([12, 13, 24, 25, 88, 200].map((v) => s(v, RAM1)), [0, 25, 25, 25, 100, 100]);
  assert.deepEqual([24, 25, 74, 75].map((v) => s(v, JRGB1)), [0, 50, 50, 100]);
});
t("fitLook: un paso que no divide a 100 no pasa del último múltiplo", () => {
  const l = { ...light(JRGB1), brightnessStep: 30, speedStep: 30 };
  assert.equal(fitLook(l, { brightness: 100 }).brightness, 90);
  assert.equal(fitLook(l, { speed: 100 }).speed, 90);
});
t("fitLook: número de LED, de 1 a maxLength; 0 si la luz no lo tiene", () => {
  assert.equal(fitLook(light(VENT), { length: 0 }).length, 1);
  assert.equal(fitLook(light(VENT), { length: 250 }).length, 200);
  assert.equal(fitLook(light(JRGB1), { length: 30 }).length, 0);
});
t("fitLook: cambiar de efecto conserva color, brillo y velocidad, también los que no usa", () => {
  const breathing = light(JRGB1);
  const fijo = fitLook(breathing, { effect: "static" });
  assert.deepEqual(fijo, { ...breathing.look, effect: "static" });
  const fabrica = withLook(breathing, fitLook(breathing, { effect: "factory", color: "#00ff00", brightness: 10 }));
  assert.deepEqual(fabrica.look, { ...breathing.look, effect: "factory" }, "lo que no admite se queda como estaba");
  assert.deepEqual(fitLook(fabrica, { effect: "breathing" }), breathing.look);
});
t("fitLook: apagar solo cambia el efecto", () => {
  assert.deepEqual(fitLook(light(VENT), { effect: OFF, brightness: 10, color: "#00ff00" }), { ...light(VENT).look, effect: OFF });
});

/* --------------------------------------------------------------- sameLook */
t("sameLook: solo cuenta lo que usa el efecto", () => {
  const { effects, look } = light(VENT); // Onda arcoíris: sin color
  assert.ok(sameLook(look, { ...look, color: "#00ff00" }, effects), "ignora el color en un arcoíris");
  assert.ok(!sameLook(look, { ...look, brightness: 50 }, effects));
  assert.ok(!sameLook(look, { ...look, speed: 0 }, effects));
  assert.ok(!sameLook(look, { ...look, length: 10 }, effects));
  const fijo = { ...look, effect: "static" };
  assert.ok(sameLook(fijo, { ...fijo, speed: 0 }, effects), "Fijo no usa la velocidad");
  assert.ok(!sameLook(fijo, { ...fijo, color: "#00ff00" }, effects));
  assert.ok(!sameLook(look, fijo, effects));
});
t("sameLook: dos apagadas son iguales y un efecto desconocido se compara por su nombre", () => {
  const { effects, look } = light(JRGB1);
  assert.ok(sameLook({ ...look, effect: OFF }, { effect: OFF, color: "#000000", brightness: 1, speed: 0, length: 9 }, effects));
  assert.ok(!sameLook({ ...look, effect: OFF }, look, effects));
  assert.ok(sameLook({ ...look, effect: "raro" }, { ...look, effect: "raro", brightness: 10 }, effects));
});

/* -------------------------------------------------- toggled, withLook, describe */
t("toggled: apagada ↔ lo último encendido", () => {
  assert.deepEqual(toggled(light(JARGB2)), light(JARGB2).lastOn);
  assert.deepEqual(toggled(light(JRGB1)), { ...light(JRGB1).look, effect: OFF });
});
t("withLook: apagar y encender en el borrador vuelve a lo que se acababa de editar", () => {
  const [rojo] = edit([light(JRGB1)], JRGB1, { color: "#ff0000" });
  const apagada = withLook(rojo, toggled(rojo));
  assert.equal(apagada.look.effect, OFF);
  assert.deepEqual(apagada.lastOn, rojo.look);
  assert.deepEqual(withLook(apagada, toggled(apagada)).look, rojo.look);
});
t("describe", () => {
  assert.equal(describe(light(JRGB1)), "Respiración");
  assert.equal(describe(light(RAM1)), "Fijo");
  assert.equal(describe(light(JARGB2)), "Apagada");
  assert.equal(describe({ ...light(JRGB1), look: { ...light(JRGB1).look, effect: "raro" } }), "Otro efecto");
});

/* ---------------------------------------------------------------- changes */
t("changes: solo las luces que de verdad cambian, con el aspecto entero", () => {
  assert.deepEqual(changes(state.lights, state.lights), []);
  const d = edit(edit(state.lights, JRGB1, { brightness: 30 }), RAM1, { effect: OFF });
  assert.deepEqual(changes(d, state.lights), [
    { id: JRGB1, look: { ...light(JRGB1).look, brightness: 30 } },
    { id: RAM1, look: { ...light(RAM1).look, effect: OFF } },
  ]);
  assert.deepEqual(changes(edit(d, JRGB1, { brightness: 80 }), state.lights).map((c) => c.id), [RAM1], "volver atrás no es un cambio");
});

t("una luz sin guardar no es un cambio pendiente, y se puede volver a aplicar", () => {
  const failed = state.lights.map((l) => (l.id === VENT ? { ...l, unsaved: true } : l));
  const draft = edit(failed, JRGB1, { brightness: 30 });
  assert.deepEqual(changes(draft, failed).map((c) => c.id), [JRGB1]);
  assert.deepEqual(reapply(light(VENT, draft)), { id: VENT, look: light(VENT).look });
  assert.equal(tileInfo(light(VENT, draft)), "Sin guardar");
  assert.equal(tileInfo(light(JRGB1, draft)), "Respiración");
  // Descartar lo demás no la toca, y sigue marcada.
  assert.deepEqual(withEdits(failed, []), failed);
});

/* ------------------------------------------------ mergeStates, edits, withEdits */
t("mergeStates: se desconecta la placa con la RAM a medio editar", () => {
  const draft = edit(edit(state.lights, RAM1, { color: "#ff0000" }), JRGB1, { brightness: 10 });
  const next = state.lights.filter((l) => l.kind === "ram").map((l) => ({ ...l }));
  const m = mergeStates(draft, state.lights, next);
  assert.deepEqual(m.map((l) => l.id), [RAM1, RAM2]);
  assert.equal(light(RAM1, m).look.color, "#ff0000");
  assert.equal(light(RAM1, m).lastOn.color, "#ff0000");
  assert.deepEqual(changes(m, next).map((c) => c.id), [RAM1]);
});
t("mergeStates: lo no editado toma lo nuevo y lo editado conserva nombre y ocultas nuevos", () => {
  const draft = edit(state.lights, JRGB1, { brightness: 10 });
  const next = edit(state.lights, VENT, { brightness: 90 }).map((l) => (l.id === JRGB1 ? { ...l, name: "Torre", hidden: true } : l));
  const nueva = { ...light(RAM1), id: "ram/75" };
  const m = mergeStates(draft, state.lights, [...next, nueva]);
  assert.equal(light(VENT, m).look.brightness, 90);
  assert.equal(light(JRGB1, m).look.brightness, 10);
  assert.equal(light(JRGB1, m).name, "Torre");
  assert.equal(light(JRGB1, m).hidden, true);
  assert.deepEqual(light("ram/75", m), nueva, "las nuevas entran como vienen");
});
t("mergeStates: tras aplicar con un error solo sobrevive lo de ese aparato", () => {
  const draft = edit(edit(state.lights, JRGB1, { color: "#00ff00" }), RAM1, { color: "#ff0000" });
  const next = edit(state.lights, JRGB1, { color: "#00ff00" });
  const m = mergeStates(draft, state.lights, next, (l) => l.device === "Memoria RAM");
  assert.deepEqual(changes(m, next), [{ id: RAM1, look: { ...light(RAM1).look, color: "#ff0000" } }]);
  const nada = mergeStates(draft, state.lights, state.lights, () => false);
  assert.deepEqual(nada, state.lights);
});
t("lo editado en una luz que desaparece vuelve con ella", () => {
  const draft = edit(edit(state.lights, RAM1, { color: "#ff0000" }), JRGB1, { brightness: 10 });
  const gone = state.lights.filter((l) => l.kind === "ram");
  const away = awayEdits(draft, state.lights, gone);
  assert.deepEqual(away.map((e) => e.id), [JRGB1]);
  const without = mergeStates(draft, state.lights, gone);
  // Sigue sin estar: no se pierde.
  assert.deepEqual(awayEdits(without, gone, gone, undefined, away), away);
  const back = mergeStates(without, gone, state.lights, undefined, away);
  assert.deepEqual(changes(back, state.lights).map((c) => c.id), [JRGB1, RAM1]);
  assert.equal(light(JRGB1, back).look.brightness, 10);
  assert.deepEqual(awayEdits(without, gone, state.lights, undefined, away), [], "ya está en el borrador");
});
t("lo mandado en una luz que desaparece solo se guarda si no se ha hecho", () => {
  const draft = edit(state.lights, JRGB1, { brightness: 10 });
  const gone = state.lights.filter((l) => l.kind === "ram");
  assert.deepEqual(awayEdits(draft, state.lights, gone, (l) => l.kind === "ram"), []);
  assert.equal(awayEdits(draft, state.lights, gone, (l) => l.id === JRGB1).length, 1);
});
t("canShow: apagada o con un efecto suyo", () => {
  const { look } = light(JRGB1);
  assert.ok(canShow(light(JRGB1), look));
  assert.ok(canShow(light(JRGB1), { ...look, effect: OFF }));
  assert.ok(!canShow(light(JRGB1), { ...look, effect: "fx-30" }));
});
t("mergeStates: lo que no cambia conserva su objeto, para no repintarlo", () => {
  const next: Light[] = JSON.parse(JSON.stringify(edit(state.lights, VENT, { brightness: 90 })));
  const m = mergeStates(state.lights, state.lights, next);
  assert.equal(light(JRGB1, m), light(JRGB1));
  assert.notEqual(light(VENT, m), light(VENT));
  const igual: Light[] = JSON.parse(JSON.stringify(state.lights));
  assert.equal(mergeStates(state.lights, state.lights, igual), state.lights, "ni la lista, si no cambia nada");
});
t("edits y withEdits: deshacer no arrastra lo que ha cambiado fuera", () => {
  const antes = edits(edit(state.lights, JRGB1, { brightness: 10 }), state.lights);
  assert.deepEqual(antes.map((e) => e.id), [JRGB1]);
  // Entretanto otro programa cambia los ventiladores y desaparece la RAM.
  const ahora = edit(state.lights, VENT, { brightness: 70 }).filter((l) => l.kind !== "ram");
  const r = withEdits(ahora, antes);
  assert.equal(light(JRGB1, r).look.brightness, 10);
  assert.equal(light(VENT, r).look.brightness, 70);
  assert.equal(r.length, ahora.length);
  assert.equal(withEdits(ahora, []), ahora);
});
t("edits: recuerda lo editado en una luz que se ha vuelto a apagar", () => {
  const [on] = edit([light(JARGB2)], JARGB2, { effect: "static", color: "#ff0000" });
  const off = withLook(on, toggled(on));
  assert.deepEqual(changes([off], [light(JARGB2)]), []);
  assert.equal(mergeStates([off], [light(JARGB2)], [{ ...light(JARGB2) }])[0].lastOn.color, "#ff0000");
});

/* --------------------------------------------------------------- copyLook */
t("copyLook: el mismo efecto, sin el número de LED", () => {
  assert.deepEqual(copyLook(light(JRGB1), light(RAM1)), {
    effect: "breathing", color: "#ff6000", brightness: 80, speed: 50, length: 0,
  });
  const vent = copyLook(light(JRGB1), light(VENT));
  assert.equal(vent?.effect, "breathing");
  assert.equal(vent?.length, 60, "conserva su número de LED");
  assert.equal(copyLook(light(RAM1), light(JARGB2))?.effect, "static", "también enciende las apagadas");
});
t("copyLook: solo pasa lo que usa el efecto", () => {
  const ciclo = { ...light(RAM1), look: { ...light(RAM1).look, effect: "spectrum", speed: 25 } }; // sin color ni brillo
  assert.deepEqual(copyLook(ciclo, light(RAM2)), { ...light(RAM2).look, effect: "spectrum", speed: 25 });
});
t("copyLook: null si no tiene ese efecto o el origen está apagado", () => {
  assert.equal(copyLook(light(VENT), light(RAM1)), null);
  assert.equal(copyLook(light(RAM2), light(JRGB1)), null);
});

/* ------------------------------------------------------------ placeLights */
const clone = (i: number, deviceId: string): Light => ({ ...light(JRGB1), id: `l${i}`, deviceId });
/** Repartos de n luces entre aparatos: todas en uno, una en cada uno y de tres en tres. */
const splits: [string, (i: number) => string][] = [
  ["un aparato", () => "a"],
  ["uno por luz", (i) => `d${i}`],
  ["de tres en tres", (i) => `g${Math.floor(i / 3)}`],
];
const overlap = (a: Rect, b: Rect) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
for (const [w, h] of [[375, 300], [640, 500], [860, 700]]) {
  t(`placeLights: de 1 a 12 luces en ${w}×${h}, dentro y sin pisarse`, () => {
    for (const [how, dev] of splits) {
      for (let count = 1; count <= 12; count++) {
        const ls = Array.from({ length: count }, (_, i) => clone(i, dev(i)));
        const places = placeLights(ls, w, h);
        const msg = `${count} luces, ${how}`;
        assert.equal(places.size, count, msg);
        const all = ls.map((l) => places.get(l.id)!);
        for (const [i, r] of all.entries()) {
          assert.ok(r.w > 0 && r.h > 0 && r.w === all[0].w && r.h === all[0].h, `${msg}: todas del mismo tamaño`);
          assert.ok(r.x >= 0 && r.y >= 0 && r.x + r.w <= w && r.y + r.h <= h, `${msg}: ${JSON.stringify(r)} se sale`);
          for (const o of all.slice(i + 1)) assert.ok(!overlap(r, o), `${msg}: ${JSON.stringify([r, o])}`);
        }
        const labels = deviceLabels(ls, places).map((g) => ({ x: g.x, y: g.y, w: g.w, h: LABEL_H }));
        assert.equal(labels.length, new Set(ls.map((l) => l.deviceId)).size, msg);
        for (const [i, g] of labels.entries()) {
          assert.ok(g.y >= 0, `${msg}: etiqueta fuera`);
          for (const r of all) assert.ok(!overlap(g, r), `${msg}: una etiqueta pisa una luz`);
          for (const o of labels.slice(i + 1)) assert.ok(!overlap(g, o), `${msg}: etiquetas que se pisan`);
        }
      }
    }
  });
}
t("placeLights: al menos 120×80 si caben; si no, encogen por igual", () => {
  const size = (count: number, w: number, h: number) => {
    const r = placeLights(Array.from({ length: count }, (_, i) => clone(i, "a")), w, h).get("l0")!;
    return [r.w, r.h];
  };
  for (const [count, w, h] of [[1, 375, 300], [2, 375, 300], [12, 640, 500], [12, 860, 700]]) {
    const [tw, th] = size(count, w, h);
    assert.ok(tw >= 120 && th >= 80, `${count} en ${w}×${h}: ${tw}×${th}`);
  }
  const [tw, th] = size(12, 375, 300);
  assert.ok(tw < 120 && Math.abs(tw / th - 1.5) < 0.05, `${tw}×${th} conserva la proporción`);
});
t("placeLights: juntas por aparato aunque la lista venga mezclada", () => {
  const ls = [clone(0, "a"), clone(1, "b"), clone(2, "a")];
  const p = placeLights(ls, 860, 700);
  const [a, b, c] = ls.map((l) => p.get(l.id)!);
  assert.equal(a.y, c.y);
  assert.ok(c.x > a.x && (b.x > c.x || b.y > c.y));
  assert.deepEqual(deviceLabels(ls, p).map((g) => g.deviceId), ["a", "b"]);
});
t("placeLights: sin luces o sin medida no falla", () => {
  assert.equal(placeLights([], 800, 500).size, 0);
  for (const r of placeLights([clone(0, "a"), clone(1, "b")], 0, 0).values()) {
    assert.ok(Object.values(r).every(Number.isFinite));
  }
});

/* ------------------------------------------------------- Color de la tarjeta */
t("ledOf: el texto se lee sobre cualquier color (4,5:1)", () => {
  const on = (color: string) => ledOf({ ...light(JRGB1), look: { ...light(JRGB1).look, color } })!;
  for (const c of [...SWATCHES.map((s) => s.color), "#0000ff", "#ffff00", "#ffffff", "#ff0000", "#ff00aa", "#767676", "#7f7f00"]) {
    const led = on(c);
    assert.equal(led.color, c);
    assert.ok(contrast(led.ink, c) >= 4.5, `${led.ink} sobre ${c}: ${contrast(led.ink, c).toFixed(2)}`);
  }
  assert.equal(on("#ff6000").level, 0.8);
});
t("ledOf: apagada, null; sin color, un arcoíris en el que se lee el texto", () => {
  assert.equal(ledOf(light(JARGB2)), null);
  const led = ledOf(light(VENT))!;
  assert.ok(led.rainbow);
  const rgb = (c: string) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
  for (let i = 1; i < RAINBOW.length; i++) {
    const [a, b] = [rgb(RAINBOW[i - 1]), rgb(RAINBOW[i])];
    for (let k = 0; k <= 20; k++) {
      const c = "#" + a.map((v, j) => Math.round(v + ((b[j] - v) * k) / 20).toString(16).padStart(2, "0")).join("");
      assert.ok(contrast(led.ink, c) >= 4.5, `${led.ink} sobre ${c}: ${contrast(led.ink, c).toFixed(2)}`);
    }
  }
  const fabrica = ledOf({ ...light(JRGB1), look: { ...light(JRGB1).look, effect: "factory", brightness: 10 } })!;
  assert.equal(fabrica.level, 1, "sin brillo propio, resplandor entero");
});
t("las muestras son 8, distintas y a plena intensidad", () => {
  assert.equal(SWATCHES.length, 8);
  for (const s of SWATCHES) assert.equal(fitLook(light(JRGB1), { color: s.color }).color, s.color);
  assert.equal(new Set(SWATCHES.map((s) => s.color)).size, 8);
});
assert.ok(light(OCULTA).hidden);

console.log(`${n} pruebas ok`);
