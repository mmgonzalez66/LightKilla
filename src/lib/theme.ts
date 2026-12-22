/** Tema de la interfaz: "system" sigue al tema del escritorio (GTK). */
import { useSyncExternalStore } from "react";
import { fadeThemeChange } from "./motion.ts";
import { COLOR_TOKENS, DEFAULT_DARK, DEFAULT_LIGHT, getTheme, isThemeId, type ThemeDef, type ThemeId } from "./themes.ts";

export type ThemeChoice = "system" | ThemeId;

const KEY = "lightkilla.theme";
const MIGRATED_KEY = "lightkilla.themeMigrated";
let mql: MediaQueryList | undefined;
const media = () => (mql ??= window.matchMedia("(prefers-color-scheme: dark)"));

export function storedTheme(): ThemeChoice {
  let t = localStorage.getItem(KEY);
  // Migración única: "medianoche" venía de la migración automática de "dark" (0.4.3).
  if (localStorage.getItem(MIGRATED_KEY) !== "2") {
    if (t === "medianoche") {
      t = "grafito";
      localStorage.setItem(KEY, t);
    }
    localStorage.setItem(MIGRATED_KEY, "2");
  }
  if (t === "dark") return DEFAULT_DARK;
  if (t === "light") return DEFAULT_LIGHT;
  return t && isThemeId(t) ? t : "system";
}

export function resolveTheme(choice: ThemeChoice, prefersDark: boolean): ThemeDef {
  const def = choice === "system" ? undefined : getTheme(choice);
  return def ?? (getTheme(prefersDark ? DEFAULT_DARK : DEFAULT_LIGHT) as ThemeDef);
}

/** Último tema pintado: no repetir el fundido si se vuelve a pedir el mismo. */
let applied: ThemeChoice | undefined;

/** Aplica el tema al documento (también se llama antes del primer render). */
export function applyTheme(choice: ThemeChoice, animate = false) {
  if (!animate) paintTheme(choice);
  else if (choice !== applied) fadeThemeChange(() => paintTheme(choice));
}

function paintTheme(choice: ThemeChoice) {
  applied = choice;
  const def = resolveTheme(choice, media().matches);
  const root = document.documentElement;
  root.dataset.theme = def.id;
  root.dataset.scheme = def.scheme;
  if (def.decor) root.dataset.decor = def.decor;
  else delete root.dataset.decor;
  root.style.colorScheme = def.scheme;
  for (const k of COLOR_TOKENS) root.style.setProperty(`--${k}`, def.tokens[k]);
}

/* Tema elegido, compartido por todos los useTheme (barra superior y Ajustes): se lee una vez
   de localStorage, se escucha una sola vez el tema del escritorio y abrir Ajustes no repinta
   ni vuelve a guardar nada. */
let current: ThemeChoice | undefined;
const subs = new Set<() => void>();
const snapshot = () => (current ??= storedTheme());
const onSystemChange = () => {
  if (snapshot() === "system") applyTheme("system");
};

function subscribe(cb: () => void) {
  subs.add(cb);
  if (subs.size === 1) media().addEventListener("change", onSystemChange);
  return () => {
    subs.delete(cb);
    if (subs.size === 0) media().removeEventListener("change", onSystemChange);
  };
}

/** Cambia el tema (con fundido), lo guarda y avisa a todos los useTheme. */
export function setTheme(t: ThemeChoice) {
  if (t === snapshot()) return;
  current = t;
  localStorage.setItem(KEY, t);
  applyTheme(t, true);
  subs.forEach((cb) => cb());
}

export function useTheme() {
  return [useSyncExternalStore(subscribe, snapshot), setTheme] as const;
}
