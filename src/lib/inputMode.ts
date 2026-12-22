/**
 * Modalidad de entrada: si lo último fue el teclado, la raíz (<html>) lleva la clase `kbd-nav`.
 * Una tecla la pone (salvo los modificadores solos: Ctrl para no enganchar, Mayús+clic) y
 * pulsar con el puntero la quita (no antes de KBD_SETTLE_MS tras la última tecla). Con ella, los cambios de selección y de apartado son
 * inmediatos: el CSS (App.css, dialogs.css, anime.css) anula su coreografía y
 * useSlidingIndicator coloca la pastilla sin deslizarla. Con el ratón se conserva el movimiento.
 */

export const KBD_NAV = "kbd-nav";

/**
 * Lo que tarda la coreografía más larga que anula `kbd-nav` (panel escalonado y entrada de
 * Anime, ~450 ms), con margen. Un clic antes no quita la marca en el acto: esas animaciones
 * siguen existiendo con duración 0 y, al recuperar la suya, revivirían a medias (el panel
 * volvería a aparecer desde transparente). La marca se quita cuando ya habrían terminado.
 */
export const KBD_SETTLE_MS = 600;

const MODIFIERS = new Set([
  "Shift", "Control", "Alt", "AltGraph", "Meta", "OS", "Super", "Hyper", "Fn", "FnLock",
  "CapsLock", "NumLock", "ScrollLock", "Symbol", "SymbolLock",
]);

export function isModifierKey(key: string): boolean {
  return MODIFIERS.has(key);
}

type ClassRoot = { classList: { add(c: string): void; remove(c: string): void; contains(c: string): boolean } };
type Listener = (e: { key?: string }) => void;
type Clock = {
  now(): number;
  schedule(fn: () => void, ms: number): unknown;
  cancel(handle: unknown): void;
};
const realClock: Clock = {
  now: () => performance.now(),
  schedule: (fn, ms) => setTimeout(fn, ms),
  cancel: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

type EventSource = {
  addEventListener(type: string, fn: Listener, capture: boolean): void;
  removeEventListener(type: string, fn: Listener, capture: boolean): void;
};

const doc = () => (globalThis as { document?: { documentElement?: ClassRoot } }).document;

/** Empieza a seguir la modalidad; devuelve la función que deja de hacerlo. Escucha en captura
 *  para marcar la raíz antes de que React atienda la tecla o el clic. */
export function trackInputMode(
  target: EventSource | undefined = (globalThis as { window?: EventSource }).window,
  root: ClassRoot | undefined = doc()?.documentElement,
  clock: Clock = realClock,
): () => void {
  if (!target || !root) return () => {};
  let lastKey = -Infinity;
  let pending: unknown;
  const unmark = () => {
    pending = undefined;
    root.classList.remove(KBD_NAV);
  };
  const onKey: Listener = (e) => {
    if (isModifierKey(e.key ?? "")) return;
    root.classList.add(KBD_NAV);
    lastKey = clock.now();
    if (pending !== undefined) clock.cancel(pending);
    pending = undefined;
  };
  const onPointer: Listener = () => {
    const left = lastKey + KBD_SETTLE_MS - clock.now();
    if (left <= 0) return unmark();
    if (pending === undefined) pending = clock.schedule(unmark, left);
  };
  target.addEventListener("keydown", onKey, true);
  target.addEventListener("pointerdown", onPointer, true);
  return () => {
    if (pending !== undefined) clock.cancel(pending);
    target.removeEventListener("keydown", onKey, true);
    target.removeEventListener("pointerdown", onPointer, true);
  };
}

/** ¿El cambio en curso viene del teclado? */
export function keyboardDriven(root: ClassRoot | undefined = doc()?.documentElement): boolean {
  return root?.classList.contains(KBD_NAV) ?? false;
}
