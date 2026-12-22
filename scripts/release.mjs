// Crea el instalador de Windows en target/release/bundle/nsis.
// Uso: npx -y pnpm@10 release
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const app = join(root, "target/release/lightkilla.exe");
const service = join(root, "target/release/lightkilla-servicio.exe");
const installers = join(root, "target/release/bundle/nsis");
const tauri = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");

const fail = (why) => {
  console.error(why);
  process.exit(1);
};
const run = (name, command, args, stdio = "inherit") => {
  const { error, status, stdout } = spawnSync(command, args, { cwd: root, stdio, encoding: "utf8" });
  if (error) fail(`No se ha podido ejecutar ${name}: ${error.message}`);
  if (status !== 0) fail(`${name} ha fallado (código ${status}).`);
  return stdout;
};

// Si algo falla, que no quede un instalador anterior con el mismo nombre.
rmSync(installers, { recursive: true, force: true });

run("check-version.mjs", process.execPath, [join(root, "scripts/check-version.mjs")]);
run("licenses.mjs", process.execPath, [join(root, "scripts/licenses.mjs")]);

// Los ejecutables guardan la ruta de cada archivo del código, para los avisos de error. Aquí se cambian las
// de este PC por nombres neutros. Va con `--config`, que se suma a .cargo/config.toml: `RUSTFLAGS` lo anularía.
const sysroot = run("rustc", "rustc", ["--print", "sysroot"], ["ignore", "pipe", "inherit"]).trim();
const remap = [
  [root.replace(/[\\/]$/, ""), "lightkilla"],
  [process.env.CARGO_HOME ?? join(homedir(), ".cargo"), "cargo"],
  [sysroot, "rust"],
].map(([from, to]) => `--remap-path-prefix=${from}=${to}`);
const cargoConfig = ["--config", `target.x86_64-pc-windows-msvc.rustflags=${JSON.stringify(remap)}`];

// Tauri solo compila la app. El servicio se borra antes para no empaquetar nunca uno anterior.
rmSync(service, { force: true });
run("cargo", "cargo", ["build", "--release", "-p", "lightkilla-service", ...cargoConfig]);
if (!existsSync(service)) fail(`Falta ${service}: no se crea el instalador.`);

run("tauri", process.execPath, [
  ...[tauri, "build", "--config", "src-tauri/tauri.bundle.conf.json"],
  ...["--", ...cargoConfig],
]);

// La carpeta del usuario, con cualquier separador, en UTF-8 y en UTF-16 (empiece en byte par o impar).
const home = new RegExp(
  homedir()
    .split(/[\\/]+/)
    .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .join("[\\\\/]+"),
  "i",
);
for (const file of [app, service]) {
  const bytes = readFileSync(file);
  const texts = [bytes.toString("utf8"), bytes.toString("utf16le"), bytes.subarray(1).toString("utf16le")];
  if (texts.some((text) => home.test(text))) {
    rmSync(installers, { recursive: true, force: true });
    fail(`${file} lleva dentro la carpeta del usuario: se ha borrado el instalador.`);
  }
}
