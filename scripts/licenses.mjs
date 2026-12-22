// Escribe LICENSES/DEPENDENCIAS.txt: licencia y copyright de las bibliotecas que van dentro de LightKilla.
// Falla si alguna no tiene una licencia conocida o le falta el texto. No instala nada.
// Uso: node scripts/licenses.mjs
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const root = fileURLToPath(new URL("..", import.meta.url));
const target = "x86_64-pc-windows-msvc";

// Licencias que permiten incluir la biblioteca en un programa MIT si se acompaña su texto.
const KNOWN = new Set(
  "0BSD Apache-2.0 BSD-3-Clause CC0-1.0 ISC MIT MIT-0 MPL-2.0 OFL-1.1 Unicode-3.0 Unlicense Zlib".split(" "),
);
// Crates que se publican sin el archivo de su licencia: el crate con el mismo texto, o su copyright (MIT).
const SAME_TEXT = { "alloc-stdlib": "alloc-no-stdlib", selectors: "cssparser" };
const MIT_COPYRIGHT = {
  "webview2-com": "Copyright (c) 2021 Bill Avery",
  "webview2-com-macros": "Copyright (c) 2021 Bill Avery",
  "webview2-com-sys": "Copyright (c) 2021 Bill Avery",
};
// Lo que la biblioteca estándar de Rust usa de otros en Windows (library/std/Cargo.toml).
const STD_CRATES = ["cfg-if", "hashbrown", "rustc-demangle"];

const fail = (why) => {
  console.error(why);
  process.exit(1);
};
const run = (command, args) => {
  const { error, status, stdout } = spawnSync(command, args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 1 << 28,
    stdio: ["ignore", "pipe", "inherit"],
  });
  if (error || status !== 0) fail(`${command} ${args[0]} ha fallado: ${error?.message ?? `código ${status}`}`);
  return stdout;
};
const tidy = (text) => text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").replace(/^\n+|\n+$/g, "");
const licenseFiles = (dir) =>
  readdirSync(dir)
    .filter((name) => /^(licen[cs]e|copying|copyright|notice|unlicense)/i.test(name))
    .sort()
    .map((name) => tidy(readFileSync(join(dir, name), "utf8")));
/** El texto de la licencia MIT, con otro copyright. */
const mit = (copyright) => tidy(readFileSync(join(root, "LICENSE"), "utf8")).replace(/^Copyright.*$/m, copyright);

/** Las dependencias normales de los dos ejecutables, también las que solo se usan al compilar. */
function rustCrates() {
  const tree = run("cargo", [
    ...["tree", "--locked", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}"],
    ...["-p", "lightkilla", "-p", "lightkilla-service"],
  ]);
  const used = new Set([...tree.matchAll(/^(\S+) v(\S+)/gm)].map(([, name, version]) => `${name} ${version}`));
  const metadata = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", target]));

  const crates = metadata.packages
    .filter(({ name, version, source }) => used.has(`${name} ${version}`) && source !== null)
    .map(({ name, version, license, manifest_path }) => ({
      name,
      version,
      license,
      url: `https://crates.io/crates/${name}/${version}`,
      texts: licenseFiles(dirname(manifest_path)),
    }));
  for (const crate of crates.filter(({ texts }) => texts.length === 0)) {
    if (SAME_TEXT[crate.name]) crate.texts = crates.find(({ name }) => name === SAME_TEXT[crate.name])?.texts ?? [];
    if (MIT_COPYRIGHT[crate.name]) crate.texts = [mit(MIT_COPYRIGHT[crate.name])];
  }
  return crates;
}

/** La biblioteca estándar de Rust, según el aviso que acompaña al compilador. */
function rustStd() {
  const notice = join(run("rustc", ["--print", "sysroot"]).trim(), "share/doc/rust/COPYRIGHT-library.html");
  if (!existsSync(notice)) fail(`Falta ${notice}, con las licencias de la biblioteca estándar de Rust.`);
  const plain = (html) =>
    tidy(
      html
        .replace(/<[^>]*>/g, "")
        .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(code))
        .replace(/&lt;/g, "<")
        .replace(/&gt;/g, ">")
        .replace(/&quot;/g, '"')
        .replace(/&amp;/g, "&"),
    );
  const [own, ...others] = readFileSync(notice, "utf8").replace(/\r\n/g, "\n").split("<h3>📦 ");
  const summary = plain(own.slice(own.indexOf('<h2 id="short-version">'), own.indexOf('<h2 id="out-of-tree')));
  const version = run("rustc", ["--version"]).split(" ")[1];
  const std = {
    name: "Biblioteca estándar de Rust",
    version,
    license: "MIT OR Apache-2.0",
    url: "https://github.com/rust-lang/rust",
    texts: [
      summary.replace(/^[ \t]+/gm, "").replace(/\n{2,}/g, "\n"),
      mit("Copyright (c) The Rust Project Developers (see https://thanks.rust-lang.org)"),
    ],
  };
  return [
    std,
    ...STD_CRATES.flatMap((name) => {
      // Puede haber varias versiones en el aviso: van todas.
      const found = others.filter((html) => new RegExp(`^${name}-\\d`).test(html));
      if (found.length === 0) fail(`El aviso de Rust no nombra ${name}.`);
      return found.map((html) => ({
        name: `${name} (en la biblioteca estándar)`,
        version: html.slice(name.length + 1, html.indexOf("<")),
        license: plain(html.match(/<b>License:<\/b>(.*)<\/p>/)[1]).trim(),
        url: `https://crates.io/crates/${name}`,
        texts: [...html.matchAll(/<pre>([\s\S]*?)<\/pre>/g)].map(([, text]) => plain(text)),
      }));
    }),
  ];
}

/** Los paquetes de JavaScript de los que queda algo en `dist`: se compila la interfaz sin escribirla. */
async function jsPackages() {
  const { output } = await build({ root, logLevel: "warn", build: { write: false } });
  const files = output.flatMap((file) =>
    file.type === "chunk" ? Object.keys(file.modules) : file.originalFileNames.map((name) => join(root, name)),
  );
  const vite = dirname(createRequire(import.meta.url).resolve("vite/package.json"));
  const rolldown = dirname(createRequire(join(vite, "package.json")).resolve("rolldown/package.json"));
  const dirs = new Set();
  for (const file of files) {
    const inside = file.replace(/\\/g, "/").match(/^.*\/node_modules\/(?:@[^/]+\/)?[^/]+/);
    if (inside) dirs.add(inside[0]);
    // Los trozos de código que añade el propio compilador.
    else if (file.startsWith("\0vite/")) dirs.add(vite);
    else if (file.startsWith("\0rolldown/")) dirs.add(rolldown);
    else if (file.startsWith("\0")) fail(`No se sabe de qué paquete sale ${JSON.stringify(file)}.`);
  }
  return [...dirs].map((dir) => {
    const { name, version, license } = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    // El de Vite sigue con las licencias de sus herramientas, que no llegan a `dist`.
    const texts = licenseFiles(dir).map((text) => tidy(text.split("\n# Licenses of bundled dependencies")[0]));
    return { name, version, license, url: `https://www.npmjs.com/package/${name}/v/${version}`, texts };
  });
}

const byName = (a, b) => (`${a.name} ${a.version}` < `${b.name} ${b.version}` ? -1 : 1);
const groups = [
  ["Rust", [...rustStd(), ...rustCrates().sort(byName)]],
  ["JavaScript y tipografías", (await jsPackages()).sort(byName)],
];
const all = groups.flatMap(([, packages]) => packages);

const problems = all.flatMap(({ name, version, license, texts }) => {
  const unknown = (license ?? "").split(/[\s()/]+|\b(?:OR|AND)\b/).filter((id) => id && !KNOWN.has(id));
  if (!license) return [`${name} ${version}: no dice su licencia`];
  if (unknown.length > 0) return [`${name} ${version}: licencia sin revisar (${unknown.join(", ")})`];
  return texts.length === 0 ? [`${name} ${version}: falta el texto de su licencia (${license})`] : [];
});
if (problems.length > 0) fail(problems.join("\n"));

// Muchas comparten el texto exacto: se escribe una vez, con la lista de quienes lo usan.
const texts = new Map();
for (const { name, version, texts: own } of all) {
  for (const text of new Set(own)) {
    const key = text.replace(/\s+/g, " ").toLowerCase();
    if (!texts.has(key)) texts.set(key, { text, users: new Set() });
    texts.get(key).users.add(`${name} ${version}`);
  }
}

const rule = "=".repeat(100);
const file = join(root, "LICENSES/DEPENDENCIAS.txt");
writeFileSync(
  file,
  `${[
    "BIBLIOTECAS QUE USA LIGHTKILLA",
    "",
    "Lo crea scripts/licenses.mjs: no se edita a mano. Primero va la lista y después los textos de licencia y",
    "copyright, cada uno con las bibliotecas que lo usan. Algunas de Rust solo intervienen al compilar.",
    "",
    "Van sin modificar. El código fuente de cada una, incluidas las que llevan licencia MPL-2.0, está en su enlace.",
    ...groups.flatMap(([title, packages]) => [
      "",
      `${title} (${packages.length})`,
      "",
      ...packages.map(({ name, version, license, url }) => `- ${name} ${version} | ${license} | ${url}`),
    ]),
    ...[...texts.values()].flatMap(({ text, users }) => ["", rule, `Lo usan: ${[...users].join(", ")}`, rule, "", text]),
  ].join("\n")}\n`,
);
console.log(`${file}: ${all.length} bibliotecas, ${texts.size} textos`);
