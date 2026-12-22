/** Utilidades de movimiento: respeta `prefers-reduced-motion`. */

export function prefersReducedMotion(): boolean {
  try {
    return typeof globalThis.matchMedia === "function"
      ? globalThis.matchMedia("(prefers-reduced-motion: reduce)").matches
      : false;
  } catch {
    return false;
  }
}

/** Duración del fundido de tema (ms): la de la animación del velo y la de su retirada. */
export const THEME_VEIL_MS = 240;
/** Clase de la raíz mientras dura el fundido: sin transiciones (theme.css), para que los
 *  colores del cuerpo, los botones y los campos cambien en seco bajo el velo en vez de
 *  transicionar uno a uno. */
export const THEME_SWAP = "theme-swap";

type Veil = { remove(): void };
type ClassRoot = { classList: { add(c: string): void; remove(c: string): void } };

/** Termina ya el fundido en curso (si lo hay): cancela su temporizador y quita velo y marca. */
let finish: (() => void) | undefined;

/**
 * Velo del fundido de tema: una capa fija a toda la ventana, sin eventos de puntero, con el
 * fondo (`--bg`) del tema que se va. Se pone antes de pintar el tema nuevo y en CSS
 * (`.theme-veil`, theme.css) solo anima su opacidad hacia 0, que compone la GPU: cambiar de
 * tema cuesta casi lo mismo que cambiar los colores en seco, sin cientos de transiciones.
 * Sin documento o sin `--bg` legible devuelve `undefined` (cambio inmediato).
 */
export function themeVeil(
  ms: number,
  doc: Document | undefined = (globalThis as { document?: Document }).document,
): Veil | undefined {
  const bg = doc?.body && doc.defaultView?.getComputedStyle(doc.documentElement).getPropertyValue("--bg").trim();
  if (!doc?.body || !bg) return undefined;
  const el = doc.createElement("div");
  el.className = "theme-veil";
  el.setAttribute("aria-hidden", "true");
  el.style.background = bg;
  el.style.animationDuration = `${ms}ms`;
  doc.body.append(el);
  return el;
}

/**
 * Ejecuta `update` una sola vez, de forma síncrona. Antes, si hay movimiento, cubre la ventana
 * con el velo del tema anterior (`themeVeil`) y marca la raíz con `THEME_SWAP`; al acabar el
 * fundido quita las dos cosas (sin View Transitions: abortan WebKitGTK).
 */
export function fadeThemeChange(
  update: () => void,
  opts: {
    reduced?: boolean;
    root?: ClassRoot;
    veil?: (ms: number) => Veil | undefined;
    duration?: number;
    schedule?: (fn: () => void, ms: number) => unknown;
    cancel?: (handle: unknown) => void;
  } = {},
): void {
  const reduced = opts.reduced ?? prefersReducedMotion();
  if (reduced) {
    update();
    return;
  }
  const root =
    opts.root ?? (globalThis as { document?: { documentElement?: ClassRoot } }).document?.documentElement;
  const ms = opts.duration ?? THEME_VEIL_MS;
  const schedule = opts.schedule ?? ((fn, t) => setTimeout(fn, t));
  const cancel = opts.cancel ?? ((h) => clearTimeout(h as ReturnType<typeof setTimeout>));
  // Un cambio a mitad del anterior: fuera el velo viejo, que el nuevo parta del tema visible.
  finish?.();
  const veil = (opts.veil ?? themeVeil)(ms);
  if (!veil) {
    update();
    return;
  }
  root?.classList.add(THEME_SWAP);
  const done = () => {
    finish = undefined;
    veil.remove();
    root?.classList.remove(THEME_SWAP);
  };
  try {
    update();
  } finally {
    const handle = schedule(done, ms);
    finish = () => {
      cancel(handle);
      done();
    };
  }
}
