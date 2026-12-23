// Pruebas del registro de cambios: pnpm test:ui
import { readFileSync } from "node:fs";
import {
  compareVersions, entriesSince, hasUnseenVersion, LAST_SEEN_KEY, markFrom010, markSeen, parseChangelog, whatsNewToShow,
} from "./changelog.ts";
import { storedTheme } from "./theme.ts";
const eq = (a: unknown, b: unknown, msg: string) => {
  const ok = JSON.stringify(a) === JSON.stringify(b);
  console.log(ok ? "ok  " : "FAIL", msg, ok ? "" : `${JSON.stringify(a)} != ${JSON.stringify(b)}`);
  if (!ok) process.exitCode = 1;
};
const mem = (init?: string) => {
  const m = new Map<string, string>(init ? [[LAST_SEEN_KEY, init]] : []);
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
};
const read = (path: string) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");

const sample = `# Registro

Texto [enlace](x).

## [0.1.0] - 2026-01-01
### Novedades
- Uno con \`code\` y **negrita**
* Dos con asterisco
  continuación
### Correcciones
- Tres

## [0.2.0] - 2026-02-02
### Mejoras
- Cuatro

[0.2.0]: https://example.com
`;
const p = parseChangelog(sample);
eq(p.map((e) => e.version), ["0.2.0", "0.1.0"], "orden: más nueva primero");
eq(p[1].date, "2026-01-01", "fecha");
eq(p[1].sections.map((s) => s.title), ["Novedades", "Correcciones"], "secciones");
eq(p[1].sections[0].items, ["Uno con `code` y **negrita**", "Dos con asterisco continuación"], "viñetas y texto inline");
eq(p[0].sections[0].items, ["Cuatro"], "enlaces finales ignorados");
eq(parseChangelog("basura\n\n## nada\n- x"), [], "basura -> vacío");
eq(parseChangelog(undefined as unknown as string), [], "undefined -> vacío");

eq(compareVersions("0.10.0", "0.9.0"), 1, "0.10 > 0.9");
eq(compareVersions("v1.0.0", "1.0.0"), 0, "prefijo v");
eq(compareVersions("0.2.1", "0.3.0"), -1, "0.2.1 < 0.3.0");
eq(compareVersions("x", "0.0.0"), 0, "basura = 0.0.0");

// El de verdad: rehecho a partir de lo leído tiene que decir lo mismo, sin perder ni una línea. Lo que haya
// encima sin publicar no se enseña.
const md = read("CHANGELOG.md");
const real = parseChangelog(md);
const rebuilt = real.flatMap((e) => [
  `## [${e.version}] - ${e.date}`,
  ...e.sections.flatMap((s) => [`### ${s.title}`, ...s.items.map((i) => `- ${i}`)]),
]);
const written = md.slice(md.search(/^## \[\d/m)).replace(/\r?\n[ \t]+(?=\S)/g, " ").split(/\r?\n/).filter((l) => l.trim());
eq(rebuilt, written, "CHANGELOG real: se lee entero");
eq(compareVersions(real[0].version, JSON.parse(read("package.json")).version) >= 0, true, "CHANGELOG real: la primera versión es la de package.json o mayor");

const all = parseChangelog(["0.4.0", "0.3.0", "0.2.1", "0.2.0", "0.1.0"].map((v) => `## [${v}] - 2026-01-01\n### Novedades\n- ${v}`).join("\n"));
eq(entriesSince(all, null, "0.4.0"), [], "sin lastSeen -> []");
eq(entriesSince(all, "0.2.1", "0.4.0").map((e) => e.version), ["0.4.0", "0.3.0"], "desde 0.2.1");
eq(entriesSince(all, "0.2.1", "0.3.0").map((e) => e.version), ["0.3.0"], "no pasa de la actual");
eq(entriesSince(all, "0.4.0", "0.4.0"), [], "al día");

const s1 = mem();
eq(whatsNewToShow(s1, all, "0.4.0"), [], "instalación nueva -> nada");
eq(s1.getItem(LAST_SEEN_KEY), "0.4.0", "instalación nueva guarda la versión");
const s2 = mem("0.2.0");
eq(whatsNewToShow(s2, all, "0.4.0").map((e) => e.version), ["0.4.0", "0.3.0", "0.2.1"], "versiones saltadas");
eq(s2.getItem(LAST_SEEN_KEY), "0.2.0", "no marca hasta que el llamador lo haga");
markSeen(s2, "0.4.0");
eq(whatsNewToShow(s2, all, "0.4.0"), [], "ya visto -> nada");
eq(whatsNewToShow(mem("0.5.0"), all, "0.4.0"), [], "bajada de versión -> nada");
eq(whatsNewToShow(mem("garbage"), all, "0.4.0").length, 5, "valor basura se trata como 0.0.0");

// Antes de cargar CHANGELOG.md (va en un fragmento aparte): ¿hay una versión sin ver?
const n1 = mem();
eq(hasUnseenVersion(n1, "0.4.0"), false, "instalación nueva: no hay que cargar el historial");
eq(n1.getItem(LAST_SEEN_KEY), "0.4.0", "instalación nueva: la marca vista, como whatsNewToShow");
eq(hasUnseenVersion(mem("0.2.0"), "0.4.0"), true, "actualizada: hay que cargarlo");
eq(hasUnseenVersion(mem("0.4.0"), "0.4.0"), false, "al día");
eq(hasUnseenVersion(mem("0.5.0"), "0.4.0"), false, "bajada de versión");
const broken = { getItem: () => { throw new Error("sin almacenamiento"); }, setItem: () => { throw new Error("sin almacenamiento"); } };
eq(hasUnseenVersion(broken, "0.4.0"), false, "sin almacenamiento: nada");
eq(whatsNewToShow(broken, all, "0.4.0"), [], "sin almacenamiento: no hay novedades que enseñar");

// Quien viene de la 0.1.0. Cada arranque, con lo mismo y en el mismo orden que main.tsx y App.
type Store = ReturnType<typeof mem>;
const paint = (store: Store) => {
  Object.defineProperty(globalThis, "localStorage", { value: store, configurable: true });
  storedTheme();
};
const open = (store: Store, current: string) => {
  markFrom010(store);
  paint(store);
  return hasUnseenVersion(store, current) ? whatsNewToShow(store, all, current).map((e) => e.version) : [];
};
const from010 = mem();
paint(from010); // la 0.1.0 solo hacía esto
eq(from010.getItem(LAST_SEEN_KEY), null, "la 0.1.0 no anotaba la versión vista");
eq(open(from010, "0.2.0"), ["0.2.0"], "viene de la 0.1.0: ve las novedades de la 0.2.0");
eq(open(from010, "0.2.0"), ["0.2.0"], "sin cerrarlas, vuelven a salir al abrir otra vez");
markSeen(from010, "0.2.0");
eq(open(from010, "0.2.0"), [], "cerradas, no vuelven");
eq(open(from010, "0.3.0"), ["0.3.0", "0.2.1"], "y con la siguiente versión salen las suyas");
const fresh = mem();
eq(open(fresh, "0.2.0"), [], "primera instalación: nada");
eq(open(fresh, "0.2.0"), [], "primera instalación, segunda vez que se abre: nada");
eq(open(fresh, "0.3.0"), ["0.3.0", "0.2.1"], "primera instalación, ya actualizada: sus novedades");
const seen = mem("0.3.0");
paint(seen);
markFrom010(seen);
eq(seen.getItem(LAST_SEEN_KEY), "0.3.0", "no pisa la versión ya anotada");
eq((() => { try { markFrom010(broken); return "sigue"; } catch { return "se para"; } })(), "sigue", "sin almacenamiento: la app arranca igual");
const main = read("src/main.tsx");
const [mark, theme] = [main.indexOf("markFrom010(localStorage)"), main.indexOf("applyTheme(storedTheme())")];
eq(mark > 0 && mark < theme, true, "main.tsx: se mira antes de que storedTheme() deje su marca");
