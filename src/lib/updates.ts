/** Actualizaciones: cómo se cuenta lo que se sabe de ellas y las órdenes de Ajustes. */
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { checkUpdate, getUpdate, installUpdate, refreshUpdate, setAutoUpdate } from "./api.ts";
import { compareVersions } from "./changelog.ts";
import type { UpdateInfo } from "./types.ts";

/** "hace 2 h" a partir de segundos Unix. */
export function relativeTime(ts: number | null, nowMs: number = Date.now()): string {
  if (ts == null) return "nunca";
  const s = Math.max(0, Math.floor(nowMs / 1000 - ts));
  if (s < 60) return "hace un momento";
  const m = Math.floor(s / 60);
  if (m < 60) return `hace ${m} min`;
  const h = Math.floor(m / 60);
  if (h < 24) return `hace ${h} h`;
  const d = Math.floor(h / 24);
  return d === 1 ? "hace 1 día" : `hace ${d} días`;
}

/** La última versión publicada y cuándo se comprobó. */
export function latestText(u: UpdateInfo, nowMs?: number): string {
  if (!u.latest) {
    if (u.lastCheck === null) return "Aún no se ha comprobado";
    // Si ha fallado, no se sabe si hay alguna: el motivo sale aparte.
    if (!u.error) return "Todavía no hay ninguna versión publicada";
  }
  return `${u.latest ? `v${u.latest}` : "desconocida"} · comprobado ${relativeTime(u.lastCheck, nowMs)}`;
}

/** ¿Hay una versión nueva sin instalar? `available` no basta: se compara con la versión abierta, así
 *  que sigue a `true` entre que se instala y se reinicia. */
export const canInstall = (u: UpdateInfo) => u.available && !!u.latest && u.latest !== u.installed;

/** ¿Se instala lo que se acaba de encontrar sin pulsar nada más? */
export const installsNow = (u: UpdateInfo) => u.automatic && canInstall(u);

/** Qué toca tras buscar. Con las automáticas se instala aunque haya un error: si falló hace poco, el servicio
 *  lo sigue contando mientras espera para repetirlo solo, y quien pulsa el botón no tiene que esperar. */
export function afterCheck(u: UpdateInfo): "install" | "failed" | "available" | "installed" | "nothing" {
  if (installsNow(u)) return "install";
  if (u.error) return "failed"; // el motivo sale en Ajustes
  if (canInstall(u)) return "available";
  return u.installed ? "installed" : "nothing";
}

/** ¿Es la abierta la última publicada? Con otra más nueva ya instalada no: falta reiniciar. */
export const upToDate = (u: UpdateInfo) => !!u.latest && !u.available && !u.installed;

/** ¿Hay que avisar en la barra superior? Con las automáticas solo si han fallado: si no, se instala sola. */
export const showUpdatePill = (u: UpdateInfo | null) => !!u && canInstall(u) && (!u.automatic || !!u.error);

/** ¿Tiene que esperar el reinicio? Se perdería lo que esté a medias y, sin la ventana en primer plano,
 *  la nueva se abriría encima de lo que se esté usando. */
export function restartBlocked(s: { dirty: boolean; busy: boolean; closing: boolean; focused: boolean }): boolean {
  return s.dirty || s.busy || s.closing || !s.focused;
}

/** Lo que hay que estar sin tocar nada para que la app se reinicie. */
export const CALM_MS = 3000;

/** Llama a `tell` con `true` cuando nadie toca nada en ese tiempo y con `false` en cuanto se toca algo.
 *  Devuelve cómo dejar de mirar. */
export function watchCalm(
  screen: Pick<EventTarget, "addEventListener" | "removeEventListener">,
  tell: (calm: boolean) => void,
): () => void {
  let timer: ReturnType<typeof setTimeout>;
  const wait = () => {
    clearTimeout(timer);
    timer = setTimeout(() => tell(true), CALM_MS);
  };
  const touched = () => {
    tell(false);
    wait();
  };
  const events = ["pointerdown", "keydown", "wheel"];
  // En la captura: llega aunque un diálogo se quede con la tecla.
  for (const e of events) screen.addEventListener(e, touched, { capture: true, passive: true });
  wait();
  return () => {
    clearTimeout(timer);
    for (const e of events) screen.removeEventListener(e, touched, { capture: true });
  };
}

/** Versión por la que la app ya se ha reiniciado sola. */
export const RESTARTED_KEY = "lightkilla.restartedFor";
type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/** Versión instalada para la que falta reiniciar. Una vez por versión: si al volver a abrirse sigue siendo
 *  la de antes, repetirlo no lo arreglaría y no acabaría nunca. `givenUp`: por la que no se ha podido. */
export function pendingRestart(
  storage: Store,
  { current, installed }: Pick<UpdateInfo, "current" | "installed">,
  givenUp: string | null = null,
): string | null {
  try {
    const done = storage.getItem(RESTARTED_KEY);
    if (installed) return installed === done || installed === givenUp ? null : installed;
    // Ya se ha abierto esa versión o una más nueva: la marca estorbaría si se vuelve a instalar.
    if (done && compareVersions(current, done) >= 0) storage.removeItem(RESTARTED_KEY);
  } catch {
    /* sin almacenamiento no se podría anotar: no se reinicia sola */
  }
  return null;
}

/** Anota que se va a reiniciar por `version`. Con `false`, no se ha podido y no hay que reiniciar. */
export function noteRestart(storage: Store, version: string): boolean {
  try {
    storage.setItem(RESTARTED_KEY, version);
    return true;
  } catch {
    return false;
  }
}

/** Dos lecturas a la vez pueden contestar en desorden: solo vale la que se ha pedido la última, que sabe lo
 *  mismo o más. Las demás dan `null`. */
export function onlyLast<T>(read: () => Promise<T>): () => Promise<T | null> {
  let last = 0;
  return async () => {
    const mine = ++last;
    const result = await read();
    return mine === last ? result : null;
  };
}

/** Así empieza lo que contesta el servicio cuando está con otra petición (service.rs). */
export const BUSY = "El servicio de LightKilla está ocupado";

/** ¿Se enseña ese rechazo de lo que la app pide al abrirse? Ocupado, no: ya está con ello la tarea de Windows y
 *  nadie lo ha pedido. */
export const showsAtStart = (why: string) => !why.startsWith(BUSY);

const readUpdate = onlyLast(() => getUpdate().catch(String));

export type Updates = ReturnType<typeof useUpdates>;
type Work = "check" | "install" | "auto";

/** Lo que se sabe de las actualizaciones y sus órdenes, de una en una. Va en App y no en Ajustes: una
 *  instalación sigue en marcha aunque se cierre, y al volver a abrirlo no se puede repetir.
 *  `say`: solo para un lector de pantalla, lo que ya se ve en Ajustes. */
export function useUpdates(onUpToDate: () => void, say: (text: string) => void) {
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [error, setError] = useState<string | null>(null); // la última orden se ha rechazado
  const [readError, setReadError] = useState<string | null>(null); // la última lectura no ha ido bien
  const [working, setWorking] = useState<Work | null>(null);
  const [ready, setReady] = useState<string | null>(null); // versión instalada: falta reiniciar
  const running = useRef(false);
  const again = useRef(false); // hay que volver a leer al terminar la orden en curso
  const orders = useRef(0); // una lectura pedida antes de una orden puede llegar vieja
  const givenUp = useRef<string | null>(null); // versión por la que no se ha podido reiniciar

  const accept = (next: UpdateInfo) => {
    setInfo(next);
    setReadError(null);
    setReady(pendingRestart(localStorage, next, givenUp.current));
  };

  const load = async (): Promise<void> => {
    if (running.current) {
      again.current = true;
      return;
    }
    const before = orders.current;
    const read = await readUpdate();
    if (read === null) return; // hay otra pedida después
    if (orders.current !== before) return load();
    if (typeof read === "string") setReadError(read);
    else accept(read);
    // Al abrirse, una vez y sin avisos: si falla, se ve en Ajustes.
    if (before === 0) void run("check", refreshUpdate, showsAtStart);
  };

  useEffect(() => {
    const un = listen("app-updated", () => void load());
    // Después de escuchar, para que lo que se instale justo entonces no se pierda. Aunque falle.
    void un.then(load, load);
    return () => void un.then((f) => f(), () => {});
  }, []);

  /** Da `null` si se ha rechazado o ya hay otra en marcha. `counts`: si ese rechazo se enseña. */
  const run = async (work: Work, call: () => Promise<UpdateInfo>, counts: (why: string) => boolean = () => true) => {
    if (running.current) return null;
    running.current = true;
    orders.current++;
    setWorking(work);
    setError(null);
    try {
      const next = await call();
      accept(next);
      return next;
    } catch (e) {
      if (counts(String(e))) setError(String(e));
      again.current = true; // puede haberse hecho igualmente, o a medias: se vuelve a leer
      return null;
    } finally {
      running.current = false;
      setWorking(null);
      if (again.current) {
        again.current = false;
        void load();
      }
    }
  };

  const nothingNew = (next: UpdateInfo) => {
    if (upToDate(next)) onUpToDate();
    else say(latestText(next)); // no hay ninguna publicada: no se puede tener la última
  };
  const check = async () => {
    const next = await run("check", checkUpdate);
    if (!next) return;
    const found = afterCheck(next);
    if (found === "install" || found === "available") say(`Nueva versión v${next.latest} disponible`);
    if (found === "install") await install();
    if (found === "installed") say(`La versión ${next.installed} ya está instalada`);
    if (found === "nothing") nothingNew(next);
  };
  const install = async () => {
    const next = await run("install", installUpdate);
    if (next && !next.installed && !next.error) nothingNew(next);
  };
  const setAuto = async (on: boolean) => {
    if (running.current) return;
    const show = (automatic: boolean) => setInfo((i) => i && { ...i, automatic });
    show(on); // en el acto, y vuelve atrás si falla
    if (!(await run("auto", () => setAutoUpdate(on)))) show(!on);
  };

  /** No se ha podido reiniciar por `version`: queda dicho una vez y no se vuelve a intentar. */
  const giveUp = (version: string) => {
    givenUp.current = version;
    setReady(null);
  };

  return { info, error: error ?? readError, working, ready, giveUp, check, install, setAuto };
}
