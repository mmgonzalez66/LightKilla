import { type MouseEvent, type PointerEvent, useEffect, useRef, useState } from "react";

/** Lo que lleva el fondo de un diálogo: lo cierra un clic que empieza y acaba en él. Si se selecciona texto
 *  del diálogo y se suelta fuera, el clic también le llega. */
export function useBackdrop(onClose: () => void) {
  const pressed = useRef(false);
  return {
    onPointerDown: (e: PointerEvent) => {
      pressed.current = e.target === e.currentTarget;
    },
    onClick: (e: MouseEvent) => {
      if (pressed.current && e.target === e.currentTarget) onClose();
    },
  };
}

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex="-1"])';

const focusables = (root: Element | null) =>
  root ? [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((i) => i.offsetParent !== null) : [];

/** Pila de diálogos abiertos: solo el de arriba atiende el teclado. */
const open: symbol[] = [];

/** Dónde dejar el foco al cerrar si el elemento anterior ya no existe: la pantalla
 *  seleccionada (su tarjeta y, sin lienzo, su pestaña) o, si no hay ninguna, el botón que
 *  sale en su lugar. */
export function focusSelectedMonitor(options?: FocusOptions) {
  (document.querySelector<HTMLElement>(".monitor.selected") ??
    document.querySelector<HTMLElement>(".monitor-tabs .tab.active") ??
    document.querySelector<HTMLElement>(".canvas-empty button"))?.focus(options);
}

/** Enfoca lo primero útil del diálogo: el botón marcado o el principal (si se pueden
 *  usar), si no el primer control y, sin controles, el propio diálogo. */
export function focusInitial(el: HTMLElement) {
  const target =
    el.querySelector<HTMLElement>("[autofocus]:not(:disabled), .primary:not(:disabled)") ??
    el.querySelector<HTMLElement>(FOCUSABLE);
  if (target) return target.focus();
  if (!el.hasAttribute("tabindex")) el.tabIndex = -1;
  el.focus();
}

/** Diálogo accesible: al abrir enfoca lo primero útil (`focusInitial`) si el foco no está ya
 *  dentro (p. ej. por `autoFocus`), atrapa el foco, cierra
 *  con Esc solo el de arriba de la pila (sin propagar a los de debajo) y al cerrar devuelve el
 *  foco al elemento anterior o, si ya no existe, a la pantalla seleccionada. Devuelve la ref
 *  que hay que poner en el contenedor del diálogo. */
export function useDialog<T extends HTMLElement>(onClose: () => void) {
  const ref = useRef<T>(null);
  const close = useRef(onClose);
  close.current = onClose;
  // El foco anterior se toma al renderizar: React aplica `autoFocus` antes que los efectos,
  // y entonces el "anterior" sería el botón del propio diálogo (se perdía el foco al cerrar).
  const [prev] = useState(() => document.activeElement as HTMLElement | null);

  useEffect(() => {
    const el = ref.current;
    // Segunda opción: lo enfocado al montar, si está fuera del diálogo. Cubre un diálogo
    // abierto desde un menú que se cierra a la vez (el menú ya devolvió el foco a su botón).
    const atMount = el?.contains(document.activeElement) ? null : (document.activeElement as HTMLElement | null);
    if (el && !el.contains(document.activeElement)) focusInitial(el);
    const id = Symbol();
    open.push(id);
    const onKey = (e: KeyboardEvent) => {
      if (open[open.length - 1] !== id) return;
      if (e.key === "Escape") {
        e.stopPropagation();
        e.preventDefault();
        close.current();
      } else if (e.key === "Tab" && el) {
        // Los avisos se ven por encima: tras el último control del diálogo, el Tab pasa por ellos.
        const groups = [focusables(el), focusables(document.querySelector(".toasts"))].filter((g) => g.length > 0);
        const at = document.activeElement as HTMLElement;
        const mine = groups.findIndex((g) => g.includes(at));
        const next = groups[(mine + (e.shiftKey ? groups.length - 1 : 1)) % groups.length];
        let to: HTMLElement | undefined;
        if (mine < 0) to = el.contains(at) ? undefined : groups[0]?.[0];
        else if (e.shiftKey && at === groups[mine][0]) to = next[next.length - 1];
        else if (!e.shiftKey && at === groups[mine][groups[mine].length - 1]) to = next[0];
        if (!to) return;
        e.preventDefault();
        to.focus();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      open.splice(open.indexOf(id), 1);
      window.removeEventListener("keydown", onKey, true);
      const back = [prev, atMount].find((p) => p?.isConnected && p !== document.body);
      if (back) back.focus();
      else focusSelectedMonitor();
    };
  }, [prev]);

  return ref;
}
