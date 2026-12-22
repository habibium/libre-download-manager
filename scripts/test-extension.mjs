// Drives the extension in a headless Chromium with a throwaway profile, against the real native
// host and engine. The checks are spread over several browsers that run at the same time.
// Usage: node scripts/test-extension.mjs [--release] [--screenshots DIR] [--only TEXT]

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { once } from "node:events";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";
import { gzipSync } from "node:zlib";

const { values: options } = parseArgs({
  options: {
    release: { type: "boolean" },
    screenshots: { type: "string" },
    only: { type: "string", default: "" },
    shard: { type: "string" },
  },
});

const SHARDS = 3;
if (options.shard === undefined) {
  const shards = Array.from({ length: SHARDS }, (_, shard) => {
    const args = [import.meta.filename, ...process.argv.slice(2), `--shard=${shard}`];
    return new Promise((resolve) => {
      spawn(process.execPath, args, { stdio: ["ignore", "inherit", "inherit"] }).on("exit", resolve);
    });
  });
  const codes = await Promise.all(shards);
  process.exit(codes.every((code) => code === 0) ? 0 : 1);
}

const root = path.resolve(import.meta.dirname, "..");
const extension = path.join(root, "extension");
const programs = path.join(root, "target", options.release ? "release" : "debug");
const engineProgram = process.env.LDM_DAEMON ?? path.join(programs, "ldmd");
const chromium = process.env.CHROMIUM ?? "/usr/bin/chromium";

const ID = extensionId(JSON.parse(fs.readFileSync(path.join(extension, "manifest.json"))).key);

// Short, because a socket path may not exceed 108 bytes.
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "ldm-"));
const dirs = {
  profile: path.join(temp, "config/chromium"),
  browser: path.join(temp, "browser"),
  engine: path.join(temp, "engine"),
  bin: path.join(temp, "bin"),
  other: path.join(temp, "other-extension"),
};
const env = {
  ...process.env,
  HOME: temp,
  XDG_CONFIG_HOME: path.join(temp, "config"),
  // Keeps notifications off the desktop of whoever runs this.
  XDG_RUNTIME_DIR: temp,
  DBUS_SESSION_BUS_ADDRESS: "disabled:",
  LDM_STATE_DIR: path.join(temp, "state"),
  LDM_SOCKET: path.join(temp, "socket"),
  LDM_DAEMON: path.join(dirs.bin, "ldmd"),
};
const manifestFile = path.join(
  dirs.profile,
  "NativeMessagingHosts/io.github.habibium.libre_download_manager.json",
);

function extensionId(key) {
  const hash = createHash("sha256").update(Buffer.from(key, "base64")).digest("hex");
  return hash.slice(0, 32).replace(/./g, (digit) => "abcdefghijklmnop"[parseInt(digit, 16)]);
}

// Test server

const file = randomBytes(300_000);
const log = [];
const seen = new Set();

function attachment(name, extra = {}) {
  return {
    "content-type": "application/octet-stream",
    "content-disposition": `attachment; filename*=UTF-8''${encodeURIComponent(name)}`,
    ...extra,
  };
}

function sendFile(request, response, name, headers = {}) {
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

function sendPage(response, body, headers = {}) {
  response.writeHead(200, { "content-type": "text/html; charset=utf-8", ...headers }).end(body);
}

function sendUnsized(response, headers, body) {
  response.writeHead(200, headers);
  response.write(body.subarray(0, 1000));
  response.end(body.subarray(1000));
}

/** Hands the file out once, like links that hold a single-use token. */
function singleUse(url, first, later) {
  return seen.has(url) ? later() : (seen.add(url), first());
}

const routes = {
  "/": (_, response) => sendPage(response, "<!doctype html><title>Test</title><p>Test"),
  "/redirect": (_, response) => response.writeHead(302, { location: "/target/redirected.bin" }).end(),
  "/cookie.bin": (request, response) =>
    /\bsession=secret\b/.test(request.headers.cookie ?? "")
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
const { port } = server.address();
const site = `http://127.0.0.1:${port}`;

function engineRequests(pathname) {
  return log.filter((entry) => entry.path === pathname && !("sec-fetch-mode" in entry.headers));
}

// DevTools protocol

class DevTools {
  #socket;
  #nextId = 1;
  #pending = new Map();
  #listeners = new Set();

  static async connect(url) {
    const devtools = new DevTools();
    devtools.#socket = new WebSocket(url);
    await new Promise((resolve, reject) => {
      devtools.#socket.onopen = resolve;
      devtools.#socket.onerror = () => reject(new Error("cannot connect to Chromium"));
    });
    devtools.#socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      const pending = devtools.#pending.get(message.id);
      if (pending) {
        devtools.#pending.delete(message.id);
        if (message.error) pending.reject(new Error(message.error.message));
        else pending.resolve(message.result);
      } else {
        devtools.#listeners.forEach((listener) => listener(message));
      }
    };
    return devtools;
  }

  send(method, params = {}, sessionId) {
    const id = this.#nextId++;
    this.#socket.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise((resolve, reject) => this.#pending.set(id, { resolve, reject }));
  }

  async attach(targetId) {
    const { sessionId } = await this.send("Target.attachToTarget", { targetId, flatten: true });
    return new Session(this, targetId, sessionId);
  }

  async targets() {
    return (await this.send("Target.getTargets")).targetInfos;
  }
}

class Session {
  constructor(devtools, targetId, sessionId) {
    Object.assign(this, { devtools, targetId, sessionId });
  }

  send(method, params) {
    return this.devtools.send(method, params, this.sessionId);
  }

  async evaluate(expression) {
    const { result, exceptionDetails } = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
      userGesture: true,
    });
    if (exceptionDetails) {
      throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    }
    return result.value;
  }
}

async function until(description, check, timeout = 8_000) {
  const deadline = Date.now() + timeout;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${description}`);
    await sleep(40);
  }
}

// Set-up

function ldm(...args) {
  const { status, stdout, stderr } = spawnSync(path.join(programs, "ldm"), args, { env, encoding: "utf8" });
  assert.equal(status, 0, stderr);
  return stdout;
}

function setEngine(available) {
  fs.rmSync(env.LDM_DAEMON, { force: true });
  if (available) fs.symlinkSync(engineProgram, env.LDM_DAEMON);
}

function registerHost() {
  const args = ["register", path.join(dirs.bin, "ldm-native-host")];
  const { status, stderr } = spawnSync(path.join(root, "scripts/register-browsers.sh"), args, { env, encoding: "utf8" });
  assert.equal(status, 0, stderr);
}

function writeOtherExtension() {
  const manifest = {
    manifest_version: 3,
    name: "Other",
    version: "1",
    permissions: ["downloads"],
    background: { service_worker: "worker.js" },
  };
  fs.writeFileSync(path.join(dirs.other, "manifest.json"), JSON.stringify(manifest));
  fs.writeFileSync(path.join(dirs.other, "worker.js"), "chrome.runtime.onInstalled.addListener(() => {});");
}

async function startBrowser() {
  for (const dir of [...Object.values(dirs), path.join(dirs.profile, "Default")]) {
    fs.mkdirSync(dir, { recursive: true });
  }
  const preferences = {
    download: { default_directory: dirs.browser, prompt_for_download: false },
    // Otherwise every download of a page after its first needs real mouse input.
    profile: { default_content_setting_values: { automatic_downloads: 1 } },
  };
  fs.writeFileSync(path.join(dirs.profile, "Default", "Preferences"), JSON.stringify(preferences));
  writeOtherExtension();
  // A copy, so that the app next to it can be a stand-in that opens no window.
  fs.copyFileSync(path.join(programs, "ldm-native-host"), path.join(dirs.bin, "ldm-native-host"));
  registerHost();
  setEngine(true);
  ldm("settings", "download-dir", dirs.engine);

  browser = spawn(
    chromium,
    [
      "--headless=new",
      `--user-data-dir=${dirs.profile}`,
      "--remote-debugging-port=0",
      `--load-extension=${extension},${dirs.other}`,
      "--disable-features=DisableLoadExtensionCommandLineSwitch",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--password-store=basic",
      "about:blank",
    ],
    { env, stdio: ["ignore", "ignore", "pipe"], detached: true },
  );
  let output = "";
  browser.stderr.on("data", (data) => (output += data));
  const url = await until("Chromium to start", () => /DevTools listening on (ws:\S+)/.exec(output)?.[1], 15_000);
  return DevTools.connect(url);
}

function cleanUp() {
  try {
    // The group, because helper processes outlive the browser and recreate the profile.
    if (browser) process.kill(-browser.pid, "SIGKILL");
  } catch {}
  spawnSync(path.join(programs, "ldm"), ["stop"], { env, timeout: 5_000 });
  fs.rmSync(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}

function abort(reason) {
  console.log(`FAIL  ${reason}`);
  cleanUp();
  process.exit(1);
}

let browser;
process.on("SIGINT", () => abort("interrupted"));
process.on("SIGTERM", () => abort("interrupted"));
process.on("uncaughtException", (error) => abort(error.stack));
setTimeout(() => abort("the checks take too long"), 60_000).unref();

const devtools = await startBrowser();

async function extensionWorker(id) {
  const target = await until(`the worker of ${id}`, async () =>
    (await devtools.targets()).find(
      ({ type, url }) => type === "service_worker" && url.startsWith(`chrome-extension://${id}/`),
    ),
  );
  const session = await devtools.attach(target.targetId);
  await until("the extension's API", () => session.evaluate(`typeof chrome === "object" && !!chrome.downloads`));
  return session;
}

async function openPage(url, params = {}) {
  const { targetId } = await devtools.send("Target.createTarget", { url, ...params });
  const page = await devtools.attach(targetId);
  await until(`${url} to load`, () => page.evaluate(`document.readyState === "complete" && location.href !== "about:blank"`));
  return page;
}

// Checks

let worker;
let page;

const click = (href, attributes = "") =>
  page.evaluate(`{
    const link = document.createElement("a");
    link.href = ${JSON.stringify(href)};
    ${attributes}
    document.body.append(link);
    link.click();
  }`);

const engineList = () => JSON.parse(ldm("list", "--json"));
const browserItems = () => worker.evaluate("chrome.downloads.search({})");
const setSettings = (changes) => worker.evaluate(`chrome.storage.local.set(${JSON.stringify(changes)})`);

async function expectCaptured(name, { content = file } = {}) {
  await until(`${name} in the engine`, () => engineList().find((info) => info.filename === name && info.state === "completed"));
  assert.deepEqual(fs.readFileSync(path.join(dirs.engine, name)), content);
  await until("the browser's entry to go", async () => (await browserItems()).length === 0);
  assert.deepEqual(fs.readdirSync(dirs.browser), []);
}

async function expectLeftToBrowser(name, { content = file, timeout } = {}) {
  await until(
    `${name} in the browser`,
    async () => (await browserItems()).some((item) => item.state === "complete" && path.basename(item.filename) === name),
    timeout,
  );
  assert.deepEqual(fs.readFileSync(path.join(dirs.browser, name)), content);
  assert.equal(engineList().find((info) => info.filename === name), undefined);
}

async function reset() {
  ldm("cancel", "all");
  ldm("clear");
  await worker.evaluate("chrome.downloads.erase({})");
  for (const dir of [dirs.browser, dirs.engine]) {
    for (const name of fs.readdirSync(dir)) fs.rmSync(path.join(dir, name));
  }
  log.length = 0;
}

const checks = {
  async "captures a normal download"() {
    await click("/normal.bin");
    await expectCaptured("normal.bin");
    const [request] = engineRequests("/normal.bin");
    assert.equal(request.headers.referer, `${site}/`);
    assert.equal(request.headers["user-agent"], await page.evaluate("navigator.userAgent"));
  },

  async "captures a link with the download attribute"() {
    await click("/attribute.bin", `link.download = "";`);
    await expectCaptured("attribute.bin");
  },

  async "captures a download opened in a new tab"() {
    await click("/tab.bin", `link.target = "_blank";`);
    await expectCaptured("tab.bin");
  },

  async "passes on httpOnly cookies"() {
    await click("/cookie.bin");
    await expectCaptured("cookie.bin");
  },

  async "passes on the partitioned cookies of a frame"() {
    const frame = `http://localhost:${port}/frame`;
    await page.evaluate(`new Promise((resolve) => {
      const frame = document.createElement("iframe");
      frame.src = ${JSON.stringify(frame)};
      frame.onload = resolve;
      document.body.append(frame);
    })`);
    const target = (await devtools.targets()).find(({ url }) => url === frame);
    assert.ok(target, "the frame has a process of its own");
    await (await devtools.attach(target.targetId)).evaluate(`document.querySelector("a").click()`);
    await expectCaptured("partitioned.bin");
  },

  async "follows redirects"() {
    await click("/redirect");
    await expectCaptured("redirected.bin");
    assert.equal(engineRequests("/redirect").length, 0);
  },

  async "keeps a non-ASCII file name"() {
    await click(`/${encodeURIComponent("Übersicht 日本語 – 1.bin")}`);
    await expectCaptured("Übersicht 日本語 – 1.bin");
  },

  async "captures a file of unknown length"() {
    await click("/unsized.zip");
    await expectCaptured("unsized.zip");
  },

  async "leaves a POST result to the browser"() {
    await page.evaluate(`{
      const form = document.createElement("form");
      form.method = "post";
      form.action = "/post.bin";
      document.body.append(form);
      form.submit();
    }`);
    await expectLeftToBrowser("post.bin");
    assert.equal(engineRequests("/post.bin").length, 0);
  },

  async "leaves a blob to the browser"() {
    await click("about:blank", `link.href = URL.createObjectURL(new Blob(["blob"])); link.download = "blob.txt";`);
    await expectLeftToBrowser("blob.txt", { content: Buffer.from("blob") });
  },

  async "leaves a file made by a page's service worker to the browser"() {
    await page.evaluate(`navigator.serviceWorker.register("/worker.js").then(() =>
      navigator.serviceWorker.controller ||
      new Promise((resolve) => (navigator.serviceWorker.oncontrollerchange = resolve))).then(() => {})`);
    await click("/generated.bin");
    await expectLeftToBrowser("generated.bin", { content: Buffer.from("made by the page") });
    await page.evaluate(`navigator.serviceWorker.getRegistration().then((worker) => worker.unregister())`);
  },

  async "leaves another extension's download to the browser"() {
    const target = (await devtools.targets()).find(
      ({ type, url }) => type === "service_worker" && /^chrome-extension:.*\/worker\.js$/.test(url),
    );
    const other = await extensionWorker(new URL(target.url).hostname);
    await other.evaluate(`chrome.downloads.download({ url: "${site}/other.bin" })`);
    await expectLeftToBrowser("other.bin");
    assert.equal(engineRequests("/other.bin").length, 0);
  },

  async "never sees a private window"() {
    const { browserContextId } = await devtools.send("Target.createBrowserContext");
    await devtools.send("Browser.setDownloadBehavior", {
      behavior: "allow",
      downloadPath: dirs.browser,
      browserContextId,
    });
    const { targetId } = await devtools.send("Target.createTarget", { url: site, browserContextId });
    const session = await devtools.attach(targetId);
    await until("the private page", () => session.evaluate(`document.title === "Test"`));
    await session.evaluate(`location.href = "/private.bin"`);
    await until("the private download", () => fs.readdirSync(dirs.browser).includes("private.bin"));
    assert.deepEqual([engineRequests("/private.bin"), engineList()], [[], []]);
    await devtools.send("Target.disposeBrowserContext", { browserContextId });
  },

  async "keeps the browser's copy when the server rejects the engine"() {
    await click("/once-403.bin");
    await expectLeftToBrowser("once-403.bin");
    assert.equal(engineRequests("/once-403.bin").length, 1);
  },

  async "keeps the browser's copy when the link leads to a page the second time"() {
    await click("/once-page.bin");
    await expectLeftToBrowser("once-page.bin");
    assert.equal(engineRequests("/once-page.bin").length, 1);
  },

  async "keeps the browser's copy when nothing could tell a wrong answer"() {
    await click("/once-unsized");
    await expectLeftToBrowser("once-unsized");
  },

  async "keeps the browser's copy when the engine gets no answer"() {
    await click("/stalled.bin");
    await expectLeftToBrowser("stalled.bin", { timeout: 13_000 });
  },

  async "does not lose a compressed response"() {
    await click("/compressed.csv");
    await until("a copy", async () => {
      const inBrowser = (await browserItems()).some(({ state }) => state === "complete");
      return inBrowser || engineList().some(({ state }) => state === "completed");
    });
    const copies = [dirs.browser, dirs.engine].map((dir) => path.join(dir, "compressed.csv")).filter(fs.existsSync);
    assert.equal(copies.length, 1);
    assert.deepEqual(fs.readFileSync(copies[0]), file);
  },

  async "keeps the browser's copy when the engine cannot start"() {
    ldm("stop");
    setEngine(false);
    try {
      await click("/no-engine.bin");
      await until("the browser's copy", async () => (await browserItems()).some(({ state }) => state === "complete"));
      assert.deepEqual(fs.readFileSync(path.join(dirs.browser, "no-engine.bin")), file);
    } finally {
      setEngine(true);
    }
  },

  async "keeps the browser's copy when the app is not installed"() {
    fs.rmSync(manifestFile);
    try {
      await click("/no-host.bin");
      await expectLeftToBrowser("no-host.bin");
    } finally {
      registerHost();
    }
  },

  async "starts the engine for a download"() {
    ldm("stop");
    await click("/start.bin");
    await expectCaptured("start.bin");
  },

  async "captures after the extension's worker was stopped"() {
    await devtools.send("Target.closeTarget", { targetId: worker.targetId });
    await until("the worker to stop", async () => !(await devtools.targets()).some(({ targetId }) => targetId === worker.targetId));
    await click("/restarted.bin");
    worker = await extensionWorker(ID);
    await expectCaptured("restarted.bin");
  },

  async "leaves everything to the browser when switched off"() {
    await setSettings({ capture: false });
    try {
      await until("the badge", async () => (await worker.evaluate("chrome.action.getBadgeText({})")) === "off");
      await click("/off.bin");
      await expectLeftToBrowser("off.bin");
      assert.equal(engineRequests("/off.bin").length, 0);
    } finally {
      await setSettings({ capture: true });
    }
  },

  async "leaves small files to the browser on request"() {
    await setSettings({ skipSmall: true });
    try {
      await click("/small.bin");
      await expectLeftToBrowser("small.bin");
    } finally {
      await setSettings({ skipSmall: false });
    }
  },

  // Headless Chromium has no context menu to click, so this fires the menu's event.
  async "downloads from the context menu while switched off"() {
    await setSettings({ capture: false });
    try {
      await clickMenu("link", { linkUrl: `${site}/cookie.bin` });
      await until("the download", () => engineList().find(({ state }) => state === "completed"));
      assert.deepEqual(fs.readFileSync(path.join(dirs.engine, "cookie.bin")), file);
      assert.equal(engineRequests("/cookie.bin")[0].headers.referer, `${site}/`);
    } finally {
      await setSettings({ capture: true });
    }
  },

  async "reports a failure from the context menu"() {
    await worker.evaluate(`{
      globalThis.shown = [];
      const create = chrome.notifications.create;
      chrome.notifications.create = (options) => { shown.push(options); return create(options); };
    }`);
    await clickMenu("image", { srcUrl: `${site}/missing` });
    const [notification] = await until("the notification", async () => {
      const shown = await worker.evaluate("shown");
      return shown.length > 0 && shown;
    });
    assert.match(notification.message, /404[^]*\/missing/);
    assert.deepEqual(engineList(), []);
  },

  async "the popup switches capturing and shows the connection"() {
    const popup = await openPage(`chrome-extension://${ID}/popup.html`);
    await until("the status", () => popup.evaluate(`document.querySelector("#status").textContent === "Connected"`));
    await takeScreenshots(popup, "popup");
    await popup.evaluate(`document.querySelector("#capture").click()`);
    await until("the badge", async () => (await worker.evaluate("chrome.action.getBadgeText({})")) === "off");
    await popup.evaluate("location.reload()");
    await until("the saved state", () => popup.evaluate(`{
      const input = document.querySelector("#capture");
      document.readyState === "complete" && !input.disabled && !input.checked;
    }`));
    await popup.evaluate(`document.querySelector("#capture").click()`);
    await devtools.send("Target.closeTarget", { targetId: popup.targetId });
  },

  async "the popup opens the app"() {
    const app = path.join(dirs.bin, "ldm-gtk");
    const opened = path.join(temp, "opened");
    const popup = await openPage(`chrome-extension://${ID}/popup.html`);
    const status = () => popup.evaluate(`document.querySelector("#status").textContent`);
    const open = () => popup.evaluate(`document.querySelector("#open").click()`);

    fs.writeFileSync(app, "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    await open();
    await until("the failure", async () => /cannot open the app/.test(await status()));

    fs.writeFileSync(app, `#!/bin/sh\ntouch "${opened}"\n`);
    await until("the button", () => popup.evaluate(`!document.querySelector("#open").disabled`));
    await open();
    await until("the app", () => fs.existsSync(opened));
    await until("the popup to close", async () =>
      (await devtools.targets()).every(({ targetId }) => targetId !== popup.targetId));
  },

  async "the popup says when the app is missing"() {
    fs.rmSync(manifestFile);
    try {
      const popup = await openPage(`chrome-extension://${ID}/popup.html`);
      const status = () => popup.evaluate(`document.querySelector("#status").textContent`);
      await until("the message", async () => (await status()) === "The app is not installed for this browser.");
      await takeScreenshots(popup, "popup-missing");
      await devtools.send("Target.closeTarget", { targetId: popup.targetId });
    } finally {
      registerHost();
    }
  },
};

async function clickMenu(menuItemId, info) {
  await worker.evaluate(`chrome.contextMenus.onClicked.dispatch(
    ${JSON.stringify({ menuItemId, pageUrl: `${site}/`, editable: false, ...info })}, undefined)`);
}

async function takeScreenshots(popup, name) {
  if (!options.screenshots) return;
  fs.mkdirSync(options.screenshots, { recursive: true });
  const { width, height } = await popup.evaluate(`{
    const { width, height } = document.body.getBoundingClientRect();
    ({ width, height });
  }`);
  for (const scheme of ["light", "dark"]) {
    await popup.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
    const clip = { x: 0, y: 0, width, height: Math.ceil(height), scale: 2 };
    const { data } = await popup.send("Page.captureScreenshot", { clip });
    fs.writeFileSync(path.join(options.screenshots, `${name}-${scheme}.png`), Buffer.from(data, "base64"));
  }
}

const selected = Object.entries(checks)
  .filter((_, index) => index % SHARDS === Number(options.shard))
  .filter(([name]) => name.includes(options.only));
let failures = 0;
const started = Date.now();
worker = await extensionWorker(ID);
page = await openPage(site);
await worker.evaluate(`chrome.cookies.set({ url: "${site}", name: "session", value: "secret", httpOnly: true })`);
for (const [name, check] of selected) {
  const start = Date.now();
  try {
    await reset();
    await check();
    console.log(`ok    ${name} (${Date.now() - start} ms)`);
  } catch (error) {
    failures += 1;
    console.log(`FAIL  ${name}\n${error.stack}`);
  }
}
const exited = once(browser, "exit");
// The browser may be gone before it answers.
await Promise.race([exited, devtools.send("Browser.close").then(() => exited)]);
cleanUp();
console.log(`${selected.length - failures} of ${selected.length} passed in ${((Date.now() - started) / 1000).toFixed(1)} s`);
process.exit(failures === 0 ? 0 : 1);
