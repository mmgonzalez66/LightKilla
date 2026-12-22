/** Catálogo de temas (nombres originales, inspirados en estéticas populares). */

export type ThemeCategory = "clasicos" | "anime" | "series" | "juegos";

export const CATEGORY_LABEL: Record<ThemeCategory, string> = {
  clasicos: "Clásicos",
  anime: "Anime",
  series: "Series y ciencia ficción",
  juegos: "Juegos",
};

export const COLOR_TOKENS = [
  "accent", "accent-2", "accent-fg", "accent-hover", "accent-ring", "accent-soft", "active", "backdrop",
  "bg", "bg-canvas", "border", "border-strong", "brand-1", "brand-2", "canvas-glow", "code-bg",
  "danger", "danger-border", "danger-soft", "divider", "focus-ring", "glint", "grid", "hover", "mirror-bg",
  "monitor-bg", "monitor-border", "monitor-gloss", "muted", "shadow-sm", "shadow-md",
  "shadow-lg", "success", "success-soft", "surface", "surface-2", "surface-3", "text",
  "text-2", "thumb", "track", "warning", "warning-border", "warning-soft",
] as const;

/** Nombre de un token de color: un tema al que le falte uno no compila. */
export type ColorToken = (typeof COLOR_TOKENS)[number];

export interface ThemeDef {
  id: string;
  name: string;
  description: string;
  category: ThemeCategory;
  scheme: "dark" | "light";
  tokens: Record<ColorToken, string>;
  decor?: string;
}

export const DEFAULT_DARK: ThemeId = "grafito";
export const DEFAULT_LIGHT: ThemeId = "claro";

/* ------------------------------------------------------------- Contraste */

type RGB = [number, number, number];

function parseColor(c: string): { rgb: RGB; a: number } {
  const s = c.trim().toLowerCase();
  if (s[0] === "#") {
    let h = s.slice(1);
    if (h.length === 3 || h.length === 4) h = [...h].map((x) => x + x).join("");
    const n = (i: number) => parseInt(h.slice(i, i + 2), 16);
    return { rgb: [n(0), n(2), n(4)], a: h.length === 8 ? n(6) / 255 : 1 };
  }
  const m = s.match(/^rgba?\(([^)]+)\)$/);
  if (!m) throw new Error(`Color no soportado: ${c}`);
  const p = m[1].split(/[\s,/]+/).filter(Boolean).map(parseFloat);
  return { rgb: [p[0], p[1], p[2]], a: p[3] ?? 1 };
}

function luminance([r, g, b]: RGB): number {
  const f = (v: number) => {
    const x = v / 255;
    return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
}

/** Ratio de contraste WCAG entre `a` y `b` (a sobre b; rgba se compone sobre `b`). */
export function contrast(a: string, b: string): number {
  const bg = parseColor(b).rgb;
  const pa = parseColor(a);
  const fg = pa.rgb.map((v, i) => v * pa.a + bg[i] * (1 - pa.a)) as RGB;
  const l1 = luminance(fg);
  const l2 = luminance(bg);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

/* ----------------------------------------------------------- Construcción */

function rgba(hex: string, a: number): string {
  const [r, g, b] = parseColor(hex).rgb;
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}

/** Igual que color-mix(in srgb, a w, b), en hexadecimal. */
function mix(a: string, b: string, w: number): string {
  const B = parseColor(b).rgb;
  return "#" + parseColor(a).rgb.map((v, i) => Math.round(v * w + B[i] * (1 - w)).toString(16).padStart(2, "0")).join("");
}

/** Destello sobre el acento: luz si el texto del acento es oscuro, sombra si es claro. */
const GLINT_LIGHT = "rgba(255, 255, 255, .36)";
const GLINT_SHADE = "rgba(0, 0, 0, .14)";

interface Palette {
  bg: string; canvas: string; surface: string; s2: string; s3: string;
  border: string; borderStrong: string;
  text: string; text2: string; muted: string;
  accent: string; accentHover: string; accentFg: string;
  success: string; warning: string; danger: string;
  brand1?: string; brand2?: string;
}

/** Deriva el conjunto completo de tokens a partir de una paleta corta. */
function build(scheme: "dark" | "light", p: Palette, o: Partial<Record<ColorToken, string>> = {}): Record<ColorToken, string> {
  const dark = scheme === "dark";
  const ink = dark ? "#ffffff" : "#0f172a";
  const sh = dark ? "0, 0, 0" : "15, 23, 42";
  const b1 = p.brand1 ?? p.accent;
  const b2 = p.brand2 ?? p.accentHover;
  return {
    "bg": p.bg, "bg-canvas": p.canvas,
    "surface": p.surface, "surface-2": p.s2, "surface-3": p.s3,
    "hover": rgba(ink, dark ? 0.05 : 0.045), "active": rgba(ink, dark ? 0.08 : 0.07),
    "border": p.border, "border-strong": p.borderStrong, "divider": rgba(ink, dark ? 0.06 : 0.07),
    "text": p.text, "text-2": p.text2, "muted": p.muted,
    "accent": p.accent, "accent-hover": p.accentHover, "accent-fg": p.accentFg,
    "accent-soft": rgba(p.accent, dark ? 0.14 : 0.1), "accent-ring": rgba(p.accent, dark ? 0.4 : 0.32),
    // Final del degradado del botón primario de Vision (lleva texto: los temas que no llegan a
    // 4,5:1 con accent-fg lo corrigen en `o`) y anillo de foco opaco (3:1 sobre los fondos y
    // sobre el halo de selección; en claros, el tono más oscuro del acento).
    "accent-2": mix(p.accent, b2, 0.7), "focus-ring": dark ? p.accent : p.accentHover,
    // Destello sobre un fondo de acento (la pantalla encendida de Vision): se aleja del color del
    // texto (--accent-fg) para no restarle contraste. Blanco si el texto es oscuro; sombra si es claro.
    "glint": luminance(parseColor(p.accentFg).rgb) < luminance(parseColor(p.accent).rgb) ? GLINT_LIGHT : GLINT_SHADE,
    "success": p.success, "success-soft": rgba(p.success, 0.12),
    "warning": p.warning, "warning-soft": rgba(p.warning, 0.12), "warning-border": rgba(p.warning, 0.3),
    "danger": p.danger, "danger-soft": rgba(p.danger, 0.1), "danger-border": rgba(p.danger, 0.3),
    "track": p.borderStrong, "thumb": "#ffffff",
    "grid": rgba(ink, dark ? 0.035 : 0.05), "canvas-glow": rgba(p.accent, 0.07),
    "monitor-bg": `linear-gradient(165deg, ${p.s3} 0%, ${p.s2} 100%)`,
    "monitor-border": p.borderStrong, "monitor-gloss": rgba("#ffffff", dark ? 0.05 : 0.7),
    "mirror-bg": `linear-gradient(165deg, ${rgba(b1, 0.2)}, ${rgba(b2, 0.14)})`,
    "code-bg": p.canvas, "backdrop": rgba(dark ? p.canvas : p.text, dark ? 0.66 : 0.34),
    "brand-1": b1, "brand-2": b2,
    "shadow-sm": `0 1px 2px rgba(${sh}, ${dark ? 0.4 : 0.06})`,
    "shadow-md": `0 6px 18px rgba(${sh}, ${dark ? 0.35 : 0.1})`,
    "shadow-lg": `0 24px 60px rgba(${sh}, ${dark ? 0.55 : 0.18})`,
    ...o,
  };
}

const MEDIANOCHE: Record<ColorToken, string> = {
  "bg": "#0d0f13", "bg-canvas": "#0b0d11", "surface": "#14171c", "surface-2": "#1a1e25", "surface-3": "#21262f",
  "hover": "rgba(255, 255, 255, .05)", "active": "rgba(255, 255, 255, .08)",
  "border": "#232833", "border-strong": "#313847", "divider": "rgba(255, 255, 255, .06)",
  "text": "#e8eaef", "text-2": "#b3b9c6", "muted": "#868e9e",
  "accent": "#7c9cff", "accent-hover": "#93adff", "accent-fg": "#0a0c12", "accent-2": "#8997fe",
  "accent-soft": "rgba(124, 156, 255, .12)", "accent-ring": "rgba(124, 156, 255, .35)", "focus-ring": "#7c9cff", "glint": GLINT_LIGHT,
  "success": "#4ade80", "success-soft": "rgba(74, 222, 128, .12)",
  "warning": "#fbbf24", "warning-soft": "rgba(251, 191, 36, .1)", "warning-border": "rgba(251, 191, 36, .25)",
  "danger": "#f87171", "danger-soft": "rgba(248, 113, 113, .1)", "danger-border": "rgba(248, 113, 113, .3)",
  "track": "#353c4a", "thumb": "#ffffff",
  "grid": "rgba(255, 255, 255, .035)", "canvas-glow": "rgba(124, 156, 255, .06)",
  "monitor-bg": "linear-gradient(165deg, #252b37 0%, #1a1e27 100%)", "monitor-border": "#3a4254",
  "monitor-gloss": "rgba(255, 255, 255, .05)",
  "mirror-bg": "linear-gradient(165deg, rgba(124, 156, 255, .2), rgba(167, 139, 250, .14))",
  "code-bg": "#0a0c10", "backdrop": "rgba(5, 7, 10, .62)",
  "brand-1": "#7c9cff", "brand-2": "#a78bfa",
  "shadow-sm": "0 1px 2px rgba(0, 0, 0, .4)", "shadow-md": "0 6px 18px rgba(0, 0, 0, .35)",
  "shadow-lg": "0 24px 60px rgba(0, 0, 0, .55)",
};

const CLARO: Record<ColorToken, string> = {
  "bg": "#f4f5f8", "bg-canvas": "#eef0f4", "surface": "#ffffff", "surface-2": "#f6f7f9", "surface-3": "#eceef2",
  "hover": "rgba(15, 23, 42, .045)", "active": "rgba(15, 23, 42, .07)",
  "border": "#e2e5eb", "border-strong": "#cdd2db", "divider": "rgba(15, 23, 42, .07)",
  "text": "#151922", "text-2": "#3f4654", "muted": "#636b7b",
  "accent": "#4b67e8", "accent-hover": "#3a56d6", "accent-fg": "#ffffff", "accent-2": "#5a66eb",
  "accent-soft": "rgba(75, 103, 232, .09)", "accent-ring": "rgba(75, 103, 232, .3)", "focus-ring": "#3a56d6", "glint": GLINT_SHADE,
  "success": "#14793a", "success-soft": "rgba(22, 163, 74, .1)",
  "warning": "#a16207", "warning-soft": "rgba(234, 179, 8, .12)", "warning-border": "rgba(202, 138, 4, .3)",
  "danger": "#dc2626", "danger-soft": "rgba(220, 38, 38, .07)", "danger-border": "rgba(220, 38, 38, .25)",
  "track": "#cdd2db", "thumb": "#ffffff",
  "grid": "rgba(15, 23, 42, .05)", "canvas-glow": "rgba(75, 103, 232, .06)",
  "monitor-bg": "linear-gradient(165deg, #ffffff 0%, #f3f5f8 100%)", "monitor-border": "#c9d0da",
  "monitor-gloss": "rgba(255, 255, 255, .7)",
  "mirror-bg": "linear-gradient(165deg, rgba(75, 103, 232, .12), rgba(139, 92, 246, .1))",
  "code-bg": "#f6f7f9", "backdrop": "rgba(30, 36, 48, .32)",
  "brand-1": "#7c9cff", "brand-2": "#a78bfa",
  "shadow-sm": "0 1px 2px rgba(15, 23, 42, .06)",
  "shadow-md": "0 4px 14px rgba(15, 23, 42, .08), 0 1px 3px rgba(15, 23, 42, .05)",
  "shadow-lg": "0 24px 56px rgba(15, 23, 42, .16), 0 4px 12px rgba(15, 23, 42, .06)",
};

const P = (
  bg: string, canvas: string, surface: string, s2: string, s3: string, border: string, borderStrong: string,
  text: string, text2: string, muted: string, accent: string, accentHover: string, accentFg: string,
  success: string, warning: string, danger: string, brand1?: string, brand2?: string,
): Palette => ({ bg, canvas, surface, s2, s3, border, borderStrong, text, text2, muted, accent, accentHover, accentFg, success, warning, danger, brand1, brand2 });

export const THEMES = [
  {
    id: "grafito", name: "Grafito", description: "Negro y grises neutros, sin tonos azules.", category: "clasicos", scheme: "dark",
    tokens: build("dark", P("#0b0b0b", "#080808", "#141414", "#1b1b1b", "#232323", "#262626", "#383838",
      "#ececec", "#b8b8b8", "#8c8c8c", "#e6e6e6", "#ffffff", "#0b0b0b", "#6cbf8a", "#d6b25e", "#e07b7b", "#e6e6e6", "#a8a8a8"),
      { "track": "#3a3a3a", "monitor-border": "#404040" }),
  },
  { id: "medianoche", name: "Medianoche", description: "El oscuro de siempre, sobrio y azulado.", category: "clasicos", scheme: "dark", tokens: MEDIANOCHE },
  {
    id: "vision", name: "Vision", description: "Negro azulado con luz violeta y cian.", category: "clasicos", scheme: "dark", decor: "vision",
    tokens: build("dark", P("#080a14", "#05060d", "#0d101d", "#141829", "#1c2138", "#1e2439", "#313a5c",
      "#f4f6fd", "#c4cbe0", "#9099b8", "#a3b1ff", "#bcc7ff", "#0a0c22", "#3ddc97", "#ffb957", "#ff6b6e", "#7f6bff", "#38d6ff")),
  },
  { id: "claro", name: "Claro", description: "Limpio y luminoso para el día.", category: "clasicos", scheme: "light", tokens: CLARO },
  {
    id: "verano", name: "Noche de verano", description: "Azul tinta con amarillo de farolillo.", category: "anime", scheme: "dark",
    tokens: build("dark", P("#151a45", "#0f1336", "#1b2156", "#232a68", "#2c347a", "#343d88", "#4b56ab",
      "#f6f3e6", "#cdd0ee", "#a3a9d8", "#ffd02e", "#ffdd66", "#12163a", "#6fe0a3", "#ffb86b", "#ff8f8a", "#ffd02e", "#ff7a6b")),
  },
  {
    id: "sakura", name: "Sakura", description: "Pétalos pastel y acentos rosados.", category: "anime", scheme: "light", decor: "sakura",
    tokens: build("light", P("#fdf2f5", "#fbe9ef", "#ffffff", "#fff7f9", "#fbe6ec", "#f3d4de", "#e6b9c8",
      "#3b1f2b", "#62404f", "#845e6d", "#c2306b", "#a82459", "#ffffff", "#2a7148", "#9a5b07", "#c62828", "#f48fb1", "#c792ea"),
      { "accent-2": "#c2468d" }),
  },
  {
    id: "mecha", name: "Mecha", description: "Casco púrpura con HUD verde neón.", category: "anime", scheme: "dark", decor: "mecha",
    tokens: build("dark", P("#120b1f", "#0e0818", "#1a1230", "#221840", "#2c2052", "#34265c", "#4a3a80",
      "#ece8ff", "#c0b6e6", "#9489c2", "#39ff88", "#6bffa6", "#04140a", "#39ff88", "#ffd23f", "#ff5c7a", "#39ff88", "#9b5cff")),
  },
  {
    id: "ronin", name: "Rōnin", description: "Tinta sumi sobre papel washi y bermellón.", category: "anime", scheme: "light", decor: "ronin",
    tokens: build("light", P("#f1ebdd", "#e9e1cf", "#faf6ea", "#f4eedf", "#ebe3d0", "#ddd3bc", "#bfb293",
      "#1a1714", "#403a32", "#675f52", "#c8321f", "#a82616", "#ffffff", "#2e6b3a", "#8a5a00", "#b3261e", "#c8321f", "#1a1714")),
  },
  {
    id: "bosque", name: "Bosque espiritual", description: "Acuarela de verdes suaves y cálidos.", category: "anime", scheme: "light", decor: "bosque",
    tokens: build("light", P("#eef3e4", "#e5ecd8", "#fbfcf5", "#f3f6e8", "#e8eed9", "#d5dfc0", "#b7c6a0",
      "#1f2e1c", "#3f5239", "#5c6c53", "#2f7a4a", "#256339", "#ffffff", "#277137", "#94600a", "#b3382c", "#7bbf8e", "#e6b86a"),
      { "accent-2": "#5b7e4b" }),
  },
  {
    id: "espacio", name: "Espacio profundo", description: "Nave estelar en azul marino y turquesa.", category: "series", scheme: "dark", decor: "espacio",
    tokens: build("dark", P("#070d1c", "#050a16", "#0e1830", "#14203c", "#1b2a4c", "#1f3157", "#2f4780",
      "#e4edff", "#aebfe0", "#8293b9", "#3fd0e0", "#6be0ec", "#03121a", "#4ade80", "#fbbf24", "#ff7a7a", "#3fd0e0", "#6c8cff")),
  },
  {
    id: "neon", name: "Neón urbano", description: "Ciudad ciberpunk en cian y magenta.", category: "series", scheme: "dark", decor: "neon",
    tokens: build("dark", P("#0a0614", "#07040f", "#130b24", "#1a1030", "#231640", "#301d56", "#4a2c80",
      "#f3eaff", "#c9b8ee", "#9482bb", "#00e5ff", "#5cf0ff", "#00141a", "#2dffa0", "#ffe14d", "#ff4d8d", "#00e5ff", "#ff2bd6")),
  },
  {
    id: "terminal", name: "Terminal", description: "Fósforo verde de monitor CRT.", category: "series", scheme: "dark", decor: "terminal",
    tokens: build("dark", P("#020a04", "#010602", "#071510", "#0a1c14", "#0f2a1c", "#123420", "#1d5230",
      "#b6ffc8", "#7fe0a0", "#52a874", "#33ff66", "#7dff9c", "#021008", "#33ff66", "#ffcc33", "#ff6b5a", "#33ff66", "#7dff9c")),
  },
  {
    id: "mazmorra", name: "Mazmorra", description: "Oro sobre piedra y madera de dungeon.", category: "juegos", scheme: "dark", decor: "mazmorra",
    tokens: build("dark", P("#16120d", "#110e0a", "#201a13", "#29211a", "#342a20", "#3d3226", "#5a4a36",
      "#f0e6d2", "#cdbfa3", "#a29479", "#e0b04a", "#f0c466", "#1a1204", "#7cc46a", "#f0a030", "#ef6a5a", "#e0b04a", "#c0623a")),
  },
  {
    id: "synthwave", name: "Arcade synthwave", description: "Atardecer morado, naranja y rosa.", category: "juegos", scheme: "dark", decor: "synthwave",
    tokens: build("dark", P("#150a2b", "#10071f", "#1e1040", "#271650", "#321d63", "#3d2475", "#5a38a3",
      "#fdeeff", "#d9bff0", "#a48ecc", "#ff6ec7", "#ff93d6", "#1a0524", "#5cf0a8", "#ffb347", "#ff6b6b", "#ff6ec7", "#ffb347")),
  },
  {
    id: "pixel", name: "Pixel 8-bit", description: "Paleta de consola retro y esquinas rectas.", category: "juegos", scheme: "dark", decor: "pixel",
    tokens: build("dark", P("#1b1b2f", "#151526", "#232340", "#2b2b4f", "#35355f", "#3f3f78", "#5b5ba8",
      "#f4f4ff", "#c6c6e8", "#a0a0cd", "#ffd23f", "#ffe06b", "#1b1b2f", "#5be37d", "#ff9f1c", "#ff6b6b", "#ff5c5c", "#4cc9f0")),
  },
  {
    id: "vampiro", name: "Vampiro", description: "Gótico en carmesí y negro.", category: "series", scheme: "dark", decor: "vampiro",
    tokens: build("dark", P("#0d0507", "#090305", "#170a0e", "#1f0d13", "#2a1219", "#34161f", "#5a2433",
      "#f1e4e6", "#cdb3b8", "#9a7c83", "#d4213d", "#b91d35", "#ffffff", "#6fcf8a", "#e8a33d", "#ff6b6b", "#d4213d", "#8a1530"),
      { "focus-ring": "#ee3b55" }),
  },
  {
    id: "hielo", name: "Hielo nórdico", description: "Azules helados y blancos nítidos.", category: "series", scheme: "light", decor: "hielo",
    tokens: build("light", P("#eef5fb", "#e4eef8", "#ffffff", "#f4f9fd", "#e6f0f9", "#d3e2f0", "#b3cbe3",
      "#10243a", "#3a516b", "#576c84", "#1f6fd1", "#1659b0", "#ffffff", "#157337", "#9a5f06", "#cf2f2f", "#5aa9f0", "#9ad7ff"),
      { "accent-2": "#2375cf" }),
  },
] as const satisfies readonly ThemeDef[];

/** Id de un tema del catálogo. */
export type ThemeId = (typeof THEMES)[number]["id"];

export function isThemeId(id: string): id is ThemeId {
  return THEMES.some((t) => t.id === id);
}

export function getTheme(id: string): ThemeDef | undefined {
  return THEMES.find((t) => t.id === id);
}

/** Variables CSS ("--bg": ...) listas para usar como `style` de una vista previa. */
export function themeVars(def: ThemeDef): Record<string, string> {
  const out: Record<string, string> = {};
  for (const k of COLOR_TOKENS) out[`--${k}`] = def.tokens[k];
  return out;
}
