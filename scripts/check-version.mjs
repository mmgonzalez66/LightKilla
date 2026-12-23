// Comprueba que todo lleva el mismo número de versión. Con una etiqueta por delante del programa, cada PC
// reinstalaría esa versión cada pocos minutos.
// Uso: node scripts/check-version.mjs [etiqueta, como v1.2.3]
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (file) => readFileSync(join(root, file), "utf8");
const tag = process.argv[2];

const cargo = spawnSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], {
  cwd: root,
  encoding: "utf8",
  stdio: ["ignore", "pipe", "inherit"],
});
if (cargo.status !== 0) {
  console.error(`cargo metadata ha fallado: ${cargo.error?.message ?? `código ${cargo.status}`}`);
  process.exit(1);
}

// Se suma a tauri.conf.json al crear el instalador, y su número mandaría sobre el que se compara aquí.
if (JSON.parse(read("src-tauri/tauri.bundle.conf.json")).version !== undefined) {
  console.error("src-tauri/tauri.bundle.conf.json no puede llevar `version`: va en tauri.conf.json.");
  process.exit(1);
}

const found = [
  // Paquete a paquete: es el número que acaba dentro de cada programa.
  ...JSON.parse(cargo.stdout).packages.map(({ name, version }) => [`Cargo.toml (${name})`, version]),
  ["package.json", JSON.parse(read("package.json")).version],
  ["src-tauri/tauri.conf.json", JSON.parse(read("src-tauri/tauri.conf.json")).version],
  // La primera entrada con número: encima puede haber cambios sin publicar.
  ["CHANGELOG.md", /^## \[(\d+\.\d+\.\d+)\]/m.exec(read("CHANGELOG.md"))?.[1]],
];
const [[, version]] = found;
if (found.some(([, other]) => other !== version) || (tag !== undefined && tag !== `v${version}`)) {
  console.error("Los números de versión no coinciden:");
  for (const [where, number] of found) console.error(`  ${where}: ${number ?? "ninguno"}`);
  if (tag !== undefined) console.error(`  Etiqueta: ${tag}`);
  process.exit(1);
}
console.log(`Todo lleva la versión ${version}`);
