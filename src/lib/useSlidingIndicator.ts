import { type RefObject, useLayoutEffect, useRef } from "react";
import { keyboardDriven } from "./inputMode.ts";

/**
 * Indicador deslizante de un grupo de pestañas: coloca un elemento (la "pastilla") bajo la
 * pestaña activa y, al cambiar de pestaña, lo desliza hasta la nueva.
 *
 * Escribe directamente en el DOM, sin renders de React. Solo se anima `transform` (FLIP: el
 * tamaño final se fija en seco y la pastilla parte, escalada, de donde se ve ahora): así lo
 * compone la GPU. Animar `width` obligaría a WebKitGTK a recalcular en el hilo principal cada
 * fotograma, a la mitad de fotogramas por segundo.
 *
 * El contenedor debe ser el `offsetParent` de las pestañas (position: relative) y la pastilla
 * llevar `transform-origin: 0 0`. Solo se anima el cambio de pestaña (clase `ready` con la
 * transición) hecho con el puntero; la primera colocación, los reajustes por tamaño (ventana,
 * fuentes, tema) y los cambios con el teclado (`kbd-nav`, ver inputMode.ts) son inmediatos.
 *
 * Además marca el contenedor con `overflowing` cuando las pestañas no caben: el CSS solo lo
 * hace desplazable entonces, porque dentro de un contenedor con scroll WebKitGTK tampoco
 * anima la pastilla en la GPU. En ese caso desplaza lo justo para que se vea la pestaña activa
 * y marca con `fade-l` / `fade-r` los bordes por los que quedan más pestañas (el CSS los
 * desvanece: sin barra de desplazamiento visible, es la pista de que hay más).
 *
 * @param active  identificador de la pestaña activa (vuelve a colocar al cambiar)
 * @param layout  cualquier valor que cambie cuando cambian las pestañas (alta, baja, nombre)
 */
export function useSlidingIndicator<T extends HTMLElement>(
  container: RefObject<HTMLElement | null>,
  active: unknown,
  layout: unknown = null,
  selector = '[aria-selected="true"], .active',
) {
  const ind = useRef<T>(null);
  const last = useRef("");
  useLayoutEffect(() => {
    const box = container.current;
    const el = ind.current;
    if (!box || !el) return;
    const wide = () => box.scrollWidth > box.clientWidth + 1;
    const edges = () => {
      const over = wide();
      box.classList.toggle("fade-l", over && box.scrollLeft > 1);
      box.classList.toggle("fade-r", over && box.scrollLeft + box.clientWidth < box.scrollWidth - 1);
    };
    /** Desplaza lo justo para ver la pestaña entera, fuera del tramo desvanecido del borde. */
    const reveal = (t: HTMLElement) => {
      if (!wide()) return;
      const fade = 28;
      const left = t.offsetLeft - fade;
      const right = t.offsetLeft + t.offsetWidth + fade - box.clientWidth;
      if (box.scrollLeft > left) box.scrollLeft = Math.max(0, left);
      else if (box.scrollLeft < right) box.scrollLeft = right;
    };
    const place = (animate: boolean) => {
      box.classList.toggle(
        "overflowing",
        box.scrollWidth > box.clientWidth + 1 || box.scrollHeight > box.clientHeight + 1,
      );
      const t = box.querySelector<HTMLElement>(selector);
      if (!t) {
        el.style.opacity = "0";
        last.current = "";
        edges();
        return;
      }
      reveal(t);
      edges();
      const x = t.offsetLeft;
      const y = t.offsetTop;
      const w = t.offsetWidth;
      const h = t.offsetHeight;
      const sig = `${x},${y},${w},${h}`;
      if (sig === last.current) return;
      const moving = animate && last.current !== "" && w > 0 && h > 0;
      last.current = sig;
      el.style.opacity = "";
      if (!moving) {
        el.classList.remove("ready");
        el.style.width = `${w}px`;
        el.style.height = `${h}px`;
        el.style.transform = `translate(${x}px, ${y}px)`;
        return;
      }
      // Punto de partida: lo que se ve ahora (también a mitad de un deslizamiento anterior).
      const from = el.getBoundingClientRect();
      const b = box.getBoundingClientRect();
      const fx = from.left - b.left - box.clientLeft + box.scrollLeft;
      const fy = from.top - b.top - box.clientTop + box.scrollTop;
      el.classList.remove("ready");
      el.style.width = `${w}px`;
      el.style.height = `${h}px`;
      el.style.transform = `translate(${fx}px, ${fy}px) scale(${from.width / w}, ${from.height / h})`;
      void el.offsetWidth; // fija el punto de partida antes de activar la transición
      el.classList.add("ready");
      el.style.transform = `translate(${x}px, ${y}px)`;
    };
    place(!keyboardDriven());
    const ro = new ResizeObserver(() => place(false));
    ro.observe(box);
    for (const c of box.children) if (c !== el) ro.observe(c);
    box.addEventListener("scroll", edges, { passive: true });
    // La pestaña que recibe el foco con Tab también se ve entera: WebKitGTK no desplaza el
    // contenedor hasta ella y se quedaba medio tapada bajo el borde desvanecido.
    const onFocus = (e: FocusEvent) => {
      if (e.target instanceof HTMLElement && e.target !== box) reveal(e.target);
    };
    box.addEventListener("focusin", onFocus);
    return () => {
      ro.disconnect();
      box.removeEventListener("scroll", edges);
      box.removeEventListener("focusin", onFocus);
    };
  }, [container, active, layout, selector]);
  return ind;
}
