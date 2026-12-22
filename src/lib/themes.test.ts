// Pruebas del sistema de temas: pnpm test:ui
const results = { fail: 0 };
const check = (ok: boolean, msg: string, detail = "") => {
  console.log(ok ? "ok  " : "FAIL", msg, ok ? "" : detail);
  if (!ok) { results.fail++; process.exitCode = 1; }
};

// Stubs mínimos antes de importar theme.ts (puede tocar window/document/localStorage).
const store = new Map<string, string>();
const ls = {
  getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
  setItem: (k: string, v: string) => void store.set(k, String(v)),
  removeItem: (k: string) => void store.delete(k),
  clear: () => store.clear(),
};
const def = (k: string, v: unknown) => Object.defineProperty(globalThis, k, { value: v, configurable: true, writable: true });
def("localStorage", ls);
def("window", { matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }), addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; } });
def("document", { documentElement: { dataset: {}, style: { setProperty() {}, removeProperty() {} } } });

const T = await import("./themes.ts");
const { THEMES, COLOR_TOKENS, CATEGORY_LABEL, getTheme, themeVars, contrast, DEFAULT_DARK, DEFAULT_LIGHT } = T;

// Identidad y textos
const ids = THEMES.map((t) => t.id);
check(THEMES.length > 0, "hay temas");
check(new Set(ids).size === ids.length, "ids únicos");
for (const t of THEMES) {
  check(typeof t.name === "string" && t.name.trim().length > 0, `${t.id}: nombre no vacío`);
  check(typeof t.description === "string" && t.description.trim().length > 0, `${t.id}: descripción no vacía`);
  check(t.scheme === "dark" || t.scheme === "light", `${t.id}: scheme válido`);
  check(getTheme(t.id) === t, `${t.id}: getTheme lo encuentra`);
}
check(getTheme("no-existe") === undefined, "getTheme desconocido -> undefined");

// Tokens
for (const t of THEMES) {
  const missing = COLOR_TOKENS.filter((k) => typeof t.tokens[k] !== "string" || t.tokens[k].trim() === "");
  check(missing.length === 0, `${t.id}: define todos los tokens`, `faltan: ${missing.join(", ")}`);
  const v = themeVars(t);
  const keys = Object.keys(v);
  check(keys.length > 0 && keys.every((k) => k.startsWith("--")), `${t.id}: themeVars con prefijo --`);
  check(COLOR_TOKENS.every((k) => ("--" + k) in v), `${t.id}: themeVars incluye "--"+token`);
}

// Categorías
const cats = Object.keys(CATEGORY_LABEL);
check(["clasicos", "anime", "series", "juegos"].every((c) => cats.includes(c)), "CATEGORY_LABEL con las 4 categorías");
check(Object.values(CATEGORY_LABEL).every((l) => l.trim().length > 0), "etiquetas de categoría no vacías");
check(THEMES.every((t) => cats.includes(t.category)), "categorías de temas válidas");
for (const c of cats) check(THEMES.some((t) => t.category === c), `categoría ${c} no vacía`);

// Valores por defecto
check(getTheme(DEFAULT_DARK)?.scheme === "dark", "DEFAULT_DARK existe y es oscuro");
check(getTheme(DEFAULT_LIGHT)?.scheme === "light", "DEFAULT_LIGHT existe y es claro");
check(DEFAULT_DARK === "grafito" && DEFAULT_LIGHT === "claro", "ids por defecto grafito/claro");
check(DEFAULT_DARK === "grafito", "DEFAULT_DARK === grafito");
check(getTheme("grafito")?.scheme === "dark", "grafito existe y es oscuro");
check(getTheme("grafito")?.category === "clasicos", "grafito es de categoría clasicos");
check(THEMES[0].id === "grafito", "grafito es el primero de THEMES");
check(getTheme("medianoche")?.scheme === "dark", "medianoche sigue existiendo y es oscuro");

// contrast()
const near = (a: number, b: number, e = 0.02) => Math.abs(a - b) <= e;
check(near(contrast("#000000", "#ffffff"), 21, 0.001), "contrast negro/blanco = 21", String(contrast("#000000", "#ffffff")));
check(near(contrast("#000", "#fff"), 21, 0.001), "contrast #000/#fff (abreviado) = 21");
check(near(contrast("#336699", "#336699"), 1, 0.001), "contrast mismo color = 1");
check(near(contrast("#777777", "#ffffff"), 4.48), "contrast #777 vs blanco ≈ 4.48", String(contrast("#777777", "#ffffff")));
check(near(contrast("#fff", "#777"), contrast("#777", "#fff"), 1e-9), "contrast simétrico");

// WCAG por tema
const hex = (s: string) => /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(s.trim());
// Fondos opacos sobre los que hay texto: --muted y --text-2 se usan en letra de 10-13 px,
// así que piden 4,5:1 (no el 3:1 de texto grande) sobre todos ellos.
const fondos = ["bg", "bg-canvas", "surface", "surface-2", "surface-3"];
const pairs: [string, string, number][] = [
  ["text", "bg", 4.5], ["text", "surface", 4.5],
  ...fondos.flatMap((f): [string, string, number][] => [["text-2", f, 4.5], ["muted", f, 4.5]]),
  // Texto del botón primario: en reposo, al pasar por encima y en el final del degradado de Vision.
  ["accent-fg", "accent", 4.5], ["accent-fg", "accent-hover", 4.5], ["accent-fg", "accent-2", 4.5],
  // Anillo de foco opaco (WCAG 1.4.11): 3:1 frente a lo que lo rodea.
  ...fondos.map((f): [string, string, number] => ["focus-ring", f, 3]),
  ["danger", "surface", 3], ["success", "surface", 3], ["warning", "surface", 3],
];
for (const t of THEMES) {
  for (const [a, b, min] of pairs) {
    const va = t.tokens[a], vb = t.tokens[b];
    if (!va || !vb) { check(false, `${t.id}: define ${a} y ${b}`); continue; }
    if (!hex(va) || !hex(vb)) continue; // degradado/sombra: se omite
    const r = contrast(va, vb);
    check(r >= min, `${t.id}: ${a} sobre ${b} >= ${min}`, `(${va} / ${vb} = ${r.toFixed(2)})`);
  }
}

// Chip «Activo»: --success sobre --success-soft (translúcido), compuesto encima de la superficie.
function over(top: string, base: string): string {
  const rgbaRe = /^rgba\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)[,\s/]+([\d.]+)\s*\)$/i;
  const m = top.trim().match(rgbaRe);
  if (!m) return top; // opaco: tapa la base
  if (!hex(base)) throw new Error(`Base no opaca: ${base}`);
  const a = Number(m[4]);
  const h = base.trim().length === 4 ? [...base.trim().slice(1)].map((x) => x + x).join("") : base.trim().slice(1);
  const b = [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16));
  const c = [1, 2, 3].map((i, j) => Math.round(Number(m[i]) * a + b[j] * (1 - a)));
  return "#" + c.map((v) => v.toString(16).padStart(2, "0")).join("");
}
check(over("rgba(0, 0, 0, .5)", "#ffffff") === "#808080", "over: negro al 50 % sobre blanco = #808080", over("rgba(0, 0, 0, .5)", "#ffffff"));
// Pantalla encendida de Vision: el texto (--accent-fg) va sobre el acento con el destello
// (--glint, translúcido) encima. El destello tiene que alejar el fondo del color del texto.
for (const t of THEMES) {
  for (const f of ["accent", "accent-2"]) {
    const lit = over(t.tokens["glint"], t.tokens[f]);
    const r = contrast(t.tokens["accent-fg"], lit), base = contrast(t.tokens["accent-fg"], t.tokens[f]);
    check(r >= 4.5 && r >= base, `${t.id}: accent-fg sobre ${f} con destello >= 4.5 y no baja`, `(${lit} = ${r.toFixed(2)}, sin destello ${base.toFixed(2)})`);
  }
}
// En la pantalla enfocada, el contorno de foco ocupa los píxeles del halo de selección.
for (const t of THEMES) {
  const halo = over(t.tokens["accent-ring"], t.tokens["bg-canvas"]);
  const r = contrast(t.tokens["focus-ring"], halo);
  check(r >= 3, `${t.id}: focus-ring frente al halo de selección >= 3`, `(${t.tokens["focus-ring"]} / ${halo} = ${r.toFixed(2)})`);
}
for (const t of THEMES) {
  for (const f of ["surface", "surface-2"]) {
    const fondo = over(t.tokens["success-soft"], t.tokens[f]);
    const r = contrast(t.tokens.success, fondo);
    check(r >= 4.5, `${t.id}: success sobre success-soft (encima de ${f}) >= 4.5`, `(${t.tokens.success} / ${fondo} = ${r.toFixed(2)})`);
  }
}

// grafito: tokens neutros (saturación HSL <= 0.05) salvo danger/success/warning
const colorRe = /^(#([0-9a-f]{3}|[0-9a-f]{6})|rgba?\([^)]*\))$/i;
function toRgb(s: string): [number, number, number] | null {
  const v = s.trim();
  if (!colorRe.test(v)) return null;
  if (v[0] === "#") {
    const h = v.length === 4 ? [...v.slice(1)].map((c) => c + c).join("") : v.slice(1);
    return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
  }
  const n = v.slice(v.indexOf("(") + 1, -1).split(/[,\s/]+/).filter(Boolean).slice(0, 3).map(Number);
  return n.length === 3 && n.every((x) => Number.isFinite(x)) ? (n as [number, number, number]) : null;
}
function hslSaturation([r, g, b]: [number, number, number]): number {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B), min = Math.min(R, G, B), d = max - min;
  if (d === 0) return 0;
  const l = (max + min) / 2;
  return d / (1 - Math.abs(2 * l - 1));
}
check(Math.abs(hslSaturation([128, 128, 128])) === 0, "hsl helper: gris -> s=0");
check(near(hslSaturation([255, 0, 0]), 1, 1e-9), "hsl helper: rojo -> s=1");
const grafito = getTheme("grafito");
if (grafito) {
  let checked = 0;
  for (const k of COLOR_TOKENS) {
    if (/^(danger|success|warning)/.test(k)) continue;
    const rgb = toRgb(grafito.tokens[k] ?? "");
    if (!rgb) continue; // degradado/sombra/otro: se omite
    checked++;
    const s = hslSaturation(rgb);
    check(s <= 0.05, `grafito: token ${k} neutro (s<=0.05)`, `(${grafito.tokens[k]} s=${s.toFixed(3)})`);
  }
  check(checked > 0, "grafito: se comprobó algún token de color", String(checked));
} else check(false, "grafito: tema existe para comprobar neutralidad");
check(THEMES.some((t) => t.id === "grafito" && pairs.every(([a, b]) => !!t.tokens[a] && !!t.tokens[b])), "grafito define los tokens de los pares WCAG");

// Sin nombres de franquicias
const deny = ["Evangelion", "Naruto", "Pokémon", "Pokemon", "Zelda", "Mario", "Ghibli", "Cyberpunk 2077", "Star Wars", "Star Trek", "Matrix", "Dracula", "Castlevania", "Persona", "Final Fantasy", "Dark Souls", "Hollow Knight", "Genshin", "Sailor", "Gundam", "Totoro"];
for (const t of THEMES) {
  const text = `${t.name} ${t.description}`.toLowerCase();
  const hit = deny.filter((w) => text.includes(w.toLowerCase()));
  check(hit.length === 0, `${t.id}: sin nombres de franquicias`, hit.join(", "));
}

// theme.ts: migración y resolución
const { storedTheme, resolveTheme } = await import("./theme.ts");
const FLAG = "lightkilla.themeMigrated";
store.clear();
check(storedTheme() === "system", "sin valor guardado -> system");
store.set("lightkilla.theme", "dark");
check(storedTheme() === "grafito", "legacy dark -> grafito", String(storedTheme()));
store.set("lightkilla.theme", "light");
check(storedTheme() === "claro", "legacy light -> claro", String(storedTheme()));
store.set("lightkilla.theme", "basura-desconocida");
check(storedTheme() === "system", "valor desconocido -> system", String(storedTheme()));
store.set("lightkilla.theme", THEMES[0].id);
check(storedTheme() === THEMES[0].id, "id de tema válido se conserva");

// medianoche: migración única guardada por flag
store.clear();
store.set("lightkilla.theme", "medianoche");
check(storedTheme() === "grafito", "medianoche sin flag -> grafito", String(storedTheme()));
check(store.get(FLAG) === "2", "migración establece flag themeMigrated=2", String(store.get(FLAG)));
check(store.get("lightkilla.theme") === "grafito" || storedTheme() === "grafito", "tras migrar sigue siendo grafito");
store.clear();
store.set(FLAG, "2");
store.set("lightkilla.theme", "medianoche");
check(storedTheme() === "medianoche", "medianoche con flag -> medianoche", String(storedTheme()));
for (const id of ids.filter((i) => i !== "medianoche")) {
  store.clear();
  store.set("lightkilla.theme", id);
  check(storedTheme() === id, `${id}: id sin migración se conserva`, String(storedTheme()));
}
store.clear();
check(resolveTheme("system", true).id === "grafito", "system + oscuro -> grafito");
check(resolveTheme("system", false).id === DEFAULT_LIGHT, "system + claro -> claro");
check(resolveTheme("no-existe" as never, true).id === DEFAULT_DARK, "desconocido + oscuro -> por defecto oscuro");
check(resolveTheme("no-existe" as never, false).id === DEFAULT_LIGHT, "desconocido + claro -> por defecto claro");
for (const t of THEMES) check(resolveTheme(t.id, !(t.scheme === "dark")).id === t.id, `${t.id}: resolveTheme lo respeta`);

// setTheme: pinta, guarda una vez y no repite si no cambia (useTheme comparte este estado).
{
  const { setTheme } = await import("./theme.ts");
  const props = new Map<string, string>();
  const dataset: Record<string, string> = {};
  def("document", { documentElement: { dataset, style: { setProperty: (k: string, v: string) => void props.set(k, v), removeProperty() {} } } });
  store.clear();
  const writes: string[] = [];
  const realSet = ls.setItem;
  ls.setItem = (k: string, v: string) => { if (k === "lightkilla.theme") writes.push(v); realSet(k, v); };
  setTheme("sakura");
  check(dataset.theme === "sakura", "setTheme: pinta el tema", String(dataset.theme));
  check(props.get("--accent") === getTheme("sakura")?.tokens.accent, "setTheme: fija los tokens");
  check(writes.join() === "sakura", "setTheme: guarda una vez", writes.join());
  setTheme("sakura");
  check(writes.length === 1, "setTheme: el mismo tema no vuelve a guardarse ni a pintarse", writes.join());
  ls.setItem = realSet;
  store.clear();
}

// Tema "vision" y reglas CSS de decoración
const vision = getTheme("vision");
check(vision !== undefined, "tema vision existe");
check(vision?.scheme === "dark", "vision es oscuro");
check(vision?.decor === "vision", "vision tiene decor vision");
check(vision?.category === "clasicos", "vision es de categoría clasicos");
check(vision?.name === "Vision", "vision se llama Vision");
check(DEFAULT_DARK === "grafito" && DEFAULT_LIGHT === "claro", "por defecto siguen siendo grafito/claro tras añadir vision");
{
  const { readFileSync } = await import("node:fs");
  const css = readFileSync(new URL("../styles/themes.css", import.meta.url), "utf8");
  for (const t of THEMES) {
    if (!t.decor) continue;
    check(css.includes(`[data-decor="${t.decor}"]`), `${t.id}: existe regla [data-decor="${t.decor}"] en themes.css`);
  }
}
