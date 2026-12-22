// Pruebas de la lógica de actualizaciones: pnpm test:ui
import {
  canInstall, latestText, noteRestart, onlyLast, pendingRestart, relativeTime, restartBlocked, RESTARTED_KEY, showUpdatePill,
  upToDate,
} from "./updates.ts";
import type { UpdateInfo } from "./types.ts";
const eq = (a: unknown, b: unknown, msg: string) => {
  const ok = JSON.stringify(a) === JSON.stringify(b);
  console.log(ok ? "ok  " : "FAIL", msg, ok ? "" : `${JSON.stringify(a)} != ${JSON.stringify(b)}`);
  if (!ok) process.exitCode = 1;
};
const now = 1_000_000 * 1000;
eq(relativeTime(null, now), "nunca", "sin comprobar");
eq(relativeTime(1_000_000 - 10, now), "hace un momento", "segundos");
eq(relativeTime(1_000_000 - 300, now), "hace 5 min", "minutos");
eq(relativeTime(1_000_000 - 7200, now), "hace 2 h", "horas");
eq(relativeTime(1_000_000 - 86400, now), "hace 1 día", "un día");
eq(relativeTime(1_000_000 - 3 * 86400, now), "hace 3 días", "días");
eq(relativeTime(1_000_000 + 50, now), "hace un momento", "futuro");

const s: UpdateInfo = {
  current: "0.2.0", latest: "0.3.0", available: true, automatic: false, lastCheck: 1_000_000 - 7200, error: null, installed: null,
};
eq(latestText(s, now), "v0.3.0 · comprobado hace 2 h", "última versión: cuál es y cuándo se comprobó");
eq(latestText({ ...s, latest: null, lastCheck: null }, now), "Aún no se ha comprobado", "última versión: nunca comprobada");
eq(latestText({ ...s, latest: null }, now), "Todavía no hay ninguna versión publicada", "última versión: comprobado y sin publicar");
// Si la comprobación ha fallado, no se sabe si hay algo publicado: no se afirma que no.
eq(latestText({ ...s, latest: null, error: "Sin conexión" }, now), "desconocida · comprobado hace 2 h", "última versión: con un error no se da por no publicada");
eq(latestText({ ...s, latest: null, lastCheck: null, error: "Sin conexión" }, now), "Aún no se ha comprobado", "última versión: la primera comprobación ha fallado");

eq(canInstall(s), true, "instalar: hay una nueva");
eq(canInstall({ ...s, available: false }), false, "instalar: al día");
eq(canInstall({ ...s, latest: null }), false, "instalar: sin saber cuál");
// `available` se compara con la versión abierta: sigue a `true` hasta que se reinicie.
eq(canInstall({ ...s, installed: "0.3.0" }), false, "instalar: ya instalada, solo falta reiniciar");
eq(canInstall({ ...s, latest: "0.4.0", installed: "0.3.0" }), true, "instalar: ha salido otra después de la instalada");

const same = { ...s, latest: "0.2.0", available: false };
eq(upToDate(same), true, "al día: la abierta es la última");
eq(upToDate({ ...same, latest: null }), false, "al día: sin nada publicado no se tiene la última");
eq(upToDate(s), false, "al día: hay una nueva, diga lo que diga el servicio");
eq(upToDate({ ...s, installed: "0.3.0" }), false, "al día: la última está instalada, pero la abierta es la de antes");

eq(showUpdatePill(s), true, "píldora: con las automáticas apagadas");
eq(showUpdatePill({ ...s, automatic: true }), false, "píldora: con las automáticas se instala sola");
// Si han fallado, no se instala sola: sin la píldora solo lo sabría quien entrara en Ajustes.
const failed: UpdateInfo = { ...s, automatic: true, error: "No se ha podido descargar la versión 0.3.0." };
eq(showUpdatePill(failed), true, "píldora: con las automáticas, si la última vez ha fallado");
eq(showUpdatePill({ ...failed, available: false }), false, "píldora: un fallo sin novedad, como no tener internet, no avisa");
eq(showUpdatePill({ ...failed, installed: "0.3.0" }), false, "píldora: un fallo con la nueva ya instalada tampoco");
eq(showUpdatePill({ ...s, available: false }), false, "píldora: sin novedad");
eq(showUpdatePill({ ...s, installed: "0.3.0" }), false, "píldora: ya instalada");
eq(showUpdatePill(null), false, "píldora: sin datos");

for (let i = 0; i < 16; i++) {
  const c = { dirty: !!(i & 1), busy: !!(i & 2), closing: !!(i & 4), focused: !(i & 8) };
  eq(restartBlocked(c), i !== 0, `reinicio ${i === 0 ? "libre" : "bloqueado"}: ${JSON.stringify(c)}`);
}

// Reinicio automático, una vez por versión. Cada vuelta abre la app con un motor que da `installed` por
// instalada pase lo que pase, y con los mismos pasos que useUpdates y App.
const mem = (init?: string) => {
  const m = new Map<string, string>(init ? [[RESTARTED_KEY, init]] : []);
  return {
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
  };
};
type Store = ReturnType<typeof mem>;
const restarts = (store: Store, current: string, installed: string | null) => {
  for (let n = 0; n < 10; n++) {
    const version = pendingRestart(store, { current, installed });
    if (!version || !noteRestart(store, version)) return n;
  }
  return "sin fin";
};
const stuck = mem();
eq(restarts(stuck, "0.2.0", "0.3.0"), 1, "bucle: si al reiniciarse sigue abriéndose la de antes, no se repite");
eq(restarts(stuck, "0.2.0", "0.3.0"), 0, "bucle: ni al abrirla otra vez, ni con otro aviso de esa versión");
eq(restarts(stuck, "0.2.0", "0.4.0"), 1, "bucle: con otra versión sí se reinicia, también una vez");
eq(restarts(mem(), "0.3.0", "0.3.0"), 1, "bucle: tampoco si da por instalada la que ya está abierta");
eq(restarts(mem(), "0.2.0", null), 0, "sin nada instalado, no se reinicia");

const marked = mem("0.3.0");
pendingRestart(marked, { current: "0.2.0", installed: null });
eq(marked.getItem(RESTARTED_KEY), "0.3.0", "marca: sigue mientras se abra una más vieja");
pendingRestart(marked, { current: "0.3.0", installed: null });
eq(marked.getItem(RESTARTED_KEY), null, "marca: se borra al abrir esa versión");
eq(restarts(marked, "0.2.0", "0.3.0"), 1, "marca: borrada, volver a la de antes y actualizarla otra vez sí reinicia");
pendingRestart(marked, { current: "0.10.0", installed: null });
eq(marked.getItem(RESTARTED_KEY), null, "marca: se borra al abrir una más nueva");

const no = () => {
  throw new Error("sin almacenamiento");
};
eq(restarts({ ...mem(), setItem: no }, "0.2.0", "0.3.0"), 0, "sin poder anotarlo, no se reinicia sola");
eq(restarts({ getItem: no, setItem: no, removeItem: no }, "0.2.0", "0.3.0"), 0, "sin almacenamiento, tampoco");

// Si no ha podido reiniciarse, la app lo recuerda mientras siga abierta.
const after = (installed: string, givenUp: string) => pendingRestart(mem(), { current: "0.2.0", installed }, givenUp);
eq(after("0.3.0", "0.3.0"), null, "renuncia: no se vuelve a intentar con cada orden");
eq(after("0.4.0", "0.3.0"), "0.4.0", "renuncia: con otra versión sí se intenta");

// Dos lecturas a la vez, y las respuestas en el orden de `answers`: solo vale la que se ha pedido después.
const twoReads = async (answers: number[]) => {
  const pending: ((text: string) => void)[] = [];
  const read = onlyLast(() => new Promise<string>((done) => pending.push(done)));
  const both = [read(), read()];
  for (const n of answers) pending[n](["primera", "segunda"][n]);
  return Promise.all(both);
};
eq(await twoReads([1, 0]), [null, "segunda"], "lecturas: si la primera contesta después, no cuenta");
eq(await twoReads([0, 1]), [null, "segunda"], "lecturas: tampoco si contesta antes");
const read = onlyLast(async () => "sola");
eq([await read(), await read()], ["sola", "sola"], "lecturas: de una en una valen todas");
