/** Estilo de interfaz: "vision" (placas finas sobre un escenario abierto; la luz elegida se enciende), "anime" (fondos pintados en la paleta de cada tema, que también muestran las pantallas) o "clasico" (diseño original). */
import { useSyncExternalStore } from "react";
import { fadeThemeChange } from "./motion.ts";

export type UiStyle = "vision" | "anime" | "clasico";
export interface UiStyleDef { id: UiStyle; name: string; description: string }

export const UI_STYLES: readonly UiStyleDef[] = [
  { id: "vision", name: "Vision", description: "Placas finas sobre un escenario abierto; la luz elegida se enciende." },
  { id: "anime", name: "Anime", description: "Fondos pintados como los de una película de animación, en la paleta de cada tema." },
  { id: "clasico", name: "Clásico", description: "El diseño original, plano y compacto." },
];

export const DEFAULT_UI_STYLE: UiStyle = "anime";
export const UI_STYLE_KEY = "lightkilla.uiStyle";

export function normalizeUiStyle(v: unknown): UiStyle {
  if (typeof v !== "string") return DEFAULT_UI_STYLE;
  const s = v.trim().toLowerCase();
  if (s === "vision" || s === "anime") return s;
  if (s === "clasico" || s === "clásico" || s === "classic") return "clasico";
  return DEFAULT_UI_STYLE;
}

export function storedUiStyle(): UiStyle {
  try {
    return normalizeUiStyle(localStorage.getItem(UI_STYLE_KEY));
  } catch {
    return DEFAULT_UI_STYLE;
  }
}

export function applyUiStyle(s: UiStyle): void {
  document.documentElement.dataset.ui = s;
}

/* Estilo elegido, compartido por todos los useUiStyle: se lee una vez de
   localStorage y abrir Ajustes no vuelve a aplicarlo. El primer pase lo pinta main.tsx. */
let current: UiStyle | undefined;
const subs = new Set<() => void>();
const snapshot = () => (current ??= storedUiStyle());
const subscribe = (cb: () => void) => {
  subs.add(cb);
  return () => void subs.delete(cb);
};

/** Cambia el estilo (con fundido), lo guarda si hay almacenamiento y avisa a todos. */
export function setUiStyle(s: UiStyle): void {
  if (s === snapshot()) return;
  current = s;
  try {
    localStorage.setItem(UI_STYLE_KEY, s);
  } catch {
    /* sin almacenamiento: solo en memoria */
  }
  if (document.documentElement.dataset.ui === s) applyUiStyle(s);
  else fadeThemeChange(() => applyUiStyle(s));
  subs.forEach((cb) => cb());
}

export function useUiStyle(): [UiStyle, (s: UiStyle) => void] {
  return [useSyncExternalStore(subscribe, snapshot), setUiStyle];
}
