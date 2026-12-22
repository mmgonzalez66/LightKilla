// Pruebas del estilo de interfaz (vision/anime/clásico): pnpm test:ui
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const g = globalThis as Record<string, unknown>;
const def = (k: string, v: unknown) => Object.defineProperty(globalThis, k, { value: v, configurable: true, writable: true });
const del = (k: string) => void delete g[k];

// Importa sin DOM ni localStorage
del("localStorage"); del("document"); del("window");
const M = await import("./uiStyle.ts");
const { UI_STYLES, DEFAULT_UI_STYLE, UI_STYLE_KEY, normalizeUiStyle, storedUiStyle, applyUiStyle } = M;

let n = 0;
const t = (name: string, fn: () => void) => {
  try { fn(); n++; console.log("ok  ", name); }
  catch (e) { process.exitCode = 1; console.log("FAIL", name, (e as Error).message); }
  finally { del("localStorage"); del("document"); }
};

t("el módulo importa en Node sin DOM", () => assert.equal(typeof normalizeUiStyle, "function"));
t("UI_STYLES: ids únicos e incluye vision, anime y clasico", () => {
  const ids = UI_STYLES.map((s) => s.id);
  assert.equal(new Set(ids).size, ids.length, "ids repetidos");
  assert.ok(ids.includes("vision") && ids.includes("anime") && ids.includes("clasico"), "faltan estilos");
  for (const s of UI_STYLES) {
    assert.equal(normalizeUiStyle(s.id), s.id, `${s.id}: no sobrevive a guardarse`);
    assert.ok(s.name.trim() && s.description.trim(), `${s.id}: nombre/descripción vacíos`);
  }
});
t("valor por defecto y clave", () => {
  assert.equal(DEFAULT_UI_STYLE, "anime");
  assert.equal(UI_STYLE_KEY, "lightkilla.uiStyle");
});
t("index.html ya trae el estilo de serie: sin él, un destello de otro al arrancar", () => {
  const html = readFileSync(new URL("../../index.html", import.meta.url), "utf8");
  assert.equal(/<html[^>]* data-ui="(\w+)"/.exec(html)?.[1], DEFAULT_UI_STYLE);
});

t("normalizeUiStyle: válidos", () => {
  assert.equal(normalizeUiStyle("vision"), "vision");
  assert.equal(normalizeUiStyle("clasico"), "clasico");
});
t("normalizeUiStyle: mayúsculas y espacios", () => {
  assert.equal(normalizeUiStyle("  CLASICO "), "clasico");
  assert.equal(normalizeUiStyle("Vision\n"), "vision");
});
t("normalizeUiStyle: alias", () => {
  assert.equal(normalizeUiStyle("classic"), "clasico");
  assert.equal(normalizeUiStyle("clásico"), "clasico");
  assert.equal(normalizeUiStyle(" Clásico "), "clasico");
});
t("normalizeUiStyle: inválidos -> por defecto", () => {
  for (const v of [null, undefined, 42, 0, {}, [], true, "", "   ", "garbage", "visio"]) {
    assert.equal(normalizeUiStyle(v), DEFAULT_UI_STYLE, String(v));
  }
});

const stubLs = (impl: (k: string) => string | null) => def("localStorage", { getItem: impl });
t("storedUiStyle: valor válido", () => {
  stubLs((k) => (k === UI_STYLE_KEY ? "clasico" : null));
  assert.equal(storedUiStyle(), "clasico");
});
t("storedUiStyle: valor inválido -> por defecto", () => {
  stubLs(() => "basura");
  assert.equal(storedUiStyle(), DEFAULT_UI_STYLE);
});
t("storedUiStyle: ausente -> por defecto", () => {
  stubLs(() => null);
  assert.equal(storedUiStyle(), DEFAULT_UI_STYLE);
});
t("storedUiStyle: getItem lanza -> por defecto", () => {
  stubLs(() => { throw new Error("denegado"); });
  assert.equal(storedUiStyle(), DEFAULT_UI_STYLE);
});
t("storedUiStyle: sin localStorage -> por defecto", () => {
  assert.equal(storedUiStyle(), DEFAULT_UI_STYLE);
});

t("applyUiStyle: fija dataset.ui", () => {
  const dataset: Record<string, string> = {};
  def("document", { documentElement: { dataset } });
  applyUiStyle("clasico");
  assert.equal(dataset.ui, "clasico");
  applyUiStyle("vision");
  assert.equal(dataset.ui, "vision");
});

t("setUiStyle: aplica, guarda una vez y no repite si no cambia", () => {
  const dataset: Record<string, string> = { ui: "vision" };
  def("document", { documentElement: { dataset } });
  const writes: [string, string][] = [];
  def("localStorage", { getItem: () => "vision", setItem: (k: string, v: string) => void writes.push([k, v]) });
  M.setUiStyle("clasico");
  assert.equal(dataset.ui, "clasico");
  assert.deepEqual(writes, [[UI_STYLE_KEY, "clasico"]]);
  M.setUiStyle("clasico");
  assert.equal(writes.length, 1, "el mismo estilo no vuelve a guardarse");
});
t("setUiStyle: sin almacenamiento sigue funcionando (solo en memoria)", () => {
  const dataset: Record<string, string> = {};
  def("document", { documentElement: { dataset } });
  def("localStorage", { getItem: () => null, setItem: () => { throw new Error("denegado"); } });
  M.setUiStyle("anime");
  assert.equal(dataset.ui, "anime");
});

console.log(`${n} pruebas ok`);
