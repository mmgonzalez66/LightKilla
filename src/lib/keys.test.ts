import assert from "node:assert/strict";
import { arrowsMoveMonitor, isTextField, radioStep, reloadsPage, selectsTile } from "./keys.ts";

// Regresión: con el foco en un botón, un radio o una pestaña, las flechas movían la
// pantalla seleccionada (cambios sin querer). Solo en el lienzo o sin foco.
const el = (tagName: string, inCanvas: boolean) => ({ tagName, closest: (s: string) => (inCanvas && s.includes(".monitor") ? {} : null) });
assert.equal(arrowsMoveMonitor(null), true);
assert.equal(arrowsMoveMonitor(el("BODY", false)), true);
assert.equal(arrowsMoveMonitor(el("DIV", true)), true, "tarjeta del lienzo");
assert.equal(arrowsMoveMonitor(el("BUTTON", false)), false, "botón o radio del panel");
assert.equal(arrowsMoveMonitor(el("SUMMARY", false)), false, "«Información del monitor»");
assert.equal(arrowsMoveMonitor(el("INPUT", true)), false, "escribiendo");
assert.equal(arrowsMoveMonitor(el("SELECT", false)), false);

// Grupos de radios: las flechas pasan a la opción siguiente o anterior (circular).
assert.equal(radioStep("ArrowRight", 0, 2), 1);
assert.equal(radioStep("ArrowDown", 0, 3), 1);
assert.equal(radioStep("ArrowRight", 1, 2), 0);
assert.equal(radioStep("ArrowLeft", 0, 3), 2);
assert.equal(radioStep("ArrowUp", 2, 3), 1);
assert.equal(radioStep("Home", 2, 3), 0);
assert.equal(radioStep("End", 0, 3), 2);
assert.equal(radioStep("a", 0, 3), null);
assert.equal(radioStep("End", 2, 3), null, "ya está ahí");
// Las desactivadas se saltan; si no hay otra, nada.
assert.equal(radioStep("ArrowRight", 0, 3, [true, false, true]), 2);
assert.equal(radioStep("ArrowRight", 0, 2, [true, false]), null);
assert.equal(radioStep("End", 0, 3, [true, true, false]), 1);
// Regresión: Intro sobre una tarjeta la elegía siempre, también con Ctrl, y el atajo global
// Ctrl+Intro («Aplicar») dejaba de funcionar con una tarjeta enfocada.
const k = (key: string, mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean }> = {}) =>
  ({ key, ctrlKey: false, metaKey: false, altKey: false, ...mods });
assert.equal(selectsTile(k("Enter")), true);
assert.equal(selectsTile(k(" ")), true);
assert.equal(selectsTile(k("Enter", { ctrlKey: true })), false, "Ctrl+Intro aplica");
assert.equal(selectsTile(k("Enter", { metaKey: true })), false);
assert.equal(selectsTile(k(" ", { altKey: true })), false);
assert.equal(selectsTile(k("a")), false);

// Las que recargarían la página: se perderían los cambios sin aplicar.
assert.equal(reloadsPage(k("F5")), true);
assert.equal(reloadsPage(k("F5", { ctrlKey: true })), true);
assert.equal(reloadsPage(k("r", { ctrlKey: true })), true);
assert.equal(reloadsPage(k("R", { ctrlKey: true })), true, "con Mayús o con el bloqueo de mayúsculas");
assert.equal(reloadsPage(k("r")), false, "escribiendo");
assert.equal(reloadsPage(k("r", { ctrlKey: true, altKey: true })), false, "Alt Gr");
assert.equal(reloadsPage(k("z", { ctrlKey: true })), false);

// Donde se escribe sale el menú del botón derecho, para copiar y pegar; en lo demás, no.
assert.equal(isTextField({ tagName: "INPUT", type: "text" }), true, "nombre y número de LED");
for (const type of ["range", "checkbox", "color"]) assert.equal(isTextField({ tagName: "INPUT", type }), false, type);
assert.equal(isTextField({ tagName: "BUTTON", type: "submit" }), false);
assert.equal(isTextField({ tagName: "DIV" }), false);
assert.equal(isTextField(null), false);
console.log("keys.test ok");
