import type { KeyboardEvent } from "react";

/** Lo que hace falta de un elemento para decidir a dónde van las flechas. */
export interface FocusTarget {
  tagName: string;
  closest(selector: string): unknown;
}

/** ¿Deben las flechas mover la pantalla seleccionada? */
export function arrowsMoveMonitor(el: FocusTarget | null): boolean {
  if (!el || el.tagName === "BODY" || el.tagName === "HTML") return true;
  if (/^(INPUT|SELECT|TEXTAREA)$/.test(el.tagName)) return false;
  // Otros controles (botones, radios, pestañas, «Información del monitor»…) usan las
  // flechas a su manera o no las usan: moverían la pantalla sin querer.
  return el.closest(".monitor, .canvas") != null;
}

/** Índice de la opción a la que llevan las flechas (o Inicio/Fin) en un grupo de radios. */
export function radioStep(key: string, index: number, count: number, enabled?: boolean[]): number | null {
  const ok = (i: number) => enabled?.[i] !== false;
  const walk = (from: number, dir: 1 | -1) => {
    for (let n = 1; n < count; n++) {
      const i = (((from + dir * n) % count) + count) % count;
      if (ok(i)) return i;
    }
    return null;
  };
  let next: number | null;
  switch (key) {
    case "ArrowRight":
    case "ArrowDown":
      next = walk(index, 1);
      break;
    case "ArrowLeft":
    case "ArrowUp":
      next = walk(index, -1);
      break;
    case "Home":
      next = ok(0) ? 0 : walk(0, 1);
      break;
    case "End":
      next = ok(count - 1) ? count - 1 : walk(count - 1, -1);
      break;
    default:
      return null;
  }
  return next === index ? null : next;
}

/** Flechas, Inicio y Fin en un grupo de radios (`role="radiogroup"`): elige la opción y le
 *  pasa el foco, como un grupo de radios nativo. `enabled[i]` dice si se puede elegir. */
export function onRadioKey(
  e: KeyboardEvent<HTMLElement>,
  index: number,
  enabled: boolean[],
  select: (i: number) => void,
) {
  const next = radioStep(e.key, index, enabled.length, enabled);
  if (next === null) return;
  e.preventDefault();
  select(next);
  e.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus();
}

/** ¿Elige esta tecla la tarjeta enfocada? Solo Intro o Espacio sin modificadores: con Ctrl,
 *  Intro es «Aplicar» (atajo global) y no debe quedarse en la tarjeta. */
export function selectsTile(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean }): boolean {
  return (e.key === "Enter" || e.key === " ") && !e.ctrlKey && !e.metaKey && !e.altKey;
}

/** ¿Recarga esta tecla la página? En WebView2, F5 y Ctrl+R; con Alt Gr, que también lleva Ctrl, no. */
export function reloadsPage(e: { key: string; ctrlKey: boolean; altKey: boolean }): boolean {
  return e.key === "F5" || (e.ctrlKey && !e.altKey && e.key.toLowerCase() === "r");
}

/** ¿Se escribe en él? */
export function isTextField(el: { tagName: string; type?: string } | null): boolean {
  return el?.tagName === "INPUT" && el.type === "text";
}
