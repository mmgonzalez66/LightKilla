// Comprueba que los estilos y los fondos copiados de Display00 siguen idénticos, byte a byte.
// Uso: node scripts/check-display00.mjs <carpeta de Display00, con finales de línea LF>
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const reference = process.argv[2];
if (!reference) {
  console.error("Uso: node scripts/check-display00.mjs <carpeta de Display00>");
  process.exit(2);
}
const here = fileURLToPath(new URL("..", import.meta.url));

const art = "src/assets/anime";
const files = [
  "src/App.css",
  "src/components/dialogs.css",
  "src/components/themepicker.css",
  "src/components/whatsnew.css",
  ...["theme", "themes", "vision", "vision-dialogs", "anime"].map((name) => `src/styles/${name}.css`),
  // De las dos carpetas: que tampoco falte ni sobre ninguno.
  ...new Set([here, reference].flatMap((root) => readdirSync(join(root, art))).map((name) => `${art}/${name}`)),
];

const read = (root, file) => {
  try {
    return readFileSync(join(root, file));
  } catch {
    return null;
  }
};
const different = files.filter((file) => {
  const [copy, original] = [read(here, file), read(reference, file)];
  return !copy || !original || !copy.equals(original);
});

for (const file of different) console.error(`Distinto: ${file}`);
console.log(`${files.length} archivos comparados, ${different.length} diferencias`);
process.exitCode = different.length > 0 ? 1 : 0;
