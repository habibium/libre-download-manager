// Builds the Windows installer. Needs Node.js 22 and Inno Setup 6.7 or newer; outside of
// Windows, Inno Setup runs in Wine. docs/windows-installer.md describes the staging folder.

import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

const USAGE = `Usage: node scripts/windows/package.mjs [options]

  --arch x64|arm64           Default: x64
  --programs <folder>        With ldm.exe, ldmd.exe and ldm-native-host.exe.
                             Default: target/<arch>-pc-windows-msvc/release, or
                             target/release if there is none
  --app <folder>             The published WinUI app.
                             Default: apps/windows/artifacts/<arch>
  --without-app              Leave the app out, for tests
  --prerequisites <folder>   Installers to run first, see docs/windows-installer.md
  --stage <folder>           Default: target/installer/<arch>. Is emptied first
  --stage-only               Stop when the staging folder is complete, for example to sign
  --use-stage                Take the staging folder as it is
  --out <folder>             Default: target/installer
  --iscc <file>              Compiler of Inno Setup. Default: $ISCC, then the usual places
  --sign <command>           Signs the installer; $f stands for the file. The programs have to
                             be signed before
`;

const APP = "LibreDownloadManager.exe";
const PROGRAMS = ["ldm.exe", "ldmd.exe", "ldm-native-host.exe"];
/** Of what a published app contains. */
const APP_LICENSES = ["dotnet.txt", "windows-app-sdk.txt", "webview2.txt"].map((name) => `licenses/${name}`);
const LICENSES = { "LICENSE.txt": "LICENSE", "LICENSE-EXCEPTION.txt": "LICENSE-EXCEPTION", "rust-libraries.txt": "licenses/rust-libraries.txt" };
const TARGETS = { x64: "x86_64-pc-windows-msvc", arm64: "aarch64-pc-windows-msvc" };
/** The machine that a program is for, from its header. */
const MACHINES = { x64: 0x8664, arm64: 0xaa64 };

const root = resolve(import.meta.dirname, "../..");
const isWindows = process.platform === "win32";

function fail(message) {
  console.error(`package.mjs: ${message}`);
  process.exit(1);
}

function options() {
  try {
    return parseArgs({
      options: {
        app: { type: "string" },
        arch: { type: "string", default: "x64" },
        help: { type: "boolean", short: "h" },
        iscc: { type: "string", default: process.env.ISCC },
        out: { type: "string", default: join(root, "target/installer") },
        prerequisites: { type: "string" },
        programs: { type: "string" },
        sign: { type: "string" },
        stage: { type: "string" },
        "stage-only": { type: "boolean" },
        "use-stage": { type: "boolean" },
        "without-app": { type: "boolean" },
      },
    }).values;
  } catch (error) {
    fail(`${error.message}\n\n${USAGE}`);
  }
}

function machine(program) {
  const file = readFileSync(program);
  return file.readUInt16LE(file.readUInt32LE(0x3c) + 4);
}

function copy(from, to, options) {
  if (!existsSync(from)) {
    fail(`${from} is missing`);
  }
  cpSync(from, to, options);
}

function fillStage(stage, args) {
  rmSync(stage, { recursive: true, force: true });
  const target = join(stage, "app");
  mkdirSync(target, { recursive: true });
  if (!args["without-app"]) {
    const app = args.app ?? join(root, "apps/windows/artifacts", args.arch);
    copy(app, target, { recursive: true, filter: (file) => !file.endsWith(".pdb") });
  }
  const folders = [join(TARGETS[args.arch], "release"), "release"].map((folder) => join(root, "target", folder));
  const programs = args.programs ?? folders.find((folder) => existsSync(join(folder, "ldmd.exe"))) ?? folders[0];
  for (const program of PROGRAMS) {
    copy(join(programs, program), join(target, program));
  }
  copy(join(root, "extension"), join(target, "extension"), { recursive: true });
  for (const [name, source] of Object.entries(LICENSES)) {
    copy(join(root, source), join(target, "licenses", name));
  }
  if (args.prerequisites) {
    copy(args.prerequisites, join(stage, "prerequisites"), { recursive: true });
  }
}

function checkStage(stage, args) {
  const needed = [
    ...PROGRAMS,
    "extension/manifest.json",
    ...Object.keys(LICENSES).map((name) => `licenses/${name}`),
    ...(args["without-app"] ? [] : [APP, ...APP_LICENSES]),
  ];
  for (const file of needed) {
    const path = join(stage, "app", file);
    if (!existsSync(path)) {
      fail(`${path} is missing`);
    }
    if (file.endsWith(".exe") && machine(path) !== MACHINES[args.arch]) {
      fail(`${path} is not built for ${args.arch}`);
    }
  }
}

function compiler(args) {
  if (args.iscc) {
    return args.iscc;
  }
  const folders = isWindows
    ? [process.env["ProgramFiles(x86)"], process.env.ProgramFiles, join(process.env.LOCALAPPDATA ?? "", "Programs")]
    : [];
  const candidates = folders
    .filter(Boolean)
    .flatMap((folder) => ["Inno Setup 6", "Inno Setup 7"].map((name) => join(folder, name, "ISCC.exe")));
  return candidates.find(existsSync) ?? fail("cannot find Inno Setup; use --iscc or set ISCC");
}

/** Wine shows the whole file system as drive Z. */
function native(path) {
  return isWindows ? path : `Z:${resolve(path).replaceAll("/", "\\")}`;
}

function build(stage, out, args) {
  const version = readFileSync(join(root, "Cargo.toml"), "utf8").match(/^version = "([^"]+)"/m)[1];
  const parameters = [
    "/Qp",
    `/DVersion=${version}`,
    `/DArch=${args.arch}`,
    `/DStage=${native(stage)}`,
    `/DOutput=${native(out)}`,
    ...(args.sign ? ["/DSign", `/Sldm=${args.sign}`] : []),
    native(join(root, "packaging/windows/setup.iss")),
  ];
  const iscc = compiler(args);
  const [command, ...rest] = isWindows ? [iscc] : ["wine", iscc];
  const result = spawnSync(command, [...rest, ...parameters], { stdio: ["ignore", "inherit", "inherit"] });
  if (result.status !== 0) {
    fail(result.error?.message ?? `Inno Setup failed with code ${result.status}`);
  }
  const installer = join(out, `LibreDownloadManager-${version}-${args.arch}-setup.exe`);
  console.log(`${installer} (${(statSync(installer).size / 1e6).toFixed(2)} MB)`);
}

const args = options();
if (args.help) {
  console.log(USAGE);
  process.exit();
}
if (!(args.arch in TARGETS)) {
  fail(`unknown architecture ${args.arch}`);
}
const stage = resolve(args.stage ?? join(root, "target/installer", args.arch));
const out = resolve(args.out);
if (!args["use-stage"]) {
  fillStage(stage, args);
}
checkStage(stage, args);
console.log(`Staged ${readdirSync(join(stage, "app"), { recursive: true }).length} entries in ${stage}`);
if (!args["stage-only"]) {
  build(stage, out, args);
}
