// Drives the extension in a headless Chromium with a throwaway profile, against the real native
// host and engine. The checks are spread over several browsers that run at the same time.
// Usage: node scripts/test-extension.mjs [--release] [--screenshots DIR] [--only TEXT]

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { once } from "node:events";
import fs from "node:fs";
import path from "node:path";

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
  run,
  secret,
  setEngine,
  site,
  startBrowser,
  temp,
  torrents,
  until,
} from "./test-extension-shared.mjs";

const chromium = process.env.CHROMIUM ?? "/usr/bin/chromium";
const profile = path.join(env.XDG_CONFIG_HOME, "chromium");
const manifestFile = path.join(profile, "NativeMessagingHosts", hostManifest);

const ID = extensionId(JSON.parse(fs.readFileSync(path.join(extension, "manifest.json"))).key);

function extensionId(key) {
  const hash = createHash("sha256").update(Buffer.from(key, "base64")).digest("hex");
  return hash.slice(0, 32).replace(/./g, (digit) => "abcdefghijklmnop"[parseInt(digit, 16)]);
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

// Set-up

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

async function start() {
  fs.mkdirSync(path.join(profile, "Default"), { recursive: true });
  const preferences = {
    download: { default_directory: dirs.browser, prompt_for_download: false },
    // Otherwise every download of a page after its first needs real mouse input.
    profile: { default_content_setting_values: { automatic_downloads: 1 } },
  };
  fs.writeFileSync(path.join(profile, "Default", "Preferences"), JSON.stringify(preferences));
  prepare();
  writeOtherExtension();
  const browser = startBrowser(chromium, [
    "--headless=new",
    `--user-data-dir=${profile}`,
    "--remote-debugging-port=0",
    `--load-extension=${extension},${dirs.other}`,
    "--disable-features=DisableLoadExtensionCommandLineSwitch",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--password-store=basic",
    "about:blank",
  ]);
  const url = await until(
    "Chromium to start",
    () => /DevTools listening on (ws:\S+)/.exec(browser.output)?.[1],
    15_000,
  );
  return { browser, devtools: await DevTools.connect(url) };
}

const { browser, devtools } = await start();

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

  async "keeps cookies back that the browser keeps back from other sites"() {
    const target = `http://localhost:${port}`;
    for (const sameSite of ["strict", "lax"]) {
      const cookie = JSON.stringify({ url: target, name: sameSite, value: "1", sameSite });
      await worker.evaluate(`chrome.cookies.set(${cookie})`);
    }
    await click(`${target}/samesite.bin`);
    await expectCaptured("samesite.bin");
    const [own] = log.filter(({ path }) => path === "/samesite.bin");
    assert.equal(own.headers.cookie, "lax=1");
    assert.equal(engineRequests("/samesite.bin")[0].headers.cookie, own.headers.cookie);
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

  async "hands over a torrent file, however small, and gets what it stands for"() {
    await setSettings({ skipSmall: true });
    try {
      await click("/example.torrent");
      const [download] = await until("the torrent", () => torrents().length > 0 && torrents());
      assert.equal(download.filename, "real.txt");
      await until("the browser's entry to go", async () => (await browserItems()).length === 0);
      assert.deepEqual(fs.readdirSync(dirs.browser), []);
    } finally {
      await setSettings({ skipSmall: false });
    }
  },

  async "leaves magnet links alone until the user wants something else"() {
    const scripts = () => worker.evaluate("chrome.scripting.getRegisteredContentScripts()");
    assert.deepEqual(await scripts(), []);
    const popup = await openPage(`chrome-extension://${ID}/popup.html`);
    const flip = () => popup.evaluate(`document.querySelector("#magnets").click()`);
    await until("the switch", () => popup.evaluate(`!document.querySelector("#magnets").disabled`));
    assert.equal(await popup.evaluate(`document.querySelector("#magnets-row").hidden`), false);
    // What the page does about it at the end shows whether anybody else took the click. One that nobody
    // takes makes Chromium ask about other programs, and that question swallows all further clicks. So
    // the page keeps the first one to itself.
    const tab = await openPage(site);
    await tab.evaluate(`{
      document.body.innerHTML = '<a href="${magnet.replaceAll("&", "&amp;")}" style="position:fixed;inset:0">x</a>';
      globalThis.wasTaken = undefined;
      globalThis.keepsClicks = true;
      addEventListener("click", (event) => {
        if (!keepsClicks) return setTimeout(() => (wasTaken = event.defaultPrevented));
        wasTaken = event.defaultPrevented;
        event.preventDefault();
      });
    }`);
    const press = async () => {
      await tab.evaluate("wasTaken = undefined");
      await devtools.send("Target.activateTarget", { targetId: tab.targetId });
      for (const type of ["mousePressed", "mouseReleased"]) {
        await tab.send("Input.dispatchMouseEvent", { type, x: 50, y: 50, button: "left", clickCount: 1 });
      }
      return until("the click", async () => {
        const taken = await tab.evaluate("wasTaken ?? null");
        return taken !== null && { taken };
      });
    };
    assert.deepEqual(await press(), { taken: false });
    assert.deepEqual(torrents(), []);

    await flip();
    await until("the script", async () => (await scripts()).length === 1);
    await until("the script in the page", () =>
      worker.evaluate(`(async () => {
        const [page] = await chrome.tabs.query({ url: ${JSON.stringify(`${new URL(site).origin}/*`)} });
        const func = () => Boolean(globalThis.ldmWatchesMagnets);
        return (await chrome.scripting.executeScript({ target: { tabId: page.id }, func }))[0].result;
      })()`),
    );
    await tab.evaluate("keepsClicks = false");
    assert.deepEqual(await press(), { taken: true });
    const [download] = await until("the torrent", () => torrents().length > 0 && torrents());
    assert.equal(download.filename, "A torrent & more");
    ldm("cancel", "all");
    ldm("clear");
    // A page can make up clicks, but gets nothing with them.
    await tab.evaluate(`document.querySelector("a").click()`);
    await until("the made-up click", () => tab.evaluate("wasTaken !== undefined"));
    assert.deepEqual(torrents(), []);

    await flip();
    await until("the script to go", async () => (await scripts()).length === 0);
    for (const { targetId } of [tab, popup]) await devtools.send("Target.closeTarget", { targetId });
  },

  async "adds a magnet link from the context menu"() {
    // A pattern that the browser does not know would only leave the entry out.
    const problem = await worker.evaluate(`new Promise((resolve) => chrome.contextMenus.update(
      "link", { targetUrlPatterns: ["http://*/*", "https://*/*", "magnet:*"] },
      () => resolve(chrome.runtime.lastError?.message ?? "")))`);
    assert.equal(problem, "");
    await clickMenu("link", { linkUrl: magnet });
    await until("the torrent", () => torrents().length === 1);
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

  async "says so and leaves everything to the browser without access to websites"() {
    const settings = await openPage(`chrome://extensions/?id=${ID}`);
    const setAccess = (hostAccess) =>
      settings.evaluate(`chrome.developerPrivate.updateExtensionConfiguration({ extensionId: "${ID}", hostAccess: "${hostAccess}" })`);
    await setAccess("ON_CLICK");
    try {
      await until("the badge", async () => (await worker.evaluate("chrome.action.getBadgeText({})")) === "!");
      await click("/withheld.bin");
      await expectLeftToBrowser("withheld.bin");
      const popup = await openPage(`chrome-extension://${ID}/popup.html`);
      await until("the hint", () => popup.evaluate(`!document.querySelector("#access").hidden`));
      await takeScreenshots(popup, "popup-access");
      await devtools.send("Target.closeTarget", { targetId: popup.targetId });
    } finally {
      await setAccess("ON_ALL_SITES");
    }
    await until("the badge", async () => (await worker.evaluate("chrome.action.getBadgeText({})")) === "");
    await devtools.send("Target.closeTarget", { targetId: settings.targetId });
  },

  ...popupChecks({
    async open() {
      const popup = await openPage(`chrome-extension://${ID}/popup.html`);
      const { targetId } = popup;
      return Object.assign(popup, {
        close: () => devtools.send("Target.closeTarget", { targetId }),
        isOpen: async () => (await devtools.targets()).some((target) => target.targetId === targetId),
      });
    },
    badge: () => worker.evaluate("chrome.action.getBadgeText({})"),
    manifest: manifestFile,
    takeScreenshots,
  }),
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

worker = await extensionWorker(ID);
page = await openPage(site);
await worker.evaluate(`chrome.cookies.set({ url: "${site}", name: "session", value: "${secret}", httpOnly: true })`);
await run({ ...checks, ...onlineChecks(click) }, {
  reset,
  last: {
    async "leaves the cookie nowhere"() {
      assert.deepEqual(filesWithSecret(profile), []);
      assert.ok(!browser.output.includes(secret));
    },
  },
  async finish() {
    const exited = once(browser, "exit");
    // The browser may be gone before it answers.
    await Promise.race([exited, devtools.send("Browser.close").then(() => exited)]);
  },
});
