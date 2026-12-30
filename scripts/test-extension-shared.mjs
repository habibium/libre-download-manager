// What the extension's tests need in every browser: a throwaway home, the native host and engine,
// a web server, and a runner that spreads the checks over several browsers at the same time.

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";
import { gzipSync } from "node:zlib";

export const { values: options } = parseArgs({
  options: {
    release: { type: "boolean" },
    screenshots: { type: "string" },
    extension: { type: "string" },
    only: { type: "string", default: "" },
    shard: { type: "string" },
  },
});

const SHARDS = 4;
if (options.shard === undefined) {
  const shards = Array.from({ length: SHARDS }, (_, shard) => {
    const args = [...process.argv.slice(1), `--shard=${shard}`];
    return new Promise((resolve) => {
      spawn(process.execPath, args, { stdio: ["ignore", "inherit", "inherit"] }).on("exit", resolve);
    });
  });
  const codes = await Promise.all(shards);
  process.exit(codes.every((code) => code === 0) ? 0 : 1);
}
export const shard = Number(options.shard);

export const root = path.resolve(import.meta.dirname, "..");
export const extension = path.resolve(options.extension ?? path.join(root, "extension"));
export const programs = path.join(root, "target", options.release ? "release" : "debug");
const engineProgram = process.env.LDM_DAEMON ?? path.join(programs, "ldmd");

// Short, because a socket path may not exceed 108 bytes.
export const temp = fs.mkdtempSync(path.join(os.tmpdir(), "ldm-"));
export const dirs = {
  browser: path.join(temp, "browser"),
  engine: path.join(temp, "engine"),
  bin: path.join(temp, "bin"),
  other: path.join(temp, "other-extension"),
};
export const env = {
  ...process.env,
  HOME: temp,
  XDG_CONFIG_HOME: path.join(temp, "config"),
  // Keeps notifications off the desktop of whoever runs this.
  XDG_RUNTIME_DIR: temp,
  DBUS_SESSION_BUS_ADDRESS: "disabled:",
  LDM_STATE_DIR: path.join(temp, "state"),
  LDM_SOCKET: path.join(temp, "socket"),
  LDM_DAEMON: path.join(dirs.bin, "ldmd"),
  // Nobody outside is asked for the torrents in here.
  LDM_TORRENT_NODES: "",
};

// Web server

export const file = randomBytes(300_000);
/** Value of the `session` cookie, which must not turn up anywhere else. */
export const secret = randomBytes(12).toString("hex");
export const log = [];
const seen = new Set();

function attachment(name, extra = {}) {
  return {
    "content-type": "application/octet-stream",
    "content-disposition": `attachment; filename*=UTF-8''${encodeURIComponent(name)}`,
    ...extra,
  };
}

export function sendFile(request, response, name, headers = {}) {
  const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? "");
  const common = attachment(name, { "accept-ranges": "bytes", etag: '"1"', ...headers });
  if (!range) {
    response.writeHead(200, { ...common, "content-length": file.length }).end(file);
    return;
  }
  const start = Number(range[1]);
  const end = Math.min(range[2] ? Number(range[2]) : Infinity, file.length - 1);
  response
    .writeHead(206, {
      ...common,
      "content-length": end - start + 1,
      "content-range": `bytes ${start}-${end}/${file.length}`,
    })
    .end(file.subarray(start, end + 1));
}

/** A single file of five bytes that nobody has. */
const torrent = Buffer.concat([
  Buffer.from("d4:infod6:lengthi5e4:name8:real.txt12:piece lengthi16384e6:pieces20:"),
  randomBytes(20),
  Buffer.from("ee"),
]);
export const magnet = `magnet:?xt=urn:btih:${randomBytes(20).toString("hex")}&dn=A%20torrent%20%26%20more`;

export const torrents = () => engineList().filter(({ kind }) => kind === "torrent");

export function sendPage(response, body, headers = {}) {
  response.writeHead(200, { "content-type": "text/html; charset=utf-8", ...headers }).end(body);
}

export function sendUnsized(response, headers, body) {
  response.writeHead(200, headers);
  response.write(body.subarray(0, 1000));
  response.end(body.subarray(1000));
}

/** Hands the file out once, like links that hold a single-use token. */
export function singleUse(url, first, later) {
  return seen.has(url) ? later() : (seen.add(url), first());
}

export const routes = {
  "/": (_, response) => sendPage(response, "<!doctype html><title>Test</title><p>Test"),
  "/redirect": (_, response) => response.writeHead(302, { location: "/target/redirected.bin" }).end(),
  "/cookie.bin": (request, response) =>
    request.headers.cookie?.includes(`session=${secret}`)
      ? sendFile(request, response, "cookie.bin")
      : response.writeHead(403).end(),
  "/post.bin": (request, response) =>
    request.method === "POST"
      ? sendFile(request, response, "post.bin")
      : sendPage(response, "<p>This is not what the form returns"),
  "/once-403.bin": (request, response) =>
    singleUse(
      request.url,
      () => sendFile(request, response, "once-403.bin"),
      () => response.writeHead(403).end(),
    ),
  "/once-page.bin": (request, response) =>
    singleUse(
      request.url,
      () => sendFile(request, response, "once-page.bin"),
      () => sendPage(response, "<p>This link has expired"),
    ),
  "/once-unsized": (request, response) =>
    singleUse(
      request.url,
      () => sendUnsized(response, attachment("once-unsized"), file),
      () => sendPage(response, "<p>Please log in"),
    ),
  "/stalled.bin": (request, response) =>
    singleUse(
      request.url,
      () => sendFile(request, response, "stalled.bin"),
      () => {},
    ),
  "/example.torrent": (_, response) =>
    response
      .writeHead(200, { "content-type": "application/x-bittorrent", "content-length": torrent.length })
      .end(torrent),
  "/unsized.zip": (_, response) => sendUnsized(response, attachment("unsized.zip"), file),
  "/compressed.csv": (request, response) => {
    const accepts = (request.headers["accept-encoding"] ?? "").includes("gzip");
    const body = accepts ? gzipSync(file) : file;
    response
      .writeHead(200, {
        ...attachment("compressed.csv"),
        "content-length": body.length,
        ...(accepts && { "content-encoding": "gzip" }),
      })
      .end(body);
  },
  "/frame": (_, response) =>
    sendPage(response, '<a href="/partitioned.bin">x</a>', {
      "set-cookie": "part=itioned; Path=/; Secure; SameSite=None; HttpOnly; Partitioned",
    }),
  "/partitioned.bin": (request, response) =>
    /\bpart=itioned\b/.test(request.headers.cookie ?? "")
      ? sendFile(request, response, "partitioned.bin")
      : response.writeHead(403).end(),
  "/worker.js": (_, response) =>
    response
      .writeHead(200, { "content-type": "text/javascript" })
      .end(
        `addEventListener("install", () => skipWaiting());
         addEventListener("activate", (event) => event.waitUntil(clients.claim()));
         addEventListener("fetch", (event) => {
           if (event.request.url.endsWith("/generated.bin")) {
             event.respondWith(new Response("made by the page", {
               headers: { "content-disposition": "attachment", "content-type": "application/octet-stream" },
             }));
           }
         });`,
      ),
  "/generated.bin": (_, response) => sendPage(response, "<p>The app shell, whatever the address"),
};

const server = http.createServer((request, response) => {
  const { pathname } = new URL(request.url, "http://localhost");
  log.push({ path: pathname, method: request.method, headers: request.headers });
  const route = routes[pathname];
  if (route) route(request, response);
  else if (pathname.endsWith(".bin")) sendFile(request, response, decodeURIComponent(path.basename(pathname)));
  else response.writeHead(404).end();
});
server.keepAliveTimeout = 500;
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
export const { port } = server.address();
export const site = `http://127.0.0.1:${port}`;

export function engineRequests(pathname) {
  return log.filter((entry) => entry.path === pathname && !("sec-fetch-mode" in entry.headers));
}

// Native host and engine

export function ldm(...args) {
  const { status, stdout, stderr } = spawnSync(path.join(programs, "ldm"), args, { env, encoding: "utf8" });
  assert.equal(status, 0, stderr);
  return stdout;
}

export const engineList = () => JSON.parse(ldm("list", "--json"));

export function setEngine(available) {
  fs.rmSync(env.LDM_DAEMON, { force: true });
  if (available) fs.symlinkSync(engineProgram, env.LDM_DAEMON);
}

let otherEngine;

/** Puts something else in the place of the engine until `restoreEngine`. */
async function replaceEngine(start) {
  // Otherwise the extension could start a real one in between, which nobody would reach and which would keep the lock.
  setEngine(false);
  ldm("stop");
  fs.rmSync(env.LDM_SOCKET, { force: true });
  otherEngine = await start();
  await until("the other engine", () => fs.existsSync(env.LDM_SOCKET));
  setEngine(true);
}

export async function restoreEngine() {
  await otherEngine?.();
  otherEngine = undefined;
}

/** The engine that only pretends, with one of its scenes. */
export function useDemo(scene) {
  return replaceEngine(() => {
    const demo = spawn(path.join(programs, "ldm-demo"), [scene], { env, stdio: "ignore" });
    return () => {
      demo.kill();
      fs.rmSync(env.LDM_SOCKET, { force: true });
    };
  });
}

const protocol = /PROTOCOL_VERSION: u32 = (\d+)/.exec(
  fs.readFileSync(path.join(root, "crates/ldm-ipc/src/protocol.rs"), "utf8"),
)[1];

export const refusal = (code, message) => ({ refused: { code, message } });

export const downloadInfo = (more) => ({
  id: 1, url: "", filename: "a.bin", directory: "/", state: "downloading", total: null, downloaded: 0, speed: 0,
  eta_seconds: null, connections: 1, resumable: true, speed_limit: 0, error: null, created_at: 0, finished_at: null,
  text: { status: "", size: "", speed: "", eta: "", summary: "" }, ...more,
});

/**
 * An engine that gives the answers of the test, and tells in the list it returns what it was asked. `answers`
 * has a function for each method that matters.
 */
export async function useAnswers(answers) {
  const requests = [];
  const all = {
    "engine.info": () => ({ version: "test", protocol: Number(protocol), pid: 1 }),
    "settings.get": () => ({}),
    "download.list": () => [],
    "download.add": () => downloadInfo(),
    ...answers,
  };
  await replaceEngine(async () => {
    const sockets = new Set();
    const server = net.createServer((socket) => {
      sockets.add(socket);
      socket.on("error", () => {});
      readline.createInterface({ input: socket }).on("line", async (line) => {
        const { id, method, params } = JSON.parse(line);
        const request = { method, params, isOver: false };
        requests.push(request);
        socket.on("close", () => (request.isGone = !request.isOver));
        const result = all[method] ? await all[method](params) : refusal(-32601, "unknown method");
        request.isOver = true;
        socket.write(`${JSON.stringify({ jsonrpc: "2.0", id, ...(result.refused ? { error: result.refused } : { result }) })}\n`);
      });
    });
    await new Promise((resolve) => server.listen(env.LDM_SOCKET, resolve));
    return async () => {
      sockets.forEach((socket) => socket.destroy());
      await new Promise((resolve) => server.close(resolve));
    };
  });
  return Object.assign(requests, { of: (name) => requests.filter(({ method }) => method === name).map(({ params }) => params) });
}

export function registerHost() {
  const args = ["register", path.join(dirs.bin, "ldm-native-host")];
  const { status, stderr } = spawnSync(path.join(root, "scripts/register-browsers.sh"), args, { env, encoding: "utf8" });
  assert.equal(status, 0, stderr);
}

/** The browser's profile directory must exist already, or the host is not registered with it. */
export function prepare() {
  for (const dir of Object.values(dirs)) fs.mkdirSync(dir, { recursive: true });
  // A copy, so that the app next to it can be a stand-in that opens no window.
  fs.copyFileSync(path.join(programs, "ldm-native-host"), path.join(dirs.bin, "ldm-native-host"));
  registerHost();
  setEngine(true);
  ldm("settings", "download-dir", dirs.engine);
}

// Running

let browser;

/** Starts the browser in a process group of its own, which `cleanUp` stops. */
export function startBrowser(program, args, extraEnv = {}) {
  browser = spawn(program, args, {
    env: { ...env, ...extraEnv },
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  browser.output = "";
  for (const stream of [browser.stdout, browser.stderr]) stream.on("data", (data) => (browser.output += data));
  return browser;
}

function cleanUp() {
  try {
    // The group, because helper processes outlive the browser and recreate the profile.
    if (browser) process.kill(-browser.pid, "SIGKILL");
  } catch {}
  otherEngine?.();
  // A host that is still at work could start the engine again.
  setEngine(false);
  spawnSync(path.join(programs, "ldm"), ["stop"], { env, timeout: 5_000 });
  fs.rmSync(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}

function abort(reason) {
  console.log(`FAIL  ${reason}`);
  cleanUp();
  process.exit(1);
}

process.on("SIGINT", () => abort("interrupted"));
process.on("SIGTERM", () => abort("interrupted"));
process.on("uncaughtException", (error) => abort(error.stack));
setTimeout(() => abort("the checks take too long"), 120_000).unref();

/** Checks that need the internet run only with LDM_ONLINE=1. `click` follows a link on a page. */
export const onlineChecks = (click) =>
  process.env.LDM_ONLINE
    ? {
        async "hands over the permanent address of a GitHub release file"() {
          const url =
            "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_darwin_arm64.tar.gz";
          await click(url);
          const done = await until(
            "the file from GitHub",
            () => engineList().find(({ state }) => state === "completed"),
            40_000,
          );
          assert.equal(done.url, url);
          assert.ok(done.verified, "compared with the checksum from GitHub");
        },
      }
    : {};

export async function until(description, check, timeout = 8_000) {
  const deadline = Date.now() + timeout;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${description}`);
    await sleep(40);
  }
}

export const hostManifest = "io.github.habibium.libre_download_manager.json";

/**
 * `open` returns the popup as a page with `evaluate`, `close` and `isOpen`; `badge` its badge;
 * `manifest` is where the browser finds the native host.
 */
export function popupChecks({ open, badge, manifest, takeScreenshots }) {
  const statusOf = (popup) => popup.evaluate(`document.querySelector("#status").textContent`);
  return {
    async "the popup switches capturing and shows the connection"() {
      const popup = await open();
      await until("the status", async () => (await statusOf(popup)) === "Connected");
      assert.equal(await popup.evaluate(`document.querySelector("#access").hidden`), true);
      await takeScreenshots(popup, "popup");
      await popup.evaluate(`document.querySelector("#capture").click()`);
      await until("the badge", async () => (await badge()) === "off");
      const reopened = await open();
      await until("the saved state", () => reopened.evaluate(
        `!document.querySelector("#capture").disabled && !document.querySelector("#capture").checked`,
      ));
      await reopened.evaluate(`document.querySelector("#capture").click()`);
      await until("the badge", async () => (await badge()) === "");
      await reopened.close();
      await popup.close();
    },

    async "the popup opens the app"() {
      const app = path.join(dirs.bin, "ldm-gtk");
      const opened = path.join(temp, "opened");
      const popup = await open();
      const openApp = () => popup.evaluate(`document.querySelector("#open").click()`);

      fs.writeFileSync(app, "#!/bin/sh\nexit 1\n", { mode: 0o755 });
      await openApp();
      await until("the failure", async () => /Cannot open the app/.test(await statusOf(popup)));

      fs.writeFileSync(app, `#!/bin/sh\ntouch "${opened}"\n`);
      await until("the button", () => popup.evaluate(`!document.querySelector("#open").disabled`));
      await openApp();
      await until("the app", () => fs.existsSync(opened));
      await until("the popup to close", async () => !(await popup.isOpen()));
    },

    async "the popup says when the app is missing"() {
      fs.rmSync(manifest);
      try {
        const popup = await open();
        await until("the message", async () => (await statusOf(popup)) === "The app is not installed for this browser.");
        await takeScreenshots(popup, "popup-missing");
        await popup.close();
      } finally {
        registerHost();
      }
    },
  };
}

/** Files of the test that hold the cookie, except those of the browser itself. */
export function filesWithSecret(...ownedByBrowser) {
  return fs
    .readdirSync(temp, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name))
    .filter((name) => !ownedByBrowser.some((directory) => name.startsWith(directory)))
    .filter((name) => fs.readFileSync(name).includes(secret));
}

/** Runs this process's share of `checks`, then `last` in every process, and exits. */
export async function run(checks, { reset, last = {}, finish }) {
  const selected = Object.entries(checks)
    .filter((_, index) => index % SHARDS === shard)
    .filter(([name]) => name.includes(options.only))
    .concat(Object.entries(last));
  let failures = 0;
  const started = Date.now();
  for (const [name, check] of selected) {
    const start = Date.now();
    try {
      if (!(name in last)) await reset();
      await check();
      await restoreEngine();
      console.log(`ok    ${name} (${Date.now() - start} ms)`);
    } catch (error) {
      failures += 1;
      console.log(`FAIL  ${name}\n${error.stack}`);
      await restoreEngine();
    }
  }
  await finish();
  cleanUp();
  console.log(`${selected.length - failures} of ${selected.length} passed in ${((Date.now() - started) / 1000).toFixed(1)} s`);
  process.exit(failures === 0 ? 0 : 1);
}
