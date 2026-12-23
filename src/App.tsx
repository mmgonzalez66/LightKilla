import {
  type ComponentProps,
  lazy,
  type ReactNode,
  Suspense,
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { LightCanvas, RAM_CARD, RAM_NAME, ramCardInfo } from "./components/LightCanvas";
import { BusyButton } from "./components/BusyButton";
import { LightPanel, RamPanel } from "./components/LightPanel";
import {
  IconAuto,
  IconBulb,
  IconKeyboard,
  IconKind,
  IconMoon,
  IconPower,
  IconRefresh,
  IconSettings,
  IconSun,
  IconUndo,
} from "./components/icons";
import { DialogBoundary } from "./components/ErrorBoundary";
import { applyLooks, getState, hideLight, openDriverSite, readRam, renameLight, restartApp } from "./lib/api";
import { type ChangelogEntry, hasUnseenVersion, markSeen, parseChangelog, whatsNewToShow } from "./lib/changelog";
import { arrowsMoveMonitor, isTextField, reloadsPage } from "./lib/keys";
import {
  absent, awayEdits, canShow, changes, copyLook, describe, type Edit, edits, fitLook, isOff, mergeStates, OFF, reapply, reuse,
  toggled, withEdits, withLook,
} from "./lib/lights";
import {
  emptyText, lightsNext, NOT_BACK, type Order, outcome, type Outcome, rereadText, stuckText, survives, wayBack, withLooks,
} from "./lib/orders";
import { useTheme } from "./lib/theme";
import { getTheme } from "./lib/themes";
import type { ApplyResult, Change, Light, Look, State } from "./lib/types";
import type { SettingsSectionId } from "./lib/settingsSections";
import { noteRestart, restartBlocked, showUpdatePill, useUpdates, watchCalm } from "./lib/updates";
import { focusSelectedMonitor } from "./lib/useDialog";
import { useSlidingIndicator } from "./lib/useSlidingIndicator";
import "./App.css";

/** Versión de package.json, que pone Vite (`define` en vite.config.ts). */
declare const __APP_VERSION__: string;
const VERSION = __APP_VERSION__;

// El historial (CHANGELOG.md) va en su propio fragmento: solo se lee si hay novedades o al pedirlo en Ajustes.
let changelogLoad: Promise<ChangelogEntry[]> | undefined;
const loadChangelog = () =>
  (changelogLoad ??= import("../CHANGELOG.md?raw").then(
    (m) => parseChangelog(m.default),
    (e: unknown) => {
      changelogLoad = undefined; // un fallo pasajero no deja Novedades rota hasta reiniciar
      throw e;
    },
  ));
const WhatsNew = lazy(() => import("./components/WhatsNew").then((m) => ({ default: m.WhatsNew })));

/** La ventana ha pasado a primer plano o ha dejado de estarlo. */
const onWindowFocus = (cb: () => void) => {
  window.addEventListener("focus", cb);
  window.addEventListener("blur", cb);
  return () => {
    window.removeEventListener("focus", cb);
    window.removeEventListener("blur", cb);
  };
};

// Lo que no se ve al arrancar va en fragmentos aparte (React.lazy). Ajustes y el menú de tema se
// precargan al pasar por encima o al enfocar su botón. Si ya están, se pintan en el mismo render:
// un componente lazy suspende siempre la primera vez, y React 19 tarda unos 300 ms en mostrar lo
// que sale de un Suspense. Se elige al montar (useState): cambiar de tipo con el diálogo abierto lo
// volvería a montar y perdería su estado.
let settingsMod: typeof import("./components/SettingsDialog") | undefined;
let themeMenuMod: typeof import("./components/ThemePicker") | undefined;
const loadSettings = () => import("./components/SettingsDialog").then((m) => (settingsMod = m));
const loadThemeMenu = () => import("./components/ThemePicker").then((m) => (themeMenuMod = m));
const LazySettings = lazy(() => loadSettings().then((m) => ({ default: m.SettingsDialog })));
const LazyThemeMenu = lazy(() => loadThemeMenu().then((m) => ({ default: m.ThemeQuickMenu })));
function SettingsDialog(p: ComponentProps<typeof LazySettings>) {
  const [C] = useState(() => settingsMod?.SettingsDialog ?? LazySettings);
  return <C {...p} />;
}
function ThemeQuickMenu(p: ComponentProps<typeof LazyThemeMenu>) {
  const [C] = useState(() => themeMenuMod?.ThemeQuickMenu ?? LazyThemeMenu);
  return <C {...p} />;
}
const ShortcutsDialog = lazy(() => import("./components/ShortcutsDialog").then((m) => ({ default: m.ShortcutsDialog })));
/** Cada diálogo diferido con su propio límite: si uno tarda, no oculta al que ya está abierto, y
 *  si falla (al cargar su fragmento o al pintarse) se cierra él solo con un aviso, en lugar de
 *  que la pantalla de error sustituya a toda la ventana. */
const Deferred = ({ children, onFail }: { children: ReactNode; onFail: (e: unknown) => void }) => (
  <DialogBoundary onFail={onFail}>
    <Suspense fallback={null}>{children}</Suspense>
  </DialogBoundary>
);

// Iconos de la barra: elementos fijos, no se vuelven a crear en cada render de App.
const ICON_OFF = <IconPower />;
const ICON_ON = <IconBulb />;
const ICON_UNDO = <IconUndo />;
const ICON_REFRESH = <IconRefresh />;
const ICON_KEYBOARD = <IconKeyboard />;
const ICON_SETTINGS = <IconSettings />;
const ICON_AUTO = <IconAuto />;

/** Aviso breve: se va solo. */
type Notice = { msg: string; action?: { label: string; title?: string; run: () => void } };
/** Error a la vista. `read`: de una lectura de la RAM. */
type Failure = { n: number; text: string; read: boolean };
/** A lo que vuelve «Deshacer»: cómo estaban las luces y lo que se estaba editando. */
type Before = { lights: Light[]; mine: Edit[] };

const RESTARTING = "Nueva versión instalada: reiniciando LightKilla…";
/** Lo que el aviso con botón sigue a la vista desde la última vez que el ratón se movió sobre él. */
const POINTED_MS = 5000;

const EMPTY: State = { lights: [], ram: "none", ramReading: false, unreachable: [], searchFailed: false, unsupported: [], notices: [] };
/** La RAM tiene tarjeta propia mientras no se sabe qué luces tiene. */
const hasRamCard = ({ ram }: State) => ram === "unread" || ram === "reading" || ram === "driverMissing";
/** Lo que se puede elegir, en el orden de las pestañas. */
const choices = (s: State) => {
  const ids = s.lights.filter((l) => !l.hidden).map((l) => l.id);
  return hasRamCard(s) ? [...ids, RAM_CARD] : ids;
};
/** La que se elige si la elegida ya no está: la que ocupa su lugar o, si era la última, la anterior. */
const nextChoice = (from: State, to: State, selected: string | null) => {
  const now = choices(to);
  if (selected !== null && now.includes(selected)) return selected;
  if (selected === RAM_CARD) return to.lights.find((l) => l.kind === "ram" && !l.hidden)?.id ?? now[0] ?? null;
  const before = choices(from);
  const i = before.indexOf(selected ?? "");
  const near = [...before.slice(i + 1), ...before.slice(0, Math.max(i, 0)).reverse()];
  return (i >= 0 && near.find((id) => now.includes(id))) || (now[0] ?? null);
};
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export default function App() {
  const [theme, setTheme] = useTheme();
  // Lo último que ha devuelto el motor y, aparte, el borrador que se edita. Los refs son la
  // referencia y van siempre al día: una respuesta puede llegar antes de que React repinte.
  const [state, setState] = useState<State>(EMPTY);
  const [draft, setDraft] = useState<Light[]>([]);
  const stateRef = useRef(EMPTY);
  const draftRef = useRef<Light[]>([]);
  const away = useRef<Edit[]>([]); // lo editado en luces que ahora no están: vuelve con ellas
  const [selected, setSelected] = useState<string | null>(null);
  const selectedRef = useRef<string | null>(null);
  // Sentido del último cambio de luz (1: hacia la derecha, -1: izquierda): el panel entra desde
  // ese lado. `quick`: cambio muy seguido al anterior, el panel aparece sin más.
  const [dir, setDir] = useState<1 | -1 | 0>(0);
  const [quick, setQuick] = useState(false);

  const [loaded, setLoaded] = useState(false);
  const [slow, setSlow] = useState(false); // la primera lectura tarda: se dice
  const [error, setError] = useState<string | null>(null); // no se ha podido leer
  const [busy, setBusy] = useState(false); // hay un cambio en curso
  const [rereading, setRereading] = useState(false); // el usuario ha pedido volver a leer
  const [closing, setClosing] = useState(false); // la ventana se cerrará al terminar
  const [naming, setNaming] = useState(false); // hay un nombre escrito y sin guardar
  const [saving, setSaving] = useState(0); // órdenes de `save` sin contestar

  const [toast, setToast] = useState<Notice | null>(null); // se va solo
  const [toastOut, setToastOut] = useState(false); // saliendo: se funde antes de desmontarse
  const toastRef = useRef<HTMLDivElement>(null);
  const pointed = useRef(-Infinity); // la última vez que el ratón se ha movido sobre él
  const [later, setLater] = useState<string | null>(null); // sale cuando no haya otro
  const [failures, setFailures] = useState<Failure[]>([]); // hasta cerrarlos
  const failureId = useRef(0);
  const [dismissed, setDismissed] = useState<string[]>([]); // avisos del motor ya cerrados
  // Regiones vivas siempre montadas (solo para lectores de pantalla): una región que aparece ya
  // con su texto no siempre se anuncia. Cada mensaje es un nodo nuevo (`n`), aunque se repita.
  const [polite, setPolite] = useState({ n: 0, text: "" });
  const [assertive, setAssertive] = useState({ n: 0, text: "" });

  const history = useRef<{ stack: Edit[][]; last: number; light: string | null }>({ stack: [], last: 0, light: null });
  const [canUndo, setCanUndo] = useState(false);
  const [showKeys, setShowKeys] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsSection, setSettingsSection] = useState<SettingsSectionId | undefined>();
  const [themeMenu, setThemeMenu] = useState(false);
  const themeBtn = useRef<HTMLButtonElement>(null);
  const [whatsNew, setWhatsNew] = useState<{ entries: ChangelogEntry[]; all: ChangelogEntry[] } | null>(null);

  /* ------------------------------------------------------------------ Avisos */

  const say = useCallback(
    (text: string, urgent = false) => (urgent ? setAssertive : setPolite)((l) => ({ n: l.n + 1, text })),
    [],
  );
  const flash = useCallback(
    (msg: string, action?: Notice["action"], spoken = msg) => {
      setToast({ msg, action });
      setToastOut(false);
      say(spoken);
    },
    [say],
  );
  /** Errores: no caducan, se quedan hasta cerrarlos o hasta el siguiente cambio. Los de una lectura,
   *  también hasta la siguiente. */
  const fail = useCallback(
    (texts: string[], read = false) => {
      if (texts.length === 0) return;
      setFailures((f) => [...f, ...texts.map((text) => ({ n: ++failureId.current, text, read }))]);
      say(texts.join(". "), true);
    },
    [say],
  );
  /** Lo que se queda a la vista hasta cerrarlo: avisos del motor y errores. */
  const alerts = [
    ...state.notices
      .filter((t) => !dismissed.includes(t))
      .map((text) => ({ key: text, text, close: () => setDismissed((d) => [...d, text]) })),
    ...failures.map(({ n, text }) => ({ key: String(n), text, close: () => setFailures((f) => f.filter((x) => x.n !== n)) })),
  ];
  /** Un diálogo diferido no se pudo cargar o pintar: se cierra y se dice, el resto sigue. */
  const dialogFailed = (e: unknown, close: () => void) => {
    close();
    fail([`No se pudo abrir esta ventana (${e instanceof Error ? e.message : String(e)}). Si se repite, cierra y vuelve a abrir LightKilla.`]);
  };

  /* ------------------------------------------------- Lo que devuelve el motor */

  const edit = useCallback((next: Light[]) => {
    draftRef.current = next;
    setDraft(next);
  }, []);
  const select = useCallback((id: string | null) => {
    selectedRef.current = id;
    setSelected(id);
  }, []);
  const resetHistory = useCallback(() => {
    history.current = { stack: [], last: 0, light: null };
    setCanUndo(false);
  }, []);
  /** Todo lo que se está editando. */
  const editsNow = useCallback(() => [...edits(draftRef.current, stateRef.current.lights), ...away.current], []);

  const lastRead = useRef(-Infinity);
  /** Enseña lo que ha devuelto el motor, sin perder lo que se está editando salvo donde `keep`
   *  diga que no. Lo que no ha cambiado conserva su objeto: si es igual, no se repinta nada. */
  const accept = useCallback(
    (next: State, keep?: (l: Light) => boolean) => {
      lastRead.current = performance.now();
      const prev = stateRef.current;
      const lights = reuse(prev.lights, next.lights);
      const sameNotices = next.notices.join("\u0000") === prev.notices.join("\u0000");
      const seen = (s: State) => [...s.unreachable, "", ...s.unsupported].join("\u0000");
      const sameSearch = next.searchFailed === prev.searchFailed && seen(next) === seen(prev);
      const sameRam = next.ram === prev.ram && next.ramReading === prev.ramReading;
      const now =
        lights === prev.lights && sameRam && sameNotices && sameSearch
          ? prev
          : { ...next, lights, notices: sameNotices ? prev.notices : next.notices };
      stateRef.current = now;
      setState(now);
      setError(null);
      const back = away.current;
      away.current = awayEdits(draftRef.current, prev.lights, lights, keep, back);
      edit(mergeStates(draftRef.current, prev.lights, lights, keep, back));
      select(nextChoice(prev, now, selectedRef.current));
      if (!sameNotices) {
        // Cerrado, un aviso no vuelve mientras siga llegando; si deja de llegar, se olvida.
        setDismissed((d) => d.filter((t) => next.notices.includes(t)));
        const fresh = next.notices.filter((t) => !prev.notices.includes(t));
        if (fresh.length > 0) say(fresh.join(". "), true);
      }
    },
    [edit, select, say],
  );

  const running = useRef(false); // hay un cambio en curso
  const asking = useRef<Promise<void> | null>(null); // el estado que se está pidiendo
  const again = useRef(false); // hay que volver a pedirlo al terminar lo que haya en curso
  const orders = useRef(0); // un estado pedido antes de una orden puede llegar viejo
  /** Pide el estado al motor. Acaba cuando ya se ve; con un cambio en curso, al momento: lo pide él
   *  al terminar. */
  const refresh = useCallback(() => {
    if (running.current || asking.current) {
      again.current = true;
      return asking.current ?? Promise.resolve();
    }
    const ask = async () => {
      do {
        again.current = false;
        const before = orders.current;
        try {
          const next = await getState();
          if (orders.current === before) accept(next);
          else again.current = true;
        } catch (e) {
          setError(String(e));
          say(String(e), true);
        }
        setLoaded(true);
      } while (again.current && !running.current);
      asking.current = null;
    };
    return (asking.current = ask());
  }, [accept, say]);

  useEffect(() => {
    const t = setTimeout(() => setSlow(true), 300);
    return () => clearTimeout(t);
  }, []);

  useEffect(() => {
    let gone = false;
    const un = [
      listen("devices-changed", () => void refresh()),
      // Sin un cambio pendiente es que se ha cruzado con su respuesta: no hay nada que esperar.
      listen("closing", () => running.current && setClosing(true)),
    ];
    // El primer estado, ya con quien oiga que la RAM se ha terminado de leer. Aunque alguno falle.
    void Promise.allSettled(un).then(() => {
      if (!gone) void refresh();
    });
    // Otro programa puede haber cambiado las luces mientras esta ventana no se usaba.
    const onFocus = () => {
      if (!running.current && performance.now() - lastRead.current > 3000) void refresh();
    };
    window.addEventListener("focus", onFocus);
    return () => {
      gone = true;
      un.forEach((u) => void u.then((f) => f(), () => {}));
      window.removeEventListener("focus", onFocus);
    };
  }, [refresh]);

  /* ----------------------------------------------------------------- Órdenes */

  /** Una orden que escribe: de una en una y con la interfaz en espera. Da `false` si se ha rechazado
   *  entera. */
  const order = useCallback(
    async (call: () => Promise<ApplyResult>, done: (r: ApplyResult) => void) => {
      if (running.current) return true;
      running.current = true;
      orders.current++;
      let answered = true;
      const focused = document.activeElement as HTMLElement | null;
      setBusy(true);
      setFailures([]);
      setToast(null); // su «Deshacer» ya no correspondería a lo que hay
      try {
        const r = await call();
        done(r);
        fail(r.errors.map((e) => `${e.device}: ${e.message}`));
      } catch (e) {
        answered = false;
        fail([String(e)]);
        again.current = true; // no se sabe hasta dónde ha llegado: se vuelve a leer
      }
      running.current = false;
      setBusy(false);
      setClosing(false);
      if (again.current) {
        again.current = false;
        void refresh();
      }
      // Lo que tenía el foco se ha desactivado o ya no está: que no se quede fuera de todo.
      requestAnimationFrame(() => {
        if (document.activeElement !== document.body) return;
        if (focused?.isConnected && focused !== document.body) focused.focus();
        if (document.activeElement === document.body) focusSelectedMonitor();
      });
      return answered;
    },
    [fail, refresh],
  );

  /** Manda `sent` y deja en el borrador lo que ha devuelto el motor; de `target` (el borrador que
   *  se quería) queda lo que diga `survives`. Da `false` si la orden se ha rechazado entera. */
  const send = useCallback(
    (kind: Order, target: Light[], sent: Change[], show: (o: Outcome) => void, stuck?: string[]) => {
      const before = stateRef.current.lights;
      return order(() => applyLooks(sent), (r) => {
        draftRef.current = target;
        accept(r.state, survives(kind, sent, r.errors));
        resetHistory();
        show(outcome(kind, sent, before, r, draftRef.current, stuck));
      });
    },
    [order, accept, resetHistory],
  );

  const pending = useMemo(() => changes(draft, state.lights), [draft, state.lights]);
  const dirty = pending.length > 0;
  const apply = () => {
    const sent = changes(draftRef.current, stateRef.current.lights);
    if (sent.length > 0) void send("apply", draftRef.current, sent, ({ text }) => text && flash(text));
  };

  const reapplySelected = useCallback(() => {
    const l = draftRef.current.find((x) => x.id === selectedRef.current);
    if (l) void send("apply", draftRef.current, [reapply(l)], ({ text }) => text && flash(text));
  }, [send, flash]);

  /** Pone esos aspectos ya, sin pasar por el borrador, y ofrece volver a `before`. */
  const sendNow = (
    kind: Order,
    sent: Change[],
    before: Before = { lights: stateRef.current.lights, mine: editsNow() },
    stuck?: string[],
  ) => {
    const back = { label: "Deshacer", run: () => putBack(before) };
    // Lo que se estaba editando se ha quitado del borrador, haya cambiado alguna luz o no.
    const lost = kind !== "back" && before.mine.length > 0;
    const show = ({ text, undo }: Outcome) => {
      if (text) flash(text, undo || lost ? back : undefined);
      else bringBack(before.mine, editsNow()); // ha fallado sin cambiar nada: se sigue con ello
    };
    return send(kind, withLooks(draftRef.current, sent), sent, show, stuck);
  };
  const putBack = async (before: Before) => {
    const since = editsNow();
    const { sent, stuck } = wayBack(before.lights, stateRef.current.lights);
    const why = stuckText(stuck);
    if (sent.length > 0 && !(await sendNow("back", sent, before, stuck))) {
      // Rechazada entera: el aviso con el que se ha pedido ya no está, y sin él no se podría repetir.
      return flash(NOT_BACK, { label: "Deshacer", run: () => putBack(before) });
    }
    if (sent.length === 0 && why) flash(why);
    bringBack(before.mine, since);
  };

  // Todas, también las ocultas y las que parecen apagadas: de la RAM solo se sabe lo último que
  // se leyó, y el motor decide si hace falta escribir.
  const allOff = () =>
    void sendNow("off", stateRef.current.lights.map(({ id, look }) => ({ id, look: { ...look, effect: OFF } })));
  // Las ocultas no: nadie las ha elegido. Las que se estén editando, con lo editado.
  const allOn = () => {
    const sent = draftRef.current.filter((l) => !l.hidden).map((l) => ({ id: l.id, look: l.lastOn }));
    if (sent.length > 0) void sendNow("on", sent);
  };
  const lightUp = lightsNext(state.lights) === "on";

  const rereadingNow = useRef(false);
  /** Vuelve a leer los componentes porque lo pide el usuario: primero el estado, que es rápido, y
   *  después la RAM, si se puede. No detiene nada: mientras tanto se puede usar todo. */
  const reread = useCallback(async () => {
    if (rereadingNow.current) return;
    rereadingNow.current = true;
    setRereading(true);
    setFailures((f) => f.filter((x) => !x.read));
    const asked = performance.now();
    await refresh();
    const { ram } = stateRef.current;
    if (ram !== "none" && ram !== "driverMissing") {
      say("Leyendo la memoria RAM…");
      const before = orders.current;
      try {
        const { state: next, errors } = await readRam();
        if (orders.current === before && !running.current) {
          orders.current++; // un estado pedido antes ya es viejo
          accept(next);
        } else await refresh(); // el viejo puede ser este
        fail(errors.map((e) => `${e.device}: ${e.message}`), true);
        if (errors.length === 0) setLater(rereadText(next));
      } catch (e) {
        fail([String(e)], true);
        await refresh();
      }
    } else if (lastRead.current >= asked) setLater(rereadText(stateRef.current)); // si no, ya se ve el error
    rereadingNow.current = false;
    setRereading(false);
  }, [refresh, accept, fail, say]);
  const driverSite = useCallback(() => void openDriverSite().catch((e: unknown) => fail([String(e)])), [fail]);

  /** Espera a que el motor guarde un nombre o si una luz se oculta. No escribe en los aparatos, así que
   *  se puede seguir usando todo. Da `false` si se ha rechazado. */
  const save = useCallback(
    async (answer: Promise<State>, keep?: (l: Light) => boolean) => {
      orders.current++;
      setSaving((n) => n + 1);
      try {
        accept(await answer, keep);
        return true;
      } catch (e) {
        fail([String(e)]);
        return false;
      } finally {
        setSaving((n) => n - 1);
      }
    },
    [accept, fail],
  );
  const rename = useCallback(
    // Se guarda también al irse el campo, y puede irse porque la luz ya no está: no hay nada que repetir.
    async (id: string, name: string) =>
      !stateRef.current.lights.some((l) => l.id === id) || save(renameLight(id, name)),
    [save],
  );
  const setHidden = useCallback(
    // Lo que se estuviera editando en una luz que se oculta se descarta: no se vería.
    (id: string, hidden: boolean) => save(hideLight(id, hidden), (l) => !(hidden && l.id === id)),
    [save],
  );

  /* ----------------------------------------------------------------- Edición */

  /** Vuelve a esas ediciones sobre lo que hay ahora; en una luz oculta no se verían. */
  const restore = useCallback(
    (list: Edit[]) => {
      const { lights } = stateRef.current;
      away.current = absent(list, lights);
      const fits = (l: Light, e: Edit) => l.id === e.id && !l.hidden && canShow(l, e.look) && canShow(l, e.lastOn);
      edit(reuse(draftRef.current, withEdits(lights, list.filter((e) => lights.some((l) => fits(l, e))))));
    },
    [edit],
  );
  /** Repone esas ediciones, salvo en las luces que se han vuelto a editar (`since`). */
  const bringBack = (list: Edit[], since: Edit[]) =>
    restore([...since, ...list.filter((e) => !since.some((s) => s.id === e.id))]);
  /** Guarda lo editado para deshacer. Los cambios seguidos en una misma luz (un deslizador) se agrupan. */
  const checkpoint = useCallback(
    (light: string | null = null) => {
      const h = history.current;
      const now = Date.now();
      if (light === null || light !== h.light || now - h.last > 700) {
        h.stack.push(editsNow());
        if (h.stack.length > 50) h.stack.shift();
        setCanUndo(true);
      }
      h.light = light;
      h.last = now;
    },
    [editsNow],
  );

  const undo = () => {
    if (running.current) return;
    const prev = history.current.stack.pop();
    history.current.last = 0;
    setCanUndo(history.current.stack.length > 0);
    if (!prev) return;
    restore(prev);
    if (toast?.action) setToastOut(true); // su «Deshacer» ya no corresponde a lo que se ve
  };

  const discard = () => {
    // Se puede deshacer (Ctrl+Z) por si Esc se pulsó sin querer: se avisa y se ofrece.
    checkpoint();
    const snap = history.current.stack[history.current.stack.length - 1];
    restore([]);
    flash(
      "Cambios descartados",
      {
        label: "Deshacer",
        title: "Deshacer (Ctrl+Z)",
        // Recupera lo descartado sin perder los cambios que haya habido después.
        run: () => {
          const h = history.current;
          const since = editsNow();
          if (h.stack[h.stack.length - 1] === snap) h.stack.pop();
          else checkpoint();
          setCanUndo(h.stack.length > 0);
          bringBack(snap, since);
        },
      },
      "Cambios descartados. Ctrl+Z los recupera.",
    );
  };

  const change = useCallback(
    (id: string, look: (l: Light) => Look) => {
      const l = draftRef.current.find((x) => x.id === id);
      if (!l || running.current) return;
      const next = withLook(l, look(l));
      if (JSON.stringify(next) === JSON.stringify(l)) return;
      checkpoint(id);
      edit(draftRef.current.map((x) => (x === l ? next : x)));
    },
    [checkpoint, edit],
  );
  const toggle = useCallback((id: string) => change(id, toggled), [change]);
  const onPanelChange = useCallback(
    (patch: Partial<Look>) => selectedRef.current && change(selectedRef.current, (l) => fitLook(l, patch)),
    [change],
  );
  const onPanelToggle = useCallback(() => selectedRef.current && toggle(selectedRef.current), [toggle]);

  const copyToAll = useCallback(() => {
    const from = draftRef.current.find((l) => l.id === selectedRef.current);
    if (!from || running.current) return;
    let copied = 0;
    let missing = 0;
    const next = draftRef.current.map((l) => {
      if (l === from || l.hidden) return l;
      const look = copyLook(from, l);
      if (!look) {
        missing++;
        return l;
      }
      copied++;
      return withLook(l, look);
    });
    if (copied === 0) return flash("Ninguna otra luz tiene este efecto: siguen como estaban");
    const others = missing === 1 ? "; 1 no tiene este efecto y sigue como estaba" : `; ${missing} no tienen este efecto y siguen como estaban`;
    const rest = missing > 0 ? others : "";
    if (changes(next, draftRef.current).length === 0) return flash(`Las demás luces ya estaban así${rest}`);
    checkpoint();
    edit(next);
    flash(`Copiado a ${plural(copied, "luz", "luces")}${rest}`);
  }, [checkpoint, edit, flash]);

  const hide = useCallback(async () => {
    const id = selectedRef.current;
    if (!id) return;
    const edited = edits(draftRef.current, stateRef.current.lights).filter((e) => e.id === id);
    if (!(await setHidden(id, true))) return;
    flash("Luz oculta. La puedes recuperar en Ajustes › Luces", {
      label: "Deshacer",
      run: async () => {
        if (!(await setHidden(id, false))) return;
        edit(withEdits(draftRef.current, edited));
        select(id);
      },
    });
  }, [setHidden, flash, edit, select]);

  /* --------------------------------------------------------------- Selección */

  const lastPick = useRef(-Infinity);
  const choose = useCallback(
    (id: string) => {
      if (selectedRef.current === id) return;
      // Varios cambios seguidos (clics rápidos en las pestañas): la entrada del panel se
      // reiniciaría en cada uno y quedaría casi transparente. Solo se anima el primero.
      const now = performance.now();
      setQuick(now - lastPick.current < 350);
      lastPick.current = now;
      const ids = choices(stateRef.current);
      const from = ids.indexOf(selectedRef.current ?? "");
      const to = ids.indexOf(id);
      setDir(from < 0 || to < 0 ? 0 : to > from ? 1 : -1);
      select(id);
    },
    [select],
  );
  const focusTile = useRef(false); // con las flechas, el foco va con la elegida
  useLayoutEffect(() => {
    if (focusTile.current) focusSelectedMonitor();
    focusTile.current = false;
  }, [selected]);

  const visible = useMemo(() => draft.filter((l) => !l.hidden), [draft]);
  const hidden = useMemo(() => state.lights.filter((l) => l.hidden), [state.lights]);
  const reading = rereading || state.ramReading;
  // Si la búsqueda la ha pedido el usuario, su botón sigue donde estaba, con el foco.
  const ram = rereading && state.ram === "reading" ? "unread" : state.ram;
  const ramCard = hasRamCard(state) ? ramCardInfo(ram, reading) : null;
  const current = visible.find((l) => l.id === selected);
  const original = state.lights.find((l) => l.id === selected);

  // Dos luces con el mismo nombre: el conector las distingue en la pestaña o, si ya es su nombre, el
  // aparato.
  const twin = (l: Light) => {
    if (!visible.some((o) => o.id !== l.id && o.name === l.name)) return null;
    return l.port === l.name ? l.device : l.port;
  };

  const tabsRef = useRef<HTMLElement>(null);
  const tabInd = useSlidingIndicator<HTMLSpanElement>(
    tabsRef,
    selected,
    visible.map((l) => `${l.id}:${l.name}:${isOff(l)}`).join() + !!ramCard,
  );

  /* ----------------------------------------------------------------- Teclado */

  const modalOpen = showSettings || showKeys || themeMenu || !!whatsNew;
  const hadFocus = document.activeElement; // al pintar, lo que se va aún está en la página
  // Lo que tenía el foco puede irse con lo que llega: la tarjeta o la pestaña de la RAM, el botón que se
  // ha pulsado… Pasa a la luz elegida, sin desplazar la página. En un diálogo se ocupa él.
  useLayoutEffect(() => {
    if (modalOpen || hadFocus?.checkVisibility({ visibilityProperty: true }) !== false) return;
    focusSelectedMonitor({ preventScroll: true });
  }, [state, error, rereading]);
  // Evento de efecto: lee siempre el estado del último render sin volver a suscribirse.
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    if (reloadsPage(e)) {
      e.preventDefault(); // siempre: se perderían los cambios sin aplicar
      if (!modalOpen && !busy && !e.repeat) void reread();
      return;
    }
    // Un menú, un diálogo o la propia tarjeta ya atendió la tecla.
    if (modalOpen || e.defaultPrevented) return;
    const el = e.target as HTMLElement;
    const typing = isTextField(el);
    const mod = e.ctrlKey || e.metaKey;
    if (mod && (e.key === "Enter" || e.key.toLowerCase() === "s")) {
      e.preventDefault();
      if (!busy) apply();
    } else if (mod && e.key.toLowerCase() === "z" && !typing) {
      e.preventDefault();
      undo();
    } else if (e.key === "Escape" && !typing && el.tagName !== "SELECT") {
      if (dirty && !busy) discard();
    } else if (arrowsMoveMonitor(el) && !mod && !e.altKey) {
      const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key];
      if (step) {
        e.preventDefault();
        const ids = choices(stateRef.current);
        const next = ids[ids.indexOf(selected ?? "") + step];
        if (!next) return;
        focusTile.current = true;
        choose(next);
      } else if (e.key === " " && selected) {
        e.preventDefault();
        if (!e.repeat) toggle(selected);
      }
    }
  });
  useEffect(() => {
    const h = (e: KeyboardEvent) => onKey(e);
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, []);

  /* ---------------------------------------------- Actualizaciones y novedades */

  const updates = useUpdates(() => flash("Ya tienes la última versión"), say);
  const focused = useSyncExternalStore(onWindowFocus, () => document.hasFocus());
  // Una instalación en marcha no cuenta: cuando acaba es cuando toca reiniciar. Una lectura, tampoco:
  // al volver a abrirse, la app lee otra vez.
  const offering = !!toast?.action; // hay un «Deshacer» a la vista, que se perdería
  const halfway = busy || naming || saving > 0 || updates.working === "auto" || offering;
  const unread = alerts.length > 0; // se irían con el reinicio, y no todos vuelven a salir
  const blocked = restartBlocked({ dirty, busy: halfway || unread, closing, focused });
  const restart = useEffectEvent(async (version: string) => {
    // Sin poder anotarlo no se reinicia: si siguiera abriéndose la de antes, no acabaría nunca.
    const failure = noteRestart(localStorage, version)
      ? await restartApp().then(() => null, String)
      : "no se han podido guardar los datos de la app";
    if (failure === null) return;
    updates.giveUp(version);
    setToast(null); // «reiniciando…» ya no es verdad
    fail([`Actualizada, pero no se pudo reiniciar sola (${failure}): ciérrala y ábrela de nuevo`]);
  });
  const [calm, setCalm] = useState(false); // nadie toca nada: solo se mira con una versión lista
  const awaiting = !!updates.ready && focused;
  useEffect(() => {
    if (!awaiting) return;
    const stop = watchCalm(window, setCalm);
    return () => {
      stop();
      setCalm(false);
    };
  }, [awaiting]);
  // Nueva versión instalada (por el servicio en segundo plano o desde Ajustes): reiniciar la app
  // sola en cuanto no haya trabajo a medias ni se esté usando. Al volver a abrirse muestra las novedades.
  const told = useRef(new Set<string>()); // en esta espera, lo que ya se ha avisado
  useEffect(() => {
    const version = updates.ready;
    if (version && focused && blocked) {
      if (offering) return; // el aviso lo quitaría
      const text = `Nueva versión instalada: LightKilla se reiniciará al ${unread ? "cerrar los avisos" : "terminar los cambios"}`;
      if (!told.current.has(text)) flash(text);
      told.current.add(text);
      return;
    }
    if (version && focused && !calm) return;
    told.current.clear(); // la próxima espera se avisa otra vez: tras otra ventana, un fallo o la cuenta atrás
    if (!version || !focused) return; // sin la ventana delante, el aviso se iría sin verse
    flash(RESTARTING);
    const t = setTimeout(() => void restart(version), 1500);
    return () => {
      clearTimeout(t);
      setToast((now) => (now?.msg === RESTARTING ? null : now)); // si se toca algo, ya no es verdad
    };
  }, [updates.ready, blocked, unread, offering, calm, focused, flash]);

  // Novedades tras actualizar: una sola vez por arranque.
  useEffect(() => {
    if (!hasUnseenVersion(localStorage, VERSION)) return;
    loadChangelog().then(
      (all) => {
        const entries = whatsNewToShow(localStorage, all, VERSION);
        if (entries.length > 0) setWhatsNew({ entries, all });
      },
      // Sin historial no hay novedades que enseñar; se verán en Ajustes › Acerca de.
      (e: unknown) => console.error("LightKilla: no se pudo leer el historial de cambios", e),
    );
  }, []);

  /* ---------------------------------------------------------- Avisos y demás */

  // El aviso breve se va solo: primero sale (150 ms, ver .toast.out) y luego se desmonta.
  useEffect(() => {
    if (!toast) return;
    // Con el foco dentro o el ratón moviéndose por él, espera: se iría justo al ir a pulsar su botón. Quieto
    // no cuenta: al pulsar «Descartar», el aviso sale debajo del ratón y no se iría.
    const held = (el: HTMLElement) =>
      el.matches(":focus-within") || (el.matches(":hover") && performance.now() - pointed.current < POINTED_MS);
    const leave = () => {
      if (toast.action && toastRef.current && held(toastRef.current)) t = setTimeout(leave, 1000);
      else setToastOut(true);
    };
    let t = setTimeout(leave, toast.action ? 6000 : 3500);
    return () => clearTimeout(t);
  }, [toast]);
  useEffect(() => {
    if (!toastOut) return;
    const t = setTimeout(() => setToast(null), 150);
    return () => clearTimeout(t);
  }, [toastOut]);
  // El de una lectura no quita el que haya, que puede ofrecer «Deshacer».
  useEffect(() => {
    if (toast || later === null) return;
    setLater(null);
    flash(later);
  }, [toast, later, flash]);

  // Con la ventana ya pintada y en reposo, se cargan Ajustes y el menú de tema: la primera vez
  // que se abran aparecen al momento, también sin pasar antes por su botón.
  useEffect(() => {
    if (!loaded) return;
    const t = setTimeout(() => {
      void loadSettings();
      void loadThemeMenu();
    }, 2000);
    return () => clearTimeout(t);
  }, [loaded]);

  const doing = closing ? "Aplicando… La ventana se cerrará al terminar" : "Aplicando…";
  const barMsg = busy ? doing : dirty ? "Tienes cambios sin aplicar" : null;
  // Barra de cambios: se anuncia al aparecer y cuando cambia su mensaje.
  useEffect(() => {
    if (barMsg) say(barMsg);
  }, [barMsg, say]);

  const themeName = theme === "system" ? "Sistema" : (getTheme(theme)?.name ?? theme);
  const preloadSettings = () => {
    void loadSettings();
  };
  const preloadThemeMenu = () => void loadThemeMenu();
  /** Cierra los avisos que haya, que lo taparían. Los que salgan con Ajustes abierto sí se ven. */
  const openSettings = (section?: SettingsSectionId) => {
    setToast(null);
    setFailures([]);
    setDismissed(stateRef.current.notices);
    setSettingsSection(section);
    setShowSettings(true);
  };

  const empty: ComponentProps<typeof LightCanvas>["empty"] = !loaded
    ? { text: "Buscando componentes…", busy: true }
    : hidden.length > 0
      ? { text: "Todas las luces están ocultas.", action: { label: "Abrir Ajustes", run: () => openSettings("luces") } }
      : {
          text: error ? "No se han podido buscar los componentes." : emptyText(state),
          seen: error ? [] : state.unsupported,
          action: { label: "Volver a buscar", run: reread, busy: rereading },
        };

  return (
    <div className={`app${barMsg ? " has-bar" : ""}${alerts.length > 0 ? " has-alert" : ""}`}>
      <header className="topbar">
        <div className="brand">
          <img className="logo" src="/logo.svg" alt="" draggable={false} />
          <h1>LightKilla</h1>
        </div>

        <nav
          ref={tabsRef}
          className="monitor-tabs"
          aria-label="Luces"
          // Vacía (arrancando) sería una franja que luego crece: no se pinta hasta tener pestañas.
          style={visible.length > 0 || ramCard ? undefined : { visibility: "hidden" }}
        >
          <span ref={tabInd} className="tab-ind" aria-hidden="true" />
          {visible.map((l) => {
            const off = isOff(l);
            const extra = twin(l);
            return (
              <button
                key={l.id}
                className={`tab ${l.id === selected ? "active" : ""} ${off ? "off" : ""}`}
                onClick={() => choose(l.id)}
                title={`${l.name} · ${l.device}, ${l.port} (${describe(l).toLowerCase()})`}
                aria-label={`${l.name}${extra ? ` ${extra}` : ""}${off ? ", apagada" : ""}`}
                aria-current={l.id === selected ? "true" : undefined}
              >
                <IconKind kind={l.kind} />
                <span className="tab-name">{l.name}</span>
                {extra && <span className="tab-port">{extra}</span>}
              </button>
            );
          })}
          {ramCard && (
            <button
              className={`tab ${selected === RAM_CARD ? "active" : ""}`}
              onClick={() => choose(RAM_CARD)}
              title={`${RAM_NAME} · ${ramCard}`}
              aria-label={RAM_NAME}
              aria-current={selected === RAM_CARD ? "true" : undefined}
            >
              <IconKind kind="ram" />
              <span className="tab-name">{RAM_NAME}</span>
            </button>
          )}
        </nav>

        <div className="actions">
          {showUpdatePill(updates.info) && (
            <button className="update-pill" onClick={() => openSettings("actualizaciones")} title="Ver en Ajustes">
              <span>Nueva versión v{updates.info!.latest} disponible</span>
            </button>
          )}
          <button
            className="auto-btn"
            // El segundo clic de un doble clic desharía el primero.
            onClick={(e) => e.detail <= 1 && (lightUp ? allOn : allOff)()}
            // Con la tecla mantenida se encenderían y apagarían sin parar.
            onKeyDown={(e) => e.repeat && e.key === "Enter" && e.preventDefault()}
            disabled={busy || state.lights.length === 0}
            title={lightUp ? "Encender todas las luces ahora, salvo las ocultas" : "Apagar todas las luces ahora, también las ocultas"}
            aria-label={lightUp ? "Encender todo" : "Apagar todo"}
          >
            {lightUp ? ICON_ON : ICON_OFF}
            {/* Ocupa siempre lo que el texto más largo: al cambiar, no se mueve el resto de la barra. */}
            <span className="auto-labels">
              <span className="auto-long">{lightUp ? "Encender todo" : "Apagar todo"}</span>
              <span className="auto-long" data-sizer aria-hidden="true">Encender todo</span>
              <span className="auto-short">{lightUp ? "Encender" : "Apagar"}</span>
              <span className="auto-short" data-sizer aria-hidden="true">Encender</span>
            </span>
          </button>
          <span className="sep" />
          {/* Solo icono: `data-tip` muestra el nombre también con el foco de teclado (el title
              solo sale al pasar el ratón). */}
          <button
            className="icon"
            onClick={undo}
            disabled={busy || !canUndo}
            title="Deshacer (Ctrl+Z)"
            aria-label="Deshacer"
            data-tip="Deshacer · Ctrl+Z"
          >
            {ICON_UNDO}
          </button>
          <span className="sep" />
          <BusyButton
            className="icon"
            onClick={reread}
            working={rereading}
            doing=""
            disabled={busy}
            title="Volver a leer los componentes (F5)"
            aria-label="Volver a leer los componentes"
            data-tip="Volver a leer los componentes · F5"
          >
            {ICON_REFRESH}
          </BusyButton>
          <span className="sep" />
          <button
            className="icon"
            onClick={() => setShowKeys(true)}
            title="Atajos de teclado"
            aria-label="Atajos de teclado"
            data-tip="Atajos de teclado"
          >
            {ICON_KEYBOARD}
          </button>
          <button
            ref={themeBtn}
            className="icon"
            onClick={() => setThemeMenu((v) => !v)}
            onPointerEnter={preloadThemeMenu}
            onFocus={preloadThemeMenu}
            title={`Tema: ${themeName}`}
            aria-label="Cambiar tema"
            aria-haspopup="menu"
            aria-expanded={themeMenu}
            data-tip={`Tema: ${themeName}`}
          >
            {theme === "system" ? ICON_AUTO : getTheme(theme)?.scheme === "light" ? <IconSun /> : <IconMoon />}
          </button>
          <button
            className="icon"
            onClick={() => openSettings()}
            onPointerEnter={preloadSettings}
            onFocus={preloadSettings}
            title="Ajustes"
            aria-label="Ajustes"
            data-tip="Ajustes"
          >
            {ICON_SETTINGS}
          </button>
        </div>
      </header>

      {/* Sin role="alert": lo anuncia la región viva de abajo (siempre montada). */}
      {error && (
        <div className="error">
          <span>{error}</span>
          <BusyButton onClick={reread} working={rereading} doing="Buscando…">
            Reintentar
          </BusyButton>
          <button className="ghost" onClick={() => setError(null)} aria-label="Cerrar aviso">
            ✕
          </button>
        </div>
      )}

      {/* Hasta la primera lectura no se pinta, salvo que tarde: el panel, que llega con ella,
          estrecharía el lienzo. */}
      {(loaded || slow) && (
        <main className="content" data-dir={dir} data-quick={quick ? "" : undefined}>
          <LightCanvas
            lights={visible}
            ramCard={ramCard}
            selected={selected}
            onSelect={choose}
            onToggle={toggle}
            empty={empty}
          />
          {current && original && (
            <LightPanel
              key={current.id}
              light={current}
              original={original}
              others={visible.length > 1}
              busy={busy}
              reading={reading}
              onChange={onPanelChange}
              onToggle={onPanelToggle}
              onCopy={copyToAll}
              onRename={rename}
              onNaming={setNaming}
              onHide={hide}
              onReapply={reapplySelected}
              onReadRam={reread}
            />
          )}
          {ramCard && selected === RAM_CARD && (
            <RamPanel ram={ram} unsupported={state.unsupported} reading={reading} busy={busy} onReadRam={reread} onDriverSite={driverSite} />
          )}
        </main>
      )}

      {barMsg && (
        <div className={`action-bar${busy ? " busy" : ""}`} role="region" aria-label={busy ? "Cambio en curso" : "Cambios sin aplicar"}>
          {busy && <i className="spinner" aria-hidden="true" />}
          <span>{barMsg}</span>
          {!busy && (
            <>
              <button onClick={discard} title="Descartar (Esc)">
                Descartar
              </button>
              <button className="primary" onClick={apply} title="Aplicar (Ctrl+Intro)">
                Aplicar cambios
              </button>
            </>
          )}
        </div>
      )}

      {/* Avisos visibles: los errores se quedan hasta cerrarlos; el resto se va solo. Los anuncia
          la región viva, no ellos (aparecen ya con su texto). */}
      {(alerts.length > 0 || toast) && (
        <div className="toasts">
          {alerts.map((a) => (
            <div key={a.key} className="toast error">
              <span>{a.text}</span>
              <button className="ghost toast-close" onClick={a.close} aria-label="Cerrar aviso" title="Cerrar aviso">
                ✕
              </button>
            </div>
          ))}
          {toast && (
            <div
              ref={toastRef}
              className={`toast${toastOut ? " out" : ""}`}
              onClick={() => setToastOut(true)}
              onPointerMove={() => {
                pointed.current = performance.now();
              }}
            >
              <span>{toast.msg}</span>
              {toast.action && (
                <button
                  className="toast-action"
                  title={toast.action.title}
                  onClick={(e) => {
                    e.stopPropagation();
                    setToastOut(true); // antes: puede enseñar otro
                    toast.action!.run();
                  }}
                >
                  {toast.action.label}
                </button>
              )}
            </div>
          )}
        </div>
      )}

      <div className="sr-only" role="status" aria-live="polite">
        {polite.text && <span key={polite.n}>{polite.text}</span>}
      </div>
      <div className="sr-only" role="alert">
        {assertive.text && <span key={assertive.n}>{assertive.text}</span>}
      </div>

      {whatsNew && (
        <Deferred onFail={(e) => dialogFailed(e, () => setWhatsNew(null))}>
          <WhatsNew
            mode="update"
            entries={whatsNew.entries}
            all={whatsNew.all}
            onClose={() => {
              markSeen(localStorage, VERSION);
              setWhatsNew(null);
            }}
          />
        </Deferred>
      )}

      {themeMenu && (
        <Deferred onFail={(e) => dialogFailed(e, () => setThemeMenu(false))}>
          <ThemeQuickMenu
            value={theme}
            onChange={setTheme}
            anchor={themeBtn.current}
            onClose={() => setThemeMenu(false)}
            onMore={() => openSettings("apariencia")}
          />
        </Deferred>
      )}

      {showKeys && (
        <Deferred onFail={(e) => dialogFailed(e, () => setShowKeys(false))}>
          <ShortcutsDialog onClose={() => setShowKeys(false)} />
        </Deferred>
      )}

      {showSettings && (
        <Deferred onFail={(e) => dialogFailed(e, () => setShowSettings(false))}>
          <SettingsDialog
            onClose={() => setShowSettings(false)}
            initialSection={settingsSection}
            hidden={hidden}
            ram={ram}
            unsupported={state.unsupported}
            reading={reading}
            busy={busy}
            onShow={(id) => void setHidden(id, false)}
            onReadRam={reread}
            onDriverSite={driverSite}
            updates={updates}
            loadChangelog={loadChangelog}
            onError={(text) => fail([text])}
          />
        </Deferred>
      )}
    </div>
  );
}
