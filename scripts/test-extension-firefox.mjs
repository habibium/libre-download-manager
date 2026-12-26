// Drives the extension in a headless Firefox with a throwaway profile, against the real native
// host and engine, over WebDriver BiDi.
// Usage: FIREFOX=/path/to/firefox node scripts/test-extension-firefox.mjs
//        [--extension DIR_OR_XPI] [--release] [--screenshots DIR] [--only TEXT]

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import https from "node:https";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import {
  dirs,
  engineList,
  engineRequests,
  env,
  extension,
  file,
  filesWithSecret,
  hostManifest,
  ldm,
  log,
  magnet,
  onlineChecks,
  options,
  popupChecks,
  port,
  prepare,
  registerHost,
  routes,
  run,
  secret,
  sendFile,
  sendPage,
  sendUnsized,
  setEngine,
  shard,
  site,
  startBrowser,
  temp,
  torrents,
  until,
} from "./test-extension-shared.mjs";
import { pageChecks } from "./test-extension-pages.mjs";

const firefox = process.env.FIREFOX ?? "firefox";
const manifestFile = path.join(env.HOME, ".mozilla/native-messaging-hosts", hostManifest);
/** Leads here, but unlike 127.0.0.1 it is no secure address. */
const INSECURE_HOST = "insecure.test";

// Pages and files only this browser is asked for

const fromBrowser = (request) => "sec-fetch-mode" in request.headers;
const pdf = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF";
const plain = (type, body) => (_, response) =>
  response.writeHead(200, { "content-type": type, "content-length": Buffer.byteLength(body) }).end(body);

Object.assign(routes, {
  // Without a name it hands out the secret, which must not be in the address, since logs hold that.
  "/login": (request, response) => {
    const session = new URL(request.url, site).searchParams.get("name") ?? secret;
    sendPage(response, "<!doctype html><title>Test</title>", {
      "set-cookie": [`session=${session}; HttpOnly`, `strict=${session}; HttpOnly; SameSite=Strict`],
    });
  },
  "/raw-name": (_, response) => {
    const name = Buffer.from('attachment; filename="Übersicht \\"日本\\".zip"').toString("latin1");
    sendUnsized(response, { "content-type": "application/zip", "content-disposition": name }, file);
  },
  "/encoded-name": (_, response) => {
    const name = encodeURIComponent("Übersicht 日本.zip");
    const disposition = `attachment; filename="fallback.zip"; filename*=UTF-8''${name}`;
    sendUnsized(response, { "content-type": "application/zip", "content-disposition": disposition }, file);
  },
  "/nameless": plain("application/zip", file),
  "/undescribed.iso": plain("application/x-iso9660-image", file),
  "/slow.bin": (request, response) =>
    setTimeout(() => sendFile(request, response, "slow.bin"), fromBrowser(request) ? 0 : 700),
  "/refused.bin": (request, response) =>
    fromBrowser(request)
      ? sendFile(request, response, "refused.bin")
      : setTimeout(() => response.writeHead(403).end(), 700),
  "/shown.pdf": plain("application/pdf", pdf),
  "/shown.json": plain("application/json", "{}"),
  "/shown.xml": plain("application/xml", "<feed/>"),
  "/shown.js": plain("application/javascript", "1"),
  "/image.png": (_, response) =>
    response
      .writeHead(200, { "content-type": "image/png" })
      .end(Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64")),
});

async function startSecureSite() {
  const [key, cert] = ["key.pem", "cert.pem"].map((name) => path.join(temp, name));
  const args = ["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "2",
    "-subj", "/CN=test", "-addext", "subjectAltName=IP:127.0.0.1", "-keyout", key, "-out", cert];
  const { status, stderr, error } = spawnSync("openssl", args, { encoding: "utf8" });
  assert.equal(status, 0, error?.message ?? stderr);
  const secure = https.createServer({ key: fs.readFileSync(key), cert: fs.readFileSync(cert) }, (_, response) =>
    sendPage(response, "<title>Test</title>"));
  await new Promise((resolve) => secure.listen(0, "127.0.0.1", resolve));
  return `https://127.0.0.1:${secure.address().port}`;
}

// WebDriver BiDi

class Bidi {
  #socket;
  #nextId = 1;
  #pending = new Map();

  static async connect(url) {
    const bidi = new Bidi();
    bidi.#socket = new WebSocket(`${url}/session`);
    await new Promise((resolve, reject) => {
      bidi.#socket.onopen = resolve;
      bidi.#socket.onerror = () => reject(new Error("cannot connect to Firefox"));
    });
    bidi.#socket.onmessage = ({ data }) => {
      const { id, type, result, message } = JSON.parse(data);
      const pending = bidi.#pending.get(id);
      bidi.#pending.delete(id);
      if (type === "error") pending?.reject(new Error(message));
      else pending?.resolve(result);
    };
    await bidi.send("session.new", { capabilities: { alwaysMatch: { acceptInsecureCerts: true } } });
    return bidi;
  }

  send(method, params = {}) {
    const id = this.#nextId++;
    this.#socket.send(JSON.stringify({ id, method, params }));
    return new Promise((resolve, reject) => this.#pending.set(id, { resolve, reject }));
  }

  async contexts(params = {}) {
    return (await this.send("browsingContext.getTree", params)).contexts;
  }
}

/** A tab, a frame or, with Firefox's own privileges, the browser window. */
class Page {
  constructor(context) {
    this.context = context;
  }

  /** The value travels as JSON. */
  async evaluate(expression) {
    const answer = await bidi.send("script.evaluate", {
      expression: `(async () => JSON.stringify(await (${expression}\n)))()`,
      target: { context: this.context },
      awaitPromise: true,
      userActivation: true,
    });
    if (answer.type === "exception") throw new Error(answer.exceptionDetails.text);
    return answer.result.value === undefined ? undefined : JSON.parse(answer.result.value);
  }

  /** Clicks a new link like a user. */
  click(href, attributes = "") {
    return this.evaluate(`(() => {
      const link = document.createElement("a");
      link.href = ${JSON.stringify(href)};
      ${attributes}
      document.body.append(link);
      link.click();
    })()`);
  }

  navigate(url) {
    return bidi.send("browsingContext.navigate", { context: this.context, url, wait: "complete" });
  }

  activate() {
    return bidi.send("browsingContext.activate", { context: this.context });
  }

  close() {
    return bidi.send("browsingContext.close", { context: this.context });
  }
}

async function openPage(url, params = {}) {
  const { context } = await bidi.send("browsingContext.create", { type: "tab", ...params });
  const tab = new Page(context);
  await tab.navigate(url);
  return tab;
}

// Set-up

function writeOtherExtension() {
  const manifest = {
    manifest_version: 3,
    name: "Other",
    version: "1",
    browser_specific_settings: { gecko: { id: "other@example.org" } },
    permissions: ["downloads"],
  };
  fs.writeFileSync(path.join(dirs.other, "manifest.json"), JSON.stringify(manifest));
  fs.writeFileSync(path.join(dirs.other, "page.html"), "<!doctype html><title>Other</title>");
}

function install(location) {
  const type = fs.statSync(location).isDirectory() ? "path" : "archivePath";
  return bidi.send("webExtension.install", { extensionData: { type, path: location } });
}

const extensionPage = (id, name) =>
  chromeWindow.evaluate(`WebExtensionPolicy.getByID("${id}").mozExtensionHostname`)
    .then((host) => `moz-extension://${host}/${name}`);

// Firefox keeps its profiles in either of these.
const home = path.join(temp, shard === 0 ? ".mozilla" : "config/mozilla");
const profile = path.join(home, "firefox/test");
fs.mkdirSync(profile, { recursive: true });
prepare();
writeOtherExtension();
const preferences = {
  "browser.download.folderList": 2,
  "browser.download.dir": dirs.browser,
  "browser.startup.page": 0,
  "network.dns.localDomains": INSECURE_HOST,
};
fs.writeFileSync(
  path.join(profile, "user.js"),
  Object.entries(preferences).map(([name, value]) => `user_pref("${name}", ${JSON.stringify(value)});\n`).join(""),
);
// Another program that the system opens for magnet links.
for (const [name, text] of Object.entries({
  ".local/share/applications/other.desktop":
    "[Desktop Entry]\nType=Application\nName=Other\nExec=/bin/true %u\nMimeType=x-scheme-handler/magnet;\n",
  "config/mimeapps.list": "[Default Applications]\nx-scheme-handler/magnet=other.desktop\n",
})) {
  fs.mkdirSync(path.dirname(path.join(temp, name)), { recursive: true });
  fs.writeFileSync(path.join(temp, name), text);
}
const browser = startBrowser(
  firefox,
  ["--headless", "--no-remote", "--profile", profile, "--remote-debugging-port=0", "--remote-allow-system-access"],
  { MOZ_REMOTE_ALLOW_SYSTEM_ACCESS: "1", MOZ_CRASHREPORTER_DISABLE: "1" },
);
const bidi = await Bidi.connect(
  await until("Firefox to start", () => /WebDriver BiDi listening on (ws:\S+)/.exec(browser.output)?.[1], 20_000),
);
const chromeWindow = new Page((await bidi.contexts({ "moz:scope": "chrome" }))[0].context);
const { extension: id } = await install(extension);

// A page of the extension has the same API as its event page, which cannot be reached.
const helper = await openPage(await extensionPage(id, "popup.html"));
let page = await openPage(`${site}/login`);

// A headless Firefox shows no notifications and drops them at once.
await chromeWindow.evaluate(`(() => {
  window.shownAlerts = [];
  const service = {
    QueryInterface: ChromeUtils.generateQI(["nsIAlertsService"]),
    showAlert: ({ title, text }) => window.shownAlerts.push({ title, text }),
    closeAlert() {},
  };
  Components.manager.QueryInterface(Ci.nsIComponentRegistrar).registerFactory(
    Services.uuid.generateUUID(), "", "@mozilla.org/alerts-service;1", { createInstance: () => service });
})()`);

// Checks

const browserItems = () => helper.evaluate("chrome.downloads.search({})");
const setSettings = (changes) => helper.evaluate(`chrome.storage.local.set(${JSON.stringify(changes)})`);
const badge = () => helper.evaluate("chrome.action.getBadgeText({})");
const tabCount = () => chromeWindow.evaluate("gBrowser.tabs.length");
const setPref = (name, value) => chromeWindow.evaluate(`Services.prefs.setBoolPref("${name}", ${value})`);

/** What Firefox's downloads panel lists, including what it only remembers. */
const downloadHistory = () =>
  chromeWindow.evaluate(`(async () => {
    const { DownloadHistory } = ChromeUtils.importESModule("resource://gre/modules/DownloadHistory.sys.mjs");
    const { Downloads } = ChromeUtils.importESModule("resource://gre/modules/Downloads.sys.mjs");
    const list = await DownloadHistory.getList({ type: Downloads.ALL });
    return (await list.getAll()).map((download) => download.source.url);
  })()`);

async function expectCaptured(name, { requested = `/${encodeURIComponent(name)}` } = {}) {
  await until(`${name} in the engine`, () => engineList().find((info) => info.filename === name && info.state === "completed"));
  assert.deepEqual(fs.readFileSync(path.join(dirs.engine, name)), file);
  assert.equal(engineList().length, 1);

  const requests = log.filter((entry) => entry.path === requested);
  const [seen] = requests.filter(fromBrowser);
  const [repeated] = requests.filter((request) => !fromBrowser(request));
  for (const header of ["cookie", "referer", "user-agent"]) {
    assert.equal(repeated.headers[header], seen.headers[header], header);
  }
  // Firefox would begin its own copy right after the decision.
  await sleep(150);
  assert.deepEqual(await browserItems(), []);
  assert.deepEqual(fs.readdirSync(dirs.browser), []);
  assert.deepEqual((await downloadHistory()).filter((url) => url.endsWith(requested)), []);
}

async function expectLeftToBrowser(name, { content = file, timeout, asked = 0 } = {}) {
  await until(
    `${name} in the browser`,
    async () => (await browserItems()).some((item) => item.state === "complete" && path.basename(item.filename) === name),
    timeout,
  );
  assert.deepEqual(fs.readFileSync(path.join(dirs.browser, name)), content);
  assert.deepEqual(fs.readdirSync(dirs.browser), [name]);
  assert.deepEqual([engineList(), fs.readdirSync(dirs.engine)], [[], []]);
  assert.equal(engineRequests(`/${name}`).length, asked);
}

async function reset() {
  ldm("cancel", "all");
  ldm("clear");
  await helper.evaluate("chrome.downloads.erase({})");
  for (const dir of [dirs.browser, dirs.engine]) {
    for (const name of fs.readdirSync(dir)) fs.rmSync(path.join(dir, name));
  }
  log.length = 0;
}

async function frameIn(tab, attributes) {
  await tab.evaluate(`new Promise((resolve) => {
    const frame = document.createElement("iframe");
    ${attributes}
    frame.onload = resolve;
    document.body.append(frame);
  })`);
  const [{ children }] = await bidi.contexts({ root: tab.context });
  return new Page(children.at(-1).context);
}

/** Calls a function with the closed shadow root of the button or panel, or returns `null` without one. */
async function inside(tab, code, ...args) {
  const [{ children }] = await bidi.contexts({ root: tab.context });
  for (const { context } of [tab, ...children]) {
    const { nodes } = await bidi.send("browsingContext.locateNodes", {
      context,
      locator: { type: "css", value: "[popover]" },
      serializationOptions: { includeShadowTree: "all", maxDomDepth: 0 },
    });
    const root = nodes.map(({ value }) => value.shadowRoot).find((shadow) => shadow?.value.mode === "closed");
    if (!root) continue;
    const answer = await bidi.send("script.callFunction", {
      functionDeclaration: `(root, args) => JSON.stringify((${code})(root, ...JSON.parse(args)) ?? null)`,
      arguments: [{ sharedId: root.sharedId }, { type: "string", value: JSON.stringify(args) }],
      target: { context },
      awaitPromise: false,
    }).catch((error) => {
      // Gone since it was found.
      if (/no such node|stale|not found/i.test(error.message)) return undefined;
      throw error;
    });
    if (answer?.type === "exception") throw new Error(answer.exceptionDetails.text);
    const value = answer && JSON.parse(answer.result.value);
    // In the coordinates of the tab, as for a frame.
    const frame = value?.x !== undefined && context !== tab.context && (await tab.evaluate(`(({ x = 0, y = 0 } = {}) => ({ x, y }))(
      [...document.querySelectorAll("iframe")].map((frame) => frame.getBoundingClientRect()).find(({ top, bottom }) =>
        bottom > 0 && top < innerHeight))`));
    return frame ? { ...value, x: value.x + frame.x, y: value.y + frame.y } : value;
  }
  return null;
}

const act = (tab, type, id, actions, more) =>
  bidi.send("input.performActions", { context: tab.context, actions: [{ type, id, actions, ...more }] });

const move = (tab, x, y) => act(tab, "pointer", "mouse", [{ type: "pointerMove", x: Math.round(x), y: Math.round(y) }]);

const press = (tab) =>
  act(tab, "pointer", "mouse", [{ type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }]);

function key(tab, name) {
  const value = { ArrowDown: "\uE015", ArrowUp: "\uE013", Enter: "\uE007", Escape: "\uE00C" }[name];
  return act(tab, "key", "keyboard", [{ type: "keyDown", value }, { type: "keyUp", value }]);
}

/** `where` is a file, or a pattern for the address of a page that is open. */
async function openExtensionPage(where) {
  if (typeof where === "string") return openPage(await extensionPage(id, where));
  const found = (await bidi.contexts()).find(({ url }) => where.test(url));
  return found && new Page(found.context);
}

/** Opens the real context menu on an element and chooses an entry of the extension. */
async function chooseFromMenu(tab, selector, wanted) {
  await tab.activate();
  const { nodes } = await bidi.send("browsingContext.locateNodes", {
    context: tab.context,
    locator: { type: "css", value: selector },
  });
  const origin = { type: "element", element: { sharedId: nodes[0].sharedId } };
  await bidi.send("input.performActions", {
    context: tab.context,
    actions: [{
      type: "pointer",
      id: "mouse",
      actions: [
        { type: "pointerMove", x: 0, y: 0, origin },
        { type: "pointerDown", button: 2 },
        { type: "pointerUp", button: 2 },
      ],
    }],
  });
  // Several entries of an extension are in a menu of their own.
  return until("the context menu", () => chromeWindow.evaluate(`(() => {
    const menu = document.getElementById("contentAreaContextMenu");
    const own = [...menu.querySelectorAll("menuitem")].filter(({ id }) => id.includes("libre-download-manager"));
    const item = own.find(({ label }) => label.startsWith(${JSON.stringify(wanted)}));
    if (menu.state !== "open" || !item) return "";
    if (item.parentNode !== menu) {
      if (item.parentNode.state === "closed") item.parentNode.parentNode.openMenu(true);
      if (item.parentNode.state !== "open") return "";
    }
    item.parentNode.activateItem(item);
    return item.label;
  })()`));
}

const checks = {
  async "captures a normal download"() {
    await page.click("/normal.bin");
    await expectCaptured("normal.bin");
    assert.equal(await page.evaluate("location.pathname"), "/login");
  },

  async "captures a link with the download attribute"() {
    await page.click("/attribute.bin", `link.download = "";`);
    await expectCaptured("attribute.bin");
  },

  async "captures a file that only its type describes"() {
    await page.click("/undescribed.iso");
    await expectCaptured("undescribed.iso");
  },

  async "captures downloads opened in new tabs and closes these"() {
    const before = await tabCount();
    for (const [name, attributes] of [["tab.bin", ""], ["noopener.bin", `link.rel = "noopener";`]]) {
      await reset();
      await page.click(`/${name}`, `link.target = "_blank"; ${attributes}`);
      await expectCaptured(name);
      await until("the tab to close", async () => (await tabCount()) === before);
    }
    await reset();
    await page.evaluate(`void window.open("/opened.bin")`);
    await expectCaptured("opened.bin");
    await until("the tab to close", async () => (await tabCount()) === before);
  },

  async "keeps a page that a captured download was started from in a new tab"() {
    const before = await tabCount();
    await page.click("/", `link.target = "_blank";`);
    await until("the tab", async () => (await tabCount()) === before + 1);
    const { context } = (await bidi.contexts()).at(-1);
    const tab = new Page(context);
    await until("the page", () => tab.evaluate(`document.title === "Test"`));
    await tab.click("/from-tab.bin");
    await expectCaptured("from-tab.bin");
    assert.equal(await tab.evaluate("location.pathname"), "/");
    await tab.close();
  },

  async "passes on httpOnly cookies"() {
    await page.click("/cookie.bin");
    await expectCaptured("cookie.bin");
  },

  async "sends no cookie that the browser holds back"() {
    const other = await openPage(`http://localhost:${port}/`);
    await other.click(`${site}/cookie.bin`);
    await expectCaptured("cookie.bin");
    assert.doesNotMatch(engineRequests("/cookie.bin")[0].headers.cookie, /strict=/);
    await other.close();
  },

  async "passes on the partitioned cookies of a frame"() {
    const frame = await frameIn(page, `frame.src = "http://localhost:${port}/frame";`);
    await frame.click("/partitioned.bin");
    await expectCaptured("partitioned.bin");
  },

  async "passes on the cookies of a container"() {
    const { userContext } = await bidi.send("browser.createUserContext");
    const tab = await openPage(`${site}/login?name=contained`, { userContext });
    await tab.click("/contained.bin");
    await expectCaptured("contained.bin");
    assert.match(engineRequests("/contained.bin")[0].headers.cookie, /session=contained/);

    await reset();
    await tab.evaluate(`document.body.innerHTML = '<a id="menu" href="/menu.bin">Link</a>'`);
    await chooseFromMenu(tab, "#menu", "Download link");
    await until("the download", () => engineList().find(({ state }) => state === "completed"));
    assert.match(engineRequests("/menu.bin")[0].headers.cookie, /session=contained/);
    await tab.close();
    await bidi.send("browser.removeUserContext", { userContext });
  },

  async "works with first-party isolation"() {
    await setPref("privacy.firstparty.isolate", true);
    try {
      const tab = await openPage(`${site}/login?name=isolated`);
      await tab.click("/isolated.bin");
      await expectCaptured("isolated.bin");
      assert.match(engineRequests("/isolated.bin")[0].headers.cookie, /session=isolated/);

      await reset();
      await tab.evaluate(`document.body.innerHTML = '<a id="menu" href="/menu.bin">Link</a>'`);
      await chooseFromMenu(tab, "#menu", "Download link");
      await until("the download", () => engineList().find(({ state }) => state === "completed"));
      const { cookie } = engineRequests("/menu.bin")[0].headers;
      assert.match(cookie, /session=isolated/);
      assert.ok(!cookie.includes(secret));
      await tab.close();
    } finally {
      await setPref("privacy.firstparty.isolate", false);
    }
  },

  async "follows redirects"() {
    await page.click("/redirect");
    await expectCaptured("redirected.bin", { requested: "/target/redirected.bin" });
    assert.equal(engineRequests("/redirect").length, 0);
  },

  async "keeps a non-ASCII file name"() {
    await page.click(`/${encodeURIComponent("Übersicht 日本語 – 1.bin")}`);
    await expectCaptured("Übersicht 日本語 – 1.bin");
  },

  async "keeps the suggested name of a file of unknown length"() {
    await page.click("/encoded-name");
    await expectCaptured("Übersicht 日本.zip", { requested: "/encoded-name" });
  },

  async "understands a suggested name in plain UTF-8"() {
    await page.click("/raw-name");
    await expectCaptured("Übersicht _日本_.zip", { requested: "/raw-name" });
  },

  async "leaves a file that only the page can name to the browser"() {
    await page.click("/nameless", `link.download = "named.zip";`);
    await expectLeftToBrowser("named.zip");
    assert.equal(engineRequests("/nameless").length, 0);
  },

  async "leaves a POST result to the browser"() {
    await page.evaluate(`(() => {
      const form = document.createElement("form");
      form.method = "post";
      form.action = "/post.bin";
      document.body.append(form);
      form.submit();
    })()`);
    await expectLeftToBrowser("post.bin");
  },

  async "leaves a blob to the browser"() {
    await page.click("about:blank", `link.href = URL.createObjectURL(new Blob(["blob"])); link.download = "blob.txt";`);
    await expectLeftToBrowser("blob.txt", { content: Buffer.from("blob") });
  },

  async "leaves a file made by a page's service worker to the browser"() {
    await page.evaluate(`navigator.serviceWorker.register("/worker.js").then(() =>
      navigator.serviceWorker.controller ||
      new Promise((resolve) => (navigator.serviceWorker.oncontrollerchange = resolve))).then(() => {})`);
    await page.click("/generated.bin");
    await expectLeftToBrowser("generated.bin", { content: Buffer.from("made by the page") });
    await page.evaluate("navigator.serviceWorker.getRegistration().then((worker) => worker.unregister())");
  },

  async "leaves another extension's download to the browser"() {
    const { extension: other } = await install(dirs.other);
    const tab = await openPage(await extensionPage(other, "page.html"));
    await tab.evaluate(`chrome.downloads.download({ url: "${site}/other.bin" })`);
    await expectLeftToBrowser("other.bin");
    await tab.close();
  },

  async "leaves what the user saves by hand to the browser"() {
    await chromeWindow.evaluate(`void saveURL("${site}/by-hand.bin", null, "by-hand.bin", null, true, true, null, null,
      document, false, Services.scriptSecurityManager.getSystemPrincipal())`);
    await expectLeftToBrowser("by-hand.bin");
  },

  async "leaves alone what the browser shows"() {
    const tab = await openPage(site);
    for (const name of ["shown.pdf", "shown.json", "shown.xml", "shown.js"]) {
      await tab.navigate(`${site}/${name}`);
      assert.equal(engineRequests(`/${name}`).length, 0, name);
    }
    await tab.close();
    assert.deepEqual([engineList(), await browserItems()], [[], []]);
  },

  async "leaves downloads that a frame starts by itself to the browser"() {
    await page.evaluate(`(() => {
      for (const [name, sandbox] of [["sandboxed", "allow-scripts"], ["unasked", undefined]]) {
        const frame = document.createElement("iframe");
        if (sandbox) frame.sandbox = sandbox;
        frame.src = "/frame-with-download?" + name;
        document.body.append(frame);
      }
    })()`);
    await expectLeftToBrowser("unasked.bin");
    assert.equal(engineRequests("/sandboxed.bin").length, 0);
  },

  async "leaves an insecure download of a secure page to the browser"() {
    const tab = await openPage(await startSecureSite());
    await tab.click(`http://${INSECURE_HOST}:${port}/insecure.bin`);
    await until("the browser's item", async () => (await browserItems()).length > 0);
    assert.deepEqual(log.filter(({ headers }) => "range" in headers), []);
    assert.deepEqual(engineList(), []);
    await tab.close();
  },

  async "never sees a private window"() {
    await chromeWindow.evaluate(`(async () => {
      const opened = OpenBrowserWindow({ private: true });
      await new Promise((resolve) => opened.addEventListener("load", resolve, { once: true }));
      await opened.delayedStartupPromise;
      opened.gBrowser.fixupAndLoadURIString("${site}/?private", {
        triggeringPrincipal: Services.scriptSecurityManager.createNullPrincipal({ privateBrowsingId: 1 }),
      });
    })()`);
    const { context } = await until("the private page", async () =>
      (await bidi.contexts()).find(({ url }) => url === `${site}/?private`));
    const tab = new Page(context);
    await until("the page", () => tab.evaluate(`document.title === "Test"`));
    await tab.click("/private.bin");
    await until("the private download", () => fs.readdirSync(dirs.browser).includes("private.bin"));
    assert.deepEqual([engineRequests("/private.bin"), engineList()], [[], []]);
    await tab.close();
  },

  async "keeps the browser's copy when the server rejects the engine"() {
    await page.click("/once-403.bin");
    await expectLeftToBrowser("once-403.bin", { asked: 1 });
  },

  async "keeps the browser's copy when the link leads to a page the second time"() {
    await page.click("/once-page.bin");
    await expectLeftToBrowser("once-page.bin", { asked: 1 });
  },

  async "keeps the browser's copy when nothing could tell a wrong answer"() {
    await page.click("/once-unsized");
    await expectLeftToBrowser("once-unsized");
  },

  async "keeps the browser's copy when the engine gets no answer"() {
    await page.click("/stalled.bin");
    await expectLeftToBrowser("stalled.bin", { timeout: 30_000, asked: 1 });
  },

  async "does not lose a compressed response"() {
    await page.click("/compressed.csv");
    await until("a copy", async () => {
      const inBrowser = (await browserItems()).some(({ state }) => state === "complete");
      return inBrowser || engineList().some(({ state }) => state === "completed");
    });
    const copies = [dirs.browser, dirs.engine].map((dir) => path.join(dir, "compressed.csv")).filter(fs.existsSync);
    assert.equal(copies.length, 1);
    assert.deepEqual(fs.readFileSync(copies[0]), file);
  },

  async "captures a download whose page is left meanwhile"() {
    await page.click("/slow.bin");
    await until("the engine's request", () => engineRequests("/slow.bin").length === 1);
    await page.navigate(`${site}/`);
    await expectCaptured("slow.bin");
  },

  async "does not lose a refused download whose page is left meanwhile"() {
    await page.click("/refused.bin");
    await until("the engine's request", () => engineRequests("/refused.bin").length === 1);
    await page.navigate(`${site}/`);
    await expectLeftToBrowser("refused.bin", { asked: 1 });
  },

  async "does not lose a download when the event page stops meanwhile"() {
    await page.click("/refused.bin");
    await until("the engine's request", () => engineRequests("/refused.bin").length === 1);
    await stopEventPage();
    await expectLeftToBrowser("refused.bin", { asked: 1 });
  },

  async "keeps the browser's copy when the engine cannot start"() {
    ldm("stop");
    setEngine(false);
    try {
      await page.click("/no-engine.bin");
      await until("the browser's copy", async () => (await browserItems()).some(({ state }) => state === "complete"));
      assert.deepEqual(fs.readFileSync(path.join(dirs.browser, "no-engine.bin")), file);
    } finally {
      setEngine(true);
    }
  },

  async "keeps the browser's copy when the app is not installed"() {
    fs.rmSync(manifestFile);
    try {
      await page.click("/no-host.bin");
      await expectLeftToBrowser("no-host.bin");
    } finally {
      registerHost();
    }
  },

  async "starts the engine for a download"() {
    ldm("stop");
    await page.click("/start.bin");
    await expectCaptured("start.bin");
  },

  async "captures after the event page was suspended"() {
    await stopEventPage();
    await page.click("/restarted.bin");
    await expectCaptured("restarted.bin");
  },

  async "leaves everything to the browser when switched off"() {
    await setSettings({ capture: false });
    try {
      await until("the badge", async () => (await badge()) === "off");
      await page.click("/off.bin");
      await expectLeftToBrowser("off.bin");
    } finally {
      await setSettings({ capture: true });
    }
  },

  async "leaves small files to the browser on request"() {
    await setSettings({ minSize: 1_000_000 });
    try {
      await page.click("/small.bin");
      await expectLeftToBrowser("small.bin");
    } finally {
      await setSettings({ minSize: 0 });
    }
  },

  async "leaves chosen types and sites to the browser"() {
    try {
      await setSettings({ keptTypes: ["bin"] });
      await page.click("/kept-type.bin");
      await expectLeftToBrowser("kept-type.bin");
      await reset();
      await setSettings({ keptTypes: [], keptSites: ["127.0.0.1"] });
      await page.click("/kept-site.bin");
      await expectLeftToBrowser("kept-site.bin");
    } finally {
      await setSettings({ keptTypes: [], keptSites: [] });
    }
  },

  async "leaves a download to the browser if Alt is held"() {
    const tab = await openPage(site);
    await tab.evaluate(`(document.body.innerHTML = '<a href="/with-alt.bin" style="position:fixed;inset:0">x</a>')`);
    const alt = "\uE00A";
    await act(tab, "key", "keyboard", [{ type: "keyDown", value: alt }]);
    await move(tab, 50, 50);
    await press(tab);
    await act(tab, "key", "keyboard", [{ type: "keyUp", value: alt }]);
    await expectLeftToBrowser("with-alt.bin");
    await reset();
    // Only once.
    await tab.evaluate(`void (document.querySelector("a").href = "/without-alt.bin")`);
    await press(tab);
    await expectCaptured("without-alt.bin");
    await tab.close();
  },

  async "hands over a torrent file and gets what it stands for"() {
    await page.click("/example.torrent");
    const [download] = await until("the torrent", () => torrents().length > 0 && torrents());
    assert.equal(download.filename, "real.txt");
    assert.deepEqual(fs.readdirSync(dirs.browser), []);
  },

  async "offers itself for magnet links, takes none from another program, and asks before it adds one"() {
    const offer = await chromeWindow.evaluate(`(() => {
      const service = Cc["@mozilla.org/uriloader/external-protocol-service;1"].getService(Ci.nsIExternalProtocolService);
      const { possibleApplicationHandlers, preferredAction, defaultDescription } = service.getProtocolHandlerInfo("magnet");
      const handlers = [...possibleApplicationHandlers.enumerate(Ci.nsIHandlerApp)];
      return {
        names: handlers.map(({ name }) => name),
        opens: preferredAction === Ci.nsIHandlerInfo.useSystemDefault ? defaultDescription : preferredAction,
      };
    })()`);
    assert.deepEqual(offer, { names: ["Libre Download Manager"], opens: "Other" });

    const address = await extensionPage(id, `magnet.html?link=${encodeURIComponent(magnet)}`);
    const tab = await openPage(site);
    await tab.navigate(address);
    const text = (selector) => tab.evaluate(`document.querySelector("${selector}").textContent`);
    await until("the name", async () => (await text("#name")) === "A torrent & more");
    await takeScreenshots(tab, "magnet");
    assert.deepEqual(torrents(), []);
    await tab.evaluate(`document.querySelector("#download").click()`);
    await until("the torrent", () => torrents().length === 1);
    await until("the way back", async () => (await tab.evaluate("location.href")).startsWith(site));
    await tab.navigate(await extensionPage(id, "magnet.html?link=javascript%3Aalert(1)"));
    await until("the refusal", async () => /not a magnet link/.test(await text("#status")));
    assert.equal(await tab.evaluate(`document.querySelector("#download").disabled`), true);
    await tab.close();
  },

  async "downloads from the context menu while switched off"() {
    await setSettings({ capture: false });
    try {
      await page.evaluate(`document.body.innerHTML = '<a id="menu" href="/cookie.bin">Link</a>'`);
      assert.equal(await chooseFromMenu(page, "#menu", "Download link"), "Download link");
      await until("the download", () => engineList().find(({ state }) => state === "completed"));
      assert.deepEqual(fs.readFileSync(path.join(dirs.engine, "cookie.bin")), file);
      const { headers } = engineRequests("/cookie.bin")[0];
      assert.equal(headers.referer, await page.evaluate("location.href"));
      assert.equal(headers["user-agent"], await page.evaluate("navigator.userAgent"));
    } finally {
      await setSettings({ capture: true });
    }
  },

  async "reports a failure from the context menu"() {
    await page.evaluate(`document.body.innerHTML = '<img id="menu" src="/image.png" width="50" height="50">'`);
    await until("the image", () => page.evaluate(`document.querySelector("#menu").complete`));
    ldm("stop");
    setEngine(false);
    try {
      await chooseFromMenu(page, "#menu", "Download image");
      const { title, text } = await until("the notification", async () =>
        (await chromeWindow.evaluate("window.shownAlerts"))[0]);
      assert.equal(title, "Download not started");
      assert.match(text, /engine[^]*\/image\.png/);
    } finally {
      setEngine(true);
    }
  },

  async "asks for access to websites and leaves everything to the browser without it"() {
    await withholdWebsites();
    await until("the badge", async () => (await badge()) === "!");
    await page.click("/withheld.bin");
    await expectLeftToBrowser("withheld.bin");
    await reset();

    const popup = await openPopup();
    await until("the hint", () => popup.evaluate(`!document.querySelector("#access").hidden`));
    await takeScreenshots(popup, "popup-access");
    await clickInSelectedTab(await popup.evaluate(`(({ x, y }) => ({ x: x + 5, y: y + 5 }))(
      document.querySelector("#allow").getBoundingClientRect())`));
    await until("the question", () => chromeWindow.evaluate(`(() => {
      const question = PopupNotifications.getNotification("addon-webext-permissions");
      question?.mainAction.callback({});
      question?.remove();
      return !!question;
    })()`));
    await until("the badge", async () => (await badge()) === "");
    await until("the hint to go", () => popup.evaluate(`document.querySelector("#access").hidden`));
    await popup.close();
    await page.click("/granted.bin");
    await expectCaptured("granted.bin");
  },

  async "shows the popup under its button"() {
    await chromeWindow.evaluate(`void (async () => {
      const { ExtensionParent } = ChromeUtils.importESModule("resource://gre/modules/ExtensionParent.sys.mjs");
      const { extension } = WebExtensionPolicy.getByID("${id}");
      await ExtensionParent.apiManager.global.browserActionFor(extension).triggerAction(window);
    })()`);
    const size = await until("the popup", () => chromeWindow.evaluate(`(() => {
      const popup = document.querySelector("browser.webextension-popup-browser");
      const { width = 0, height = 0 } = popup?.getBoundingClientRect() ?? {};
      return popup?.closest("panel")?.state === "open" && height > 100 && { width, height };
    })()`));
    assert.ok(size.width >= 320, JSON.stringify(size));
    await chromeWindow.evaluate(`void document.querySelector("browser.webextension-popup-browser").closest("panel").hidePopup()`);
  },

  ...popupChecks({ open: openPopup, badge, manifest: manifestFile, takeScreenshots }),

  ...pageChecks({
    openPage,
    openExtensionPage,
    inside,
    move,
    press,
    key,
    api: (code) => helper.evaluate(code),
    menu(tab, entry, selector) {
      const titles = {
        "link-video": "Download video behind",
        "page-video": "Download video on this page",
        selection: "Download selected links",
      };
      return chooseFromMenu(tab, selector, titles[entry]);
    },
    takeScreenshots,
  }),
};

const last = {
  async "leaves the cookie nowhere"() {
    const messages = await chromeWindow.evaluate(`[
      ...Services.console.getMessageArray().map(String),
      ...Cc["@mozilla.org/consoleAPI-storage;1"].getService(Ci.nsIConsoleAPIStorage).getEvents()
        .map((event) => JSON.stringify(event.arguments)),
    ]`);
    const stored = await helper.evaluate("chrome.storage.local.get(null)");
    const lines = [...browser.output.split("\n"), ...messages, JSON.stringify(stored)];
    assert.deepEqual(lines.filter((line) => line.includes(secret)), []);
    assert.deepEqual(filesWithSecret(home, path.join(temp, ".cache")), []);
  },

  async "causes no error in the browser's console"() {
    const errors = await chromeWindow.evaluate(`Services.console.getMessageArray()
      .filter((message) => message instanceof Ci.nsIScriptError && message.sourceName.startsWith("moz-extension:"))
      .map(String)`);
    // The checks close the popup and stop the event page while the app has yet to answer, and Firefox ends
    // whatever script happens to run when a page is left.
    assert.deepEqual(errors.filter((error) => !/after context unloaded|terminated by timeout/.test(error)), []);
  },
};

async function stopEventPage() {
  const state = await chromeWindow.evaluate(`(async () => {
    const { extension } = WebExtensionPolicy.getByID("${id}");
    await extension.terminateBackground({ disableResetIdleForTest: true });
    return extension.backgroundState;
  })()`);
  assert.equal(state, "stopped");
}

/** Like the switches on the extension's page in about:addons. */
function withholdWebsites() {
  return chromeWindow.evaluate(`(async () => {
    const { ExtensionPermissions } = ChromeUtils.importESModule("resource://gre/modules/ExtensionPermissions.sys.mjs");
    const withheld = { permissions: [], origins: ["http://*/*", "https://*/*"] };
    await ExtensionPermissions.remove("${id}", withheld, WebExtensionPolicy.getByID("${id}").extension);
  })()`);
}

async function openPopup() {
  const popup = await openPage(await extensionPage(id, "popup.html"));
  // BiDi does not switch to pages of extensions.
  await chromeWindow.evaluate("void (gBrowser.selectedTab = gBrowser.tabs.at(-1))");
  const isOpen = async () => (await bidi.contexts()).some(({ context }) => context === popup.context);
  return Object.assign(popup, { isOpen });
}

/** Real input, which some API demand and BiDi does not send to pages of extensions. */
function clickInSelectedTab({ x, y }) {
  return chromeWindow.evaluate(`(() => {
    const { left, top } = gBrowser.selectedBrowser.getBoundingClientRect();
    for (const type of ["mousemove", "mousedown", "mouseup"]) {
      const event = { button: 0, clickCount: type === "mousemove" ? 0 : 1 };
      window.synthesizeMouseEvent(type, left + ${x}, top + ${y}, event, {});
    }
  })()`);
}

/** Of the whole window with `isAll`, otherwise of what the page holds. */
async function takeScreenshots(popup, name, isAll = false) {
  if (!options.screenshots) return;
  fs.mkdirSync(options.screenshots, { recursive: true });
  const clip = await popup.evaluate(`(({ width, height }) => ({ width, height }))(
    ${isAll} ? { width: innerWidth, height: innerHeight } : document.body.getBoundingClientRect())`);
  for (const [value, scheme] of ["dark", "light"].entries()) {
    await chromeWindow.evaluate(`Services.prefs.setIntPref("layout.css.prefers-color-scheme.content-override", ${value})`);
    await until("the scheme", () => popup.evaluate(`matchMedia("(prefers-color-scheme: ${scheme})").matches`));
    const data = await chromeWindow.evaluate(`(async () => {
      const { currentWindowGlobal } = gBrowser.selectedBrowser.browsingContext;
      const area = new DOMRect(0, 0, ${clip.width}, ${clip.height});
      const image = await currentWindowGlobal.drawSnapshot(area, 2, "white");
      const canvas = Object.assign(document.createElementNS("http://www.w3.org/1999/xhtml", "canvas"), image);
      canvas.width = image.width;
      canvas.height = image.height;
      canvas.getContext("2d").drawImage(image, 0, 0);
      return canvas.toDataURL();
    })()`);
    fs.writeFileSync(path.join(options.screenshots, `${name}-${scheme}.png`), Buffer.from(data.split(",")[1], "base64"));
  }
  await chromeWindow.evaluate(`Services.prefs.clearUserPref("layout.css.prefers-color-scheme.content-override")`);
}

routes["/frame-with-download"] = (request, response) => {
  const name = new URL(request.url, site).search.slice(1);
  sendPage(response, `<script>location.href = "/${name}.bin"</script>`);
};

await run({ ...checks, ...onlineChecks((url) => page.click(url)) }, {
  reset,
  last,
  async finish() {
    const exited = once(browser, "exit");
    await Promise.race([exited, bidi.send("browser.close").then(() => exited)]);
  },
});
