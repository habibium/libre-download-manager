// Installs with a real installer, takes over a download as a browser would, kills and replaces
// the engine while it downloads, and checks that uninstalling leaves nothing but the user's data.
// Usage: node scripts/windows/test-install.mjs <setup.exe> <folder of ldm-testserver.exe>
//
// Uses the regular folders and registry entries of the current user, so it refuses to run where
// the app is in use. Outside of Windows everything runs in Wine, in the prefix of $WINEPREFIX.

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const APP_ID = "io.github.habibium.LibreDownloadManager";
const HOST = "io.github.habibium.libre_download_manager";
/** Below the settings of the current user. */
const key = (...parts) => ["HKCU", "Software", ...parts].join("\\");
const RUN = key("Microsoft", "Windows", "CurrentVersion", "Run");
/** The value that starts the engine when the user signs in. */
const LOGIN = "Libre Download Manager";
const UNINSTALL = key("Microsoft", "Windows", "CurrentVersion", "Uninstall", `${APP_ID}_is1`);
const VENDORS = [
  "Chromium",
  "Google\\Chrome",
  "BraveSoftware\\Brave-Browser",
  "Vivaldi",
  "Microsoft\\Edge",
  "Mozilla",
];
const hostKey = (vendor, host = HOST) => key(vendor, "NativeMessagingHosts", host);
const SILENT = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];
const TORRENT = "LibreDownloadManager.Torrent";
const MAGNET = "LibreDownloadManager.Magnet";
const CAPABILITIES = key("LibreDownloadManager", "Capabilities");
/** Another program that opens torrents. */
const OTHER = "com.example.torrents";
const TIMEOUT = 60_000;

const isWindows = process.platform === "win32";
const [setup, testPrograms] = process.argv.slice(2).map((file) => path.resolve(file));
assert(setup && testPrograms, "usage: test-install.mjs <setup.exe> <folder of ldm-testserver.exe>");

/** What the programs call a file of this system, and the other way round. */
const inside = (file) => (isWindows ? file : `Z:${file.replaceAll("/", "\\")}`);
const outside = (file) => {
  const unix = file.replaceAll("\\", "/");
  return isWindows ? file : unix.replace(/^Z:/i, "").replace(/^C:/i, `${process.env.WINEPREFIX}/drive_c`);
};

function start(program, args = [], options = {}) {
  const command = isWindows ? [program, args] : ["wine", [program, ...args]];
  return spawn(...command, { stdio: ["ignore", "pipe", "inherit"], ...options });
}

function run(program, args = [], options = {}) {
  const command = isWindows ? [program, args] : ["wine", [program, ...args]];
  // Wine passes its own standard error on to the engine, and this would wait for its end.
  const stdio = ["pipe", "pipe", isWindows ? "pipe" : "ignore"];
  const result = spawnSync(...command, { timeout: TIMEOUT, maxBuffer: 1 << 26, stdio, ...options });
  if (result.error) {
    throw new Error(`${program} ${args.join(" ")}: ${result.error.message}`);
  }
  const [text, error] = [result.stdout, result.stderr ?? ""].map((output) => output.toString().trim());
  return { code: result.status, output: result.stdout, text, error };
}

function succeed(program, args, options) {
  const result = run(program, args, options);
  assert.equal(result.code, 0, `${program} ${args.join(" ")}: ${result.text} ${result.error}`);
  return result.text;
}

const registry = (name, ...value) => run("reg.exe", ["query", name, ...value]);
const exists = (name) => registry(name).code === 0;
/** Without a name, the default value. Empty if there is none. */
const value = (name, of) => /REG_SZ[ \t]+(.*)/.exec(registry(name, ...(of ? ["/v", of] : ["/ve"])).text)?.[1].trim() ?? "";
const openWith = (type) => value(key("Classes", type, "shell", "open", "command"));
const userPath = () => registry("HKCU\\Environment", "/v", "Path").text.match(/REG_\w+\s+(.*)/)?.[1].trim() ?? "";
const variable = (name) => succeed("cmd.exe", ["/d", "/c", `echo %${name}%`]);

function enginePids() {
  const { stdout } = isWindows
    ? spawnSync("tasklist.exe", ["/FI", "IMAGENAME eq ldmd.exe", "/FO", "CSV", "/NH"])
    : spawnSync("pgrep", ["-f", String.raw`^[A-Z]:\\.*\\ldmd\.exe`]);
  const numbers = isWindows ? /^"ldmd\.exe","(\d+)"/gm : /^(\d+)$/gm;
  return [...stdout.toString().matchAll(numbers)].map((match) => Number(match[1]));
}

async function eventually(what, condition) {
  const deadline = Date.now() + TIMEOUT;
  while (!(await condition())) {
    assert(Date.now() < deadline, `waited in vain for ${what}`);
    await sleep(50);
  }
}

const appData = variable("LOCALAPPDATA");
const folder = `${appData}\\Programs\\Libre Download Manager`;
const startMenu = `${variable("APPDATA")}\\Microsoft\\Windows\\Start Menu\\Programs`;
let hasApp;
const state = `${appData}\\libre-download-manager`;
const ldm = (...args) => succeed(`${folder}\\ldm.exe`, args);
const list = () => JSON.parse(ldm("list", "--json"));
const checksum = (file) => createHash("sha256").update(fs.readFileSync(file)).digest("hex");

/** Ends only when nobody holds the other end of the pipes any more, as in a browser. */
function askHost(request) {
  const body = Buffer.from(JSON.stringify(request));
  const length = Buffer.alloc(4);
  length.writeUInt32LE(body.length);
  const caller = ["chrome-extension://ipjajhlephhomffpfadnlfekakjcjiab/", "--parent-window=0"];
  const { output } = run(`${folder}\\ldm-native-host.exe`, caller, { input: Buffer.concat([length, body]) });
  assert.equal(output.readUInt32LE(0), output.length - 4, "not one complete frame");
  return JSON.parse(output.subarray(4));
}

async function step(name, action) {
  const started = Date.now();
  await action();
  console.log(`ok    ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`);
}

assert(!exists(UNINSTALL) && !fs.existsSync(outside(state)), "Libre Download Manager is in use here");
assert.deepEqual(enginePids(), [], "an engine is running");
const pathBefore = userPath();
/** On a build server there may be another program for them already. */
const isFree = !["magnet", ".torrent"].some((type) => exists(`HKCR\\${type}`) || exists(key("Classes", type)));

const server = start(path.join(testPrograms, "ldm-testserver.exe"), ["--port", "0"]);
let site;
server.stdout.on("data", (text) => (site ??= /^Index: (.*)\/$/m.exec(text)?.[1]));
process.on("exit", () => server.kill());
const expected = (file) => succeed(inside(path.join(testPrograms, "ldm-testserver.exe")), ["--sha256", file]).split(" ")[0];
await eventually("the test server", () => site);

await step("installs", async () => {
  succeed(inside(setup), SILENT);
  hasApp = fs.existsSync(outside(`${folder}\\LibreDownloadManager.exe`));
  for (const file of ["ldm.exe", "ldmd.exe", "ldm-native-host.exe", "extension\\manifest.json"]) {
    assert(fs.existsSync(outside(`${folder}\\${file}`)), `${file} is missing`);
  }
  for (const vendor of VENDORS) {
    const { text } = registry(hostKey(vendor), "/ve");
    const manifest = JSON.parse(fs.readFileSync(outside(/REG_SZ\s+(.*)/.exec(text)[1].trim())));
    assert.equal(manifest.path.toLowerCase(), `${folder}\\ldm-native-host.exe`.toLowerCase(), vendor);
    assert.equal(manifest.name, HOST);
    assert.equal(vendor === "Mozilla", "allowed_extensions" in manifest);
  }
  assert(userPath().toLowerCase().split(";").includes(folder.toLowerCase()), `not in PATH: ${userPath()}`);
  if (hasApp) {
    const shortcut = fs.readFileSync(outside(`${startMenu}\\Libre Download Manager.lnk`));
    // Wine does not save it.
    assert(!isWindows || shortcut.includes(Buffer.from(APP_ID, "utf16le")), "the shortcut lacks the application ID");
  }
  assert.deepEqual(enginePids(), [], "installing started an engine");
});

function checkTorrents(areOurs) {
  const command = areOurs ? `"${folder}\\LibreDownloadManager.exe" "%1"` : "";
  for (const type of [TORRENT, MAGNET]) {
    assert.equal(openWith(type).toLowerCase(), command.toLowerCase(), type);
  }
  assert.equal(exists(CAPABILITIES), areOurs);
  assert.equal(value(key("RegisteredApplications"), "Libre Download Manager") !== "", areOurs);
  assert.equal(value(key("Classes", ".torrent")) === TORRENT, areOurs);
  assert.equal(openWith("magnet").includes("LibreDownloadManager.exe"), areOurs);
}

await step("opens magnet links and torrent files", async () => {
  checkTorrents(hasApp && isFree);
});

const downloads = {};
await step("takes over a download from a browser", async () => {
  assert.equal(askHost({ type: "ping" }).ok, true);
  assert.equal(enginePids().length, 1);
  downloads.folder = ldm("settings", "download-dir");
  const { ok, id, error } = askHost({ type: "add", url: `${site}/small.bin`, cookies: "session=topsecret" });
  assert(ok, error);
  ldm("follow", String(id));
  assert.equal(checksum(outside(list()[0].directory + "\\small.bin")), expected("/small.bin"));
  const refused = askHost({ type: "add", url: `${site}/no-such-file` });
  assert.equal(refused.ok, false);
  assert.match(refused.error, /404/);
  assert.equal(list().length, 1);
  // The name under which Windows shows the notification.
  await eventually("a notification", () => exists(key("Classes", "AppUserModelId", APP_ID)));
  await sleep(500);
  const log = fs.readFileSync(outside(`${state}\\engine.log`), "utf8");
  assert(!log.includes("topsecret"));
  // Wine has none, and a build server may have nobody to show it to.
  const problem = /^cannot show a notification.*/m.exec(log);
  if (problem) {
    console.log(`note  ${problem[0]}`);
  }
});

const startsAtLogin = () => value(RUN, LOGIN);
await step("starts when the user signs in, if that is wanted", async () => {
  assert.equal(startsAtLogin(), "", "somebody has asked for that already");
  ldm("stop");
  await eventually("the end of the engine", () => enginePids().length === 0);
  const file = outside(`${state}\\settings.json`);
  const settings = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file)) : {};
  fs.writeFileSync(file, JSON.stringify({ ...settings, start_at_login: true }));
  assert.equal(list().length, 1);
  await eventually("the entry for the login", startsAtLogin);
  assert(startsAtLogin().toLowerCase().includes(`${folder}\\ldmd.exe`.toLowerCase()), startsAtLogin());
});

await step("opens the app", async () => {
  if (hasApp) {
    // Stays open: uninstalling has to close it.
    assert.deepEqual(askHost({ type: "open" }), { ok: true });
    // After an error at the start, a message about it keeps the program open.
    await sleep(3000);
    const report = outside(`${state}\\windows-app-error.log`);
    assert(!fs.existsSync(report), fs.existsSync(report) && fs.readFileSync(report, "utf8"));
  } else {
    assert.match(askHost({ type: "open" }).error, /LibreDownloadManager\.exe is missing/);
  }
});

let id;
await step("continues after the engine was killed", async () => {
  ldm("add", `${site}/plain.bin`, "--limit", "8M");
  id = list().at(-1).id;
  await eventually("progress", () => list().at(-1).downloaded > 20e6);
  const [old] = enginePids();
  process.kill(old, "SIGKILL");
  await eventually("the end of the engine", () => !enginePids().includes(old));
  const now = list().at(-1);
  assert(now.downloaded > 1e6, `starts over at ${now.downloaded}`);
  assert.notEqual(enginePids()[0], old);
});

await step("replaces a running engine", async () => {
  const [old] = enginePids();
  const before = list().at(-1).downloaded;
  succeed(inside(setup), SILENT);
  const now = enginePids();
  assert(now.length === 1 && now[0] !== old, `the engine was not replaced (${old}, ${now})`);
  const { state, downloaded } = list().at(-1);
  assert(["downloading", "connecting"].includes(state), `the download is ${state}`);
  assert(downloaded >= before, `went back from ${before} to ${downloaded}`);
  assert.equal(userPath().toLowerCase().split(folder.toLowerCase()).length, 2, `twice in PATH: ${userPath()}`);
  assert.notEqual(startsAtLogin(), "", "the entry for the login is gone");
  ldm("limit", String(id), "unlimited");
  ldm("follow", String(id));
  assert.equal(checksum(outside(list().at(-1).directory + "\\plain.bin")), expected("/plain.bin"));
});

await step("uninstalls", async () => {
  // An engine that is in use has to go as well.
  ldm("add", `${site}/plain.bin`, "--limit", "1M", "-o", "unfinished.bin");
  // Stays, because it belongs to another program.
  const other = hostKey("Google\\Chrome", "com.example.other");
  succeed("reg.exe", ["add", other, "/ve", "/d", "C:\\other.json", "/f"]);
  succeed("reg.exe", ["add", RUN, "/v", "com.example.other", "/d", "C:\\other.exe", "/f"]);
  succeed(`${folder}\\unins000.exe`, SILENT);
  await eventually("the end of the uninstaller", () => !fs.existsSync(outside(folder)));
  assert.deepEqual(enginePids(), [], "the engine still runs");
  // A separator at the end means nothing, and Setup leaves it out.
  assert.equal(userPath().replace(/;$/, ""), pathBefore.replace(/;$/, ""));
  assert(!fs.existsSync(outside(`${startMenu}\\Libre Download Manager.lnk`)), "the shortcut is still there");
  assert(exists(other), "removed the entry of another program");
  succeed("reg.exe", ["delete", other, "/f"]);
  assert.equal(startsAtLogin(), "", "the engine would still be started at login");
  assert.equal(value(RUN, "com.example.other"), "C:\\other.exe", "removed what another program starts at login");
  succeed("reg.exe", ["delete", RUN, "/v", "com.example.other", "/f"]);
  for (const vendor of VENDORS) {
    assert(!exists(hostKey(vendor)), `${vendor} is still registered`);
  }
  assert(!exists(UNINSTALL) && !exists(key("Classes", "AppUserModelId", APP_ID)));
  checkTorrents(false);
  if (isFree) {
    assert(!exists(key("Classes", ".torrent")) && !exists(key("Classes", "magnet")), "empty keys are left");
  }
  assert(fs.existsSync(outside(`${state}\\settings.json`)) || fs.existsSync(outside(`${state}\\downloads`)), "the state is gone");
  for (const file of ["small.bin", "plain.bin", "unfinished.bin.part"]) {
    assert(fs.existsSync(outside(`${downloads.folder}\\${file}`)), `${file} is gone`);
    fs.rmSync(outside(`${downloads.folder}\\${file}`));
  }
  fs.rmSync(outside(state), { recursive: true });
});

await step("leaves torrents to the program that has them", async () => {
  if (!hasApp || !isFree) {
    return;
  }
  const set = (name, text) => succeed("reg.exe", ["add", name, "/ve", "/d", text, "/f"]);
  const uninstall = async () => {
    succeed(`${folder}\\unins000.exe`, SILENT);
    await eventually("the end of the uninstaller", () => !fs.existsSync(outside(folder)));
  };
  set(key("Classes", OTHER, "shell", "open", "command"), "C:\\other.exe");
  set(key("Classes", ".torrent"), OTHER);
  succeed(inside(setup), SILENT);
  checkTorrents(false);
  assert.equal(value(key("Classes", ".torrent")), OTHER);
  await uninstall();

  succeed(inside(setup), [...SILENT, "/TASKS=torrentsinstead"]);
  checkTorrents(true);
  // The other program takes them back, and uninstalling must not undo that.
  set(key("Classes", ".torrent"), OTHER);
  await uninstall();
  assert.equal(value(key("Classes", ".torrent")), OTHER);
  assert(!exists(key("Classes", "magnet")) && !exists(key("Classes", TORRENT)));
  succeed("reg.exe", ["delete", key("Classes", ".torrent"), "/f"]);
  succeed("reg.exe", ["delete", key("Classes", OTHER), "/f"]);
  fs.rmSync(outside(state), { recursive: true, force: true });
});
process.exit();
