// Pruebas de lo que se dice y lo que queda en el borrador tras una orden: pnpm test:ui
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { changes, fitLook, isOff, mergeStates, OFF, withLook } from "./lights.ts";
import { emptyText, lightsNext, type Order, outcome, rereadText, stuckText, survives, wayBack, withLooks } from "./orders.ts";
import type { ApplyResult, Change, DeviceError, Light, Look, State } from "./types.ts";

const fixture: State = JSON.parse(readFileSync(new URL("./state.fixture.json", import.meta.url), "utf8"));
// Con la RAM ya leída: lo que solo se recuerda tiene su propia prueba.
const state: State = { ...fixture, lights: fixture.lights.map((l) => ({ ...l, remembered: false })) };
const JRGB1 = "msi:7E2700000000/jrgb1"; // encendida
const VENT = "msi:7E2700000000/jargb1"; // encendida
const JARGB2 = "msi:7E2700000000/jargb2"; // apagada
const RAM1 = "ram/71"; // encendida
const RAM2 = "ram/73"; // apagada
const RAM: DeviceError = { device: "Memoria RAM", message: "El servicio está ocupado." };

const FINE = { ramReading: false, unreachable: [], searchFailed: false, unsupported: [], notices: [] };

const get = (ls: Light[], id: string) => ls.find((l) => l.id === id)!;
const edit = (ls: Light[], id: string, patch: Partial<Look>) =>
  ls.map((l) => (l.id === id ? withLook(l, fitLook(l, patch)) : l));
const noRam = state.lights.filter((l) => l.kind !== "ram");
const allOff = (ls: Light[]): Change[] => ls.map((l) => ({ id: l.id, look: { ...l.look, effect: OFF } }));
const allOn = (ls: Light[]): Change[] => ls.filter((l) => !l.hidden && isOff(l)).map((l) => ({ id: l.id, look: l.lastOn }));

/** Lo que haría la app: el motor cambia lo mandado salvo los aparatos con error. */
function run(kind: Order, before: Light[], draft: Light[], sent: Change[], errors: DeviceError[] = [], ram: State["ram"] = "ready") {
  const bad = new Set(errors.map((e) => e.device));
  const lights = withLooks(before, sent.filter((c) => !bad.has(get(before, c.id).device)));
  const r: ApplyResult = { state: { lights, ram, ...FINE }, errors };
  const after = mergeStates(withLooks(draft, sent), before, lights, survives(kind, sent, errors));
  return { after, lights, ...outcome(kind, sent, before, r, after) };
}

let n = 0;
const t = (name: string, fn: () => void) => {
  try { fn(); n++; console.log("ok  ", name); }
  catch (e) { process.exitCode = 1; console.log("FAIL", name, "\n", (e as Error).message); }
};

t("el botón apaga si se ve alguna encendida, y solo enciende si todas las visibles están apagadas", () => {
  const dark = withLooks(state.lights, allOff(state.lights));
  const hide = (ls: Light[], ...ids: string[]) => ls.map((l) => (ids.includes(l.id) ? { ...l, hidden: true } : l));
  assert.equal(lightsNext(state.lights), "off", "unas sí y otras no");
  assert.equal(lightsNext(dark), "on");
  for (const { id } of dark) {
    const one = withLooks(dark, [{ id, look: get(dark, id).lastOn }]);
    assert.equal(lightsNext(one.map((l) => ({ ...l, hidden: false }))), "off", `solo ${id}`);
    assert.equal(lightsNext(hide(one, id)), "on", `solo ${id}, que está oculta: no se ve`);
  }
  // Encender no enciende las ocultas: si no hay otras, no haría nada.
  assert.equal(lightsNext(hide(dark, JRGB1)), "on");
  assert.equal(lightsNext(hide(dark, ...dark.map((l) => l.id))), "off");
  assert.equal(lightsNext([]), "off");
});
t("con una luz sin guardar el botón sigue apagando, para poder repetirlo", () => {
  const dark = withLooks(state.lights, allOff(state.lights));
  assert.equal(lightsNext(dark.map((l) => (l.id === JRGB1 ? { ...l, unsaved: true } : l))), "off");
});
t("apagar todo y volver a pulsar las enciende como estaban", () => {
  const off = run("off", state.lights, state.lights, allOff(state.lights));
  assert.equal(lightsNext(off.lights), "on");
  const on = run("on", off.lights, off.after, allOn(off.after));
  assert.equal(lightsNext(on.lights), "off");
  for (const l of state.lights.filter((x) => !x.hidden && !isOff(x))) assert.deepEqual(get(on.lights, l.id).look, l.look);
});
t("si la RAM no se ha podido apagar, el botón sigue ofreciendo apagar", () => {
  const r = run("off", state.lights, state.lights, allOff(state.lights), [RAM]);
  assert.equal(lightsNext(r.lights), "off");
});
t("apagar todo: solo dice «todo» si se sabe", () => {
  const off = (ls: Light[], ram?: State["ram"]) => run("off", ls, ls, allOff(ls), [], ram);
  assert.deepEqual([off(state.lights).text, off(state.lights).undo], ["Todo apagado y guardado", true]);
  assert.equal(off(noRam, "none").text, "Todo apagado y guardado");
  assert.equal(off(noRam, "empty").text, "Todo apagado y guardado");
  assert.equal(off(noRam, "unread").text, "Apagadas y guardadas las luces encontradas. Las de la RAM aún no se conocen");
  assert.equal(off(noRam, "reading").text, "Apagadas y guardadas las luces encontradas. Las de la RAM aún se están buscando");
  assert.equal(off(noRam, "driverMissing").text, "Apagadas y guardadas las luces encontradas. Las de la RAM no: falta PawnIO");
});
t("con algo que no se puede configurar no dice «todo»", () => {
  const more = { ...state, ...FINE, unsupported: ["Memoria RAM: LightKilla solo puede configurarla en placas AMD."] };
  for (const [kind, list] of [["off", allOff(noRam)], ["on", allOn(noRam)]] as const) {
    const lights = withLooks(noRam, list);
    const { text } = outcome(kind, list, noRam, { state: { ...more, lights, ram: "none" }, errors: [] }, lights);
    assert.equal(text, kind === "off" ? "Apagadas y guardadas las luces encontradas" : "Encendidas y guardadas las luces que estaban apagadas");
  }
});
t("encender todo: solo dice «todo» si se sabe", () => {
  const on = (ls: Light[], ram?: State["ram"]) => run("on", ls, ls, allOn(ls), [], ram);
  assert.deepEqual([on(state.lights).text, on(state.lights).undo], ["Todo encendido y guardado", true]);
  assert.equal(on(noRam, "unread").text, "Encendidas y guardadas las luces que estaban apagadas. Las de la RAM aún no se conocen");
  assert.equal(on(noRam, "reading").text, "Encendidas y guardadas las luces que estaban apagadas. Las de la RAM aún se están buscando");
  assert.equal(on(noRam, "driverMissing").text, "Encendidas y guardadas las luces que estaban apagadas. Las de la RAM no: falta PawnIO");
});
t("encender todo con otra luz a medio editar: la conserva y no dice «todo»", () => {
  const draft = edit(state.lights, JRGB1, { brightness: 20 });
  const r = run("on", state.lights, draft, allOn(draft));
  assert.equal(r.text, "Encendidas y guardadas las luces que estaban apagadas. Quedan otros cambios sin aplicar");
  assert.deepEqual(changes(r.after, r.lights).map((c) => c.id), [JRGB1]);
  const both = run("on", noRam, edit(noRam, JRGB1, { brightness: 20 }), allOn(noRam), [], "unread");
  assert.match(both.text!, /RAM aún no se conocen\. Quedan otros cambios sin aplicar$/);
});
t("si aparece otra luz mientras tanto, tampoco dice «todo»", () => {
  const sent = allOff(noRam);
  const lights = withLooks(state.lights, sent);
  const { text } = outcome("off", sent, noRam, { state: { ...state, lights }, errors: [] }, lights);
  assert.equal(text, "Apagadas y guardadas las luces encontradas");
});
t("apagar todo con la RAM rechazada: su tarjeta enseña lo del motor y se puede deshacer el resto", () => {
  const r = run("off", state.lights, state.lights, allOff(state.lights), [RAM]);
  assert.ok(!isOff(get(r.after, RAM1)), "la RAM sigue encendida");
  assert.ok(isOff(get(r.after, JRGB1)));
  assert.deepEqual(changes(r.after, r.lights), [], "sin cambios pendientes");
  assert.deepEqual([r.text, r.undo], ["Apagadas las demás luces", true]);
});
t("encender todo con la RAM rechazada, y otra luz a medio editar", () => {
  const draft = edit(state.lights, JRGB1, { brightness: 20 });
  const r = run("on", state.lights, draft, allOn(draft), [RAM]);
  assert.ok(isOff(get(r.after, RAM2)));
  assert.ok(!isOff(get(r.after, JARGB2)));
  assert.equal(get(r.after, JRGB1).look.brightness, 20);
  assert.deepEqual([r.text, r.undo], ["Encendidas las demás luces. Quedan otros cambios sin aplicar", true]);
});
t("falla y no ha cambiado nada: solo el error", () => {
  const before = withLooks(state.lights, allOff(noRam));
  const r = run("off", before, before, allOff(before), [RAM]);
  assert.deepEqual([r.text, r.undo], [null, false]);
  // Al encender, igual: sin aviso, la app repone lo que se estaba editando.
  const ram = state.lights.filter((l) => l.id === RAM2);
  const on = run("on", ram, ram, allOn(ram), [RAM]);
  assert.deepEqual([on.text, on.undo], [null, false]);
});
t("el aparato que falla ha cambiado a medias: se dice y se puede deshacer", () => {
  const board = state.lights.filter((l) => l.kind === "board");
  const sent = allOff(board);
  const lights = withLooks(board, sent.filter((c) => c.id === JRGB1));
  const errors = [{ device: board[0].device, message: "x" }];
  const { text, undo } = outcome("off", sent, board, { state: { lights, ram: "none", ...FINE }, errors }, lights);
  assert.deepEqual([text, undo], ["Algunas luces sí han cambiado", true]);
});
t("con una luz sin guardar no se dice «todo»", () => {
  const lights = edit(state.lights, JRGB1, { brightness: 20 }).map((l) => (l.id === JRGB1 ? { ...l, unsaved: true } : l));
  const on = run("on", lights, lights, allOn(lights));
  assert.equal(on.text, "Encendidas y guardadas las luces que estaban apagadas. Quedan luces sin guardar");
  const one = [{ id: JRGB1, look: get(lights, JRGB1).look }];
  const saved = lights.map((l) => ({ ...l, unsaved: false }));
  const r: ApplyResult = { state: { ...state, lights: saved }, errors: [] };
  // Volver a aplicarla conserva lo que se estuviera editando en las demás.
  const draft = edit(lights, VENT, { brightness: 20 });
  const after = mergeStates(draft, lights, saved, survives("apply", one, []));
  assert.deepEqual(changes(after, saved).map((c) => c.id), [VENT]);
  assert.equal(outcome("apply", one, lights, r, after).text, "Guardado en los componentes");
});
t("si de la RAM solo se sabe lo último que se leyó, no se dice «todo»", () => {
  const known = state.lights.map((l) => (l.kind === "ram" ? { ...l, remembered: true } : l));
  const said = (kind: Order, sent: Change[], errors: DeviceError[] = []) => {
    const lights = withLooks(known, sent);
    return outcome(kind, sent, known, { state: { ...state, lights }, errors }, lights).text;
  };
  const check = "Las de la RAM, según lo último que se leyó: pulsa F5 para comprobarlas";
  assert.equal(said("off", allOff(known)), `Apagadas y guardadas las luces encontradas. ${check}`);
  assert.equal(said("on", allOn(known)), `Encendidas y guardadas las luces que estaban apagadas. ${check}`);
  assert.equal(said("off", allOff(known), [RAM]), "Apagadas las demás luces", "lo que ya sale como error no se repite");
});
t("con un aparato que no contesta no se dice «todo»: se dice cuál", () => {
  const seen = state.lights.filter((l) => l.kind === "ram");
  const after = (kind: Order, before: Light[], sent: Change[], more: Partial<State>, errors: DeviceError[] = []) => {
    const lights = withLooks(before, sent);
    return outcome(kind, sent, before, { state: { ...state, lights, ...more }, errors }, lights).text;
  };
  const one = { unreachable: ["MSI PRO B650M-P"] };
  assert.equal(after("off", seen, allOff(seen), one), "Apagadas y guardadas las luces encontradas. MSI PRO B650M-P no responde");
  assert.equal(after("on", seen, allOn(seen), one), "Encendidas y guardadas las luces que estaban apagadas. MSI PRO B650M-P no responde");
  assert.match(after("off", seen, allOff(seen), { unreachable: ["A", "B", "C"] })!, /\. A, B y C no responden$/);
  assert.match(after("off", seen, allOff(seen), { searchFailed: true })!, /encontradas\. No se han podido buscar los aparatos USB$/);
  // El que ya sale en los errores no se repite.
  const both = after("off", seen, allOff(seen), one, [{ device: "MSI PRO B650M-P", message: "El aparato no responde." }]);
  assert.equal(both, "Apagadas y guardadas las luces encontradas");
});
t("sin luces: solo dice que no hay ninguna si se ha podido mirar", () => {
  const empty: State = { ...state, lights: [], ram: "none", ...FINE };
  assert.equal(emptyText(empty), "No se ha encontrado ningún componente compatible.");
  assert.equal(emptyText({ ...empty, unreachable: ["MSI PRO B650M-P"] }), "MSI PRO B650M-P no responde.");
  assert.equal(emptyText({ ...empty, searchFailed: true }), "No se han podido buscar los componentes.");
});
t("volver a leer siempre dice algo, y «leídos» solo si se ha podido", () => {
  const said = (lights: Light[], ram: State["ram"], more: Partial<State> = {}) => rereadText({ ...state, ...FINE, lights, ram, ...more });
  assert.equal(said(state.lights, "ready"), "Memoria RAM leída: 2 luces");
  assert.equal(said([...noRam, get(state.lights, RAM1)], "ready"), "Memoria RAM leída: 1 luz");
  assert.equal(said(noRam, "empty"), "No se ha encontrado ninguna luz en la memoria RAM");
  assert.equal(said(noRam, "driverMissing"), "Sigue faltando PawnIO");
  // La placa va primero: lo que le pase no tiene que ver con la RAM ni con PawnIO.
  const ram = state.lights.filter((l) => l.kind === "ram");
  const mute = { unreachable: ["MSI PRO B650M-P"] };
  assert.equal(said(ram, "ready", mute), "MSI PRO B650M-P no responde. Memoria RAM leída: 2 luces");
  assert.equal(said([], "driverMissing", mute), "MSI PRO B650M-P no responde. Sigue faltando PawnIO");
  assert.equal(said([], "empty", mute), "MSI PRO B650M-P no responde. No se ha encontrado ninguna luz en la memoria RAM");
  assert.equal(said(ram, "ready", { searchFailed: true }), "No se han podido buscar los aparatos USB. Memoria RAM leída: 2 luces");
  assert.equal(said([], "driverMissing"), "No se ha encontrado ninguna placa compatible. Sigue faltando PawnIO");
  assert.equal(said(noRam, "none"), "Componentes leídos");
  assert.equal(said([], "none"), "No se ha encontrado ningún componente compatible");
  assert.equal(said(noRam, "none", { unreachable: ["MSI PRO B650M-P"] }), "MSI PRO B650M-P no responde");
  assert.equal(said(noRam, "none", { searchFailed: true }), "No se han podido buscar los componentes");
});
t("deshacer: si falla en parte se vuelve a ofrecer; si no, no", () => {
  const off = withLooks(state.lights, allOff(state.lights));
  const sent = changes(state.lights, off);
  assert.deepEqual(sent.map((c) => c.id).includes(VENT), true);
  const good = run("back", off, off, sent);
  assert.deepEqual([good.text, good.undo], ["Las luces vuelven a estar como antes", false]);
  const part = run("back", off, off, sent, [RAM]);
  assert.deepEqual([part.text, part.undo], ["Las demás luces vuelven a estar como antes", true]);
  assert.ok(isOff(get(part.after, RAM1)));
  const none = run("back", off, off, sent.filter((c) => c.id === RAM1), [RAM]);
  assert.deepEqual([none.text, none.undo], ["Las luces no han vuelto a como estaban", true]);
});
t("deshacer: la luz que tenía un efecto de otro programa se queda fuera, y se dice", () => {
  // Ese efecto solo está entre los de la luz mientras lo lleva puesto.
  const alien = { id: "fx-30", name: "Efecto n.º 30", color: false, brightness: false, speed: false };
  const before = state.lights.map((l) =>
    l.id === JRGB1 ? { ...l, effects: [...l.effects, alien], look: { ...l.look, effect: alien.id } } : l,
  );
  const off = withLooks(state.lights, allOff(state.lights));
  const { sent, stuck } = wayBack(before, off);
  assert.deepEqual(stuck, ["JRGB1"]);
  assert.ok(!sent.some((c) => c.id === JRGB1));
  assert.ok(sent.some((c) => c.id === VENT));
  const lights = withLooks(off, sent);
  const said = (names: string[], errors: DeviceError[] = []) => outcome("back", sent, off, { state: { ...state, lights }, errors }, lights, names);
  const why = "JRGB1 no puede volver a como estaba: tenía un efecto que LightKilla no sabe poner";
  assert.deepEqual(said(stuck), { text: `Las demás luces vuelven a estar como antes. ${why}`, undo: false });
  assert.deepEqual(said(stuck, [RAM]), { text: `Las demás luces vuelven a estar como antes. ${why}`, undo: true });
  assert.match(said(["JRGB1", "RAM 1"]).text!, /\. JRGB1 y RAM 1 no pueden volver a como estaban: tenían un efecto que /);
  // Si era la única, no hay «demás».
  assert.equal(stuckText(stuck), why);
  assert.equal(stuckText([]), null);
  // Mientras siga puesto no hay nada que devolver, y apagada no hace falta ningún efecto.
  assert.deepEqual(wayBack(before, before), { sent: [], stuck: [] });
  assert.deepEqual(wayBack(off, state.lights).stuck, []);
});
t("aplicar: conserva el borrador del aparato que falla y no dice nada", () => {
  const draft = edit(edit(state.lights, RAM1, { brightness: 20 }), JRGB1, { brightness: 20 });
  const sent = changes(draft, state.lights);
  const r = run("apply", state.lights, draft, sent, [RAM]);
  assert.deepEqual(changes(r.after, r.lights).map((c) => c.id), [RAM1]);
  assert.deepEqual([r.text, r.undo], [null, false]);
  assert.equal(run("apply", state.lights, draft, sent).text, "Guardado en los componentes");
});

console.log(`${n} pruebas ok`);
