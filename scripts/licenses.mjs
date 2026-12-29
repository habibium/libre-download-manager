// Writes licenses/rust-libraries.txt, which every package brings along. Needs Node.js 22, and to write also
// cargo-about: https://github.com/EmbarkStudios/cargo-about
// Usage: node scripts/licenses.mjs           after a change of the libraries in Cargo.lock
//        node scripts/licenses.mjs --check   fails if one is missing in the file

import { execFile } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { promisify } from "node:util";

const root = resolve(import.meta.dirname, "..");
const file = join(root, "licenses/rust-libraries.txt");
const PROGRAMS = ["ldm-cli", "ldmd", "ldm-native-host"];
const SHIPPED = {
  "x86_64-unknown-linux-gnu": [...PROGRAMS, "ldm-gtk"],
  "x86_64-pc-windows-msvc": PROGRAMS,
  "aarch64-pc-windows-msvc": PROGRAMS,
  "x86_64-apple-darwin": PROGRAMS,
  "aarch64-apple-darwin": PROGRAMS,
  "aarch64-apple-ios": ["ldm-ffi"],
  "aarch64-linux-android": ["ldm-ffi"],
  "armv7-linux-androideabi": ["ldm-ffi"],
  "x86_64-linux-android": ["ldm-ffi"],
};
const RULE = "=".repeat(80);

function fail(message) {
  console.error(`licenses.mjs: ${message}`);
  process.exit(1);
}

async function run(program, ...args) {
  try {
    const options = { cwd: root, maxBuffer: 2 ** 28 };
    return (await promisify(execFile)(program, args, options)).stdout;
  } catch (error) {
    return fail(error.code === "ENOENT" ? `${program} is missing` : error.stderr || error.message);
  }
}

/** "name version" of everything from others that is linked into a program. */
async function shippedLibraries() {
  const lists = await Promise.all(
    Object.entries(SHIPPED).map(([target, packages]) =>
      run("cargo", "tree", "--locked", "--edges=normal,no-proc-macro", "--prefix=none", "--format={p}",
        `--target=${target}`, ...packages.map((name) => `--package=${name}`))),
  );
  // Our own ones have their folder behind the version.
  const lines = lists.flatMap((list) => list.split("\n")).filter((line) => line && !line.includes(" (/"));
  return new Set(lines.map((line) => line.split(" ", 2).join(" ").replace(" v", " ")));
}

async function write(shipped) {
  const targets = Object.keys(SHIPPED).map((target) => `--target=${target}`);
  const about = JSON.parse(
    await run("cargo-about", "generate", "--workspace", "--locked", "--fail", "--format=json",
      "--config=scripts/about.toml", ...targets),
  );
  const authors = new Map(about.crates.map(({ package: { name, version, authors } }) => [`${name} ${version}`, authors]));
  const chosen = new Map();
  const texts = [];
  for (const { id, text, used_by } of about.licenses) {
    const names = used_by.map(({ crate }) => `${crate.name} ${crate.version}`).filter((name) => shipped.has(name));
    if (names.length === 0) continue;
    for (const name of names) chosen.set(name, [...(chosen.get(name) ?? []), id]);
    // What cargo-about puts in for a library that comes without the text.
    const holders = [...new Set(names.flatMap((name) => authors.get(name)))].join(", ");
    const complete = text.replace("<year> <copyright holders>", holders || "the authors");
    texts.push({ id, text: complete.trim().replaceAll("\r\n", "\n"), names: [...new Set(names)].sort() });
  }
  const missing = [...shipped].filter((name) => !chosen.has(name));
  if (missing.length > 0) fail(`found no licence for ${missing.join(", ")}`);

  const sources = new Map(
    about.crates.map(({ package: { name, version, repository } }) => [
      `${name} ${version}`,
      repository ?? `https://crates.io/crates/${name}`,
    ]),
  );
  const list = [...shipped].sort().map((name) => `${name}: ${[...new Set(chosen.get(name))].sort().join(", ")}\n    ${sources.get(name)}`);
  texts.sort((a, b) => a.id.localeCompare(b.id) || a.names[0].localeCompare(b.names[0]));
  const parts = [
    "Libre Download Manager is built with these libraries of other projects, written in Rust. Not every package\n" +
      "contains all of them. Below the list are the texts of their licences.\n\n" +
      "It also contains the standard library of Rust, https://github.com/rust-lang/rust, by the Rust project and its\n" +
      "contributors, under the MIT license or the Apache License 2.0.\n\n" +
      list.join("\n"),
    ...texts.map(({ id, text, names }) => `${id}\n${names.join(", ")}\n\n${text}`),
  ];
  writeFileSync(file, `${parts.join(`\n\n${RULE}\n\n`)}\n`);
  console.log(`${shipped.size} libraries, ${texts.length} texts`);
}

const shipped = await shippedLibraries();
if (process.argv[2] === "--check") {
  const listed = new Set(readFileSync(file, "utf8").split(`\n${RULE}\n`, 1)[0].match(/^\S+ \d\S*(?=: )/gm));
  const missing = [...shipped].filter((name) => !listed.has(name));
  if (missing.length > 0) fail(`licenses/rust-libraries.txt lacks ${missing.join(", ")}; run node scripts/licenses.mjs`);
  console.log(`All ${shipped.size} libraries are listed`);
} else if (process.argv.length > 2) {
  fail("usage: node scripts/licenses.mjs [--check]");
} else {
  await write(shipped);
}
