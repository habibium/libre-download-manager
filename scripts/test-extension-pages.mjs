// Checks for what the extension adds to web pages, for its page of links and for its popup, in every browser.

import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";

import {
  downloadInfo, engineList, refusal, routes, secret, sendPage, site, until, useAnswers, useDemo,
} from "./test-extension-shared.mjs";

/** Codes of the engine. */
const [KNOWN, NO_VIDEO] = [5, 7];
/** The panel ignores clicks on something new for a moment. */
const READ_MS = 400;

const video = (attributes = "") =>
  `<video ${attributes} style="display:block;width:640px;height:360px;background:#246"></video>`;
const html = (title, body) =>
  `<!doctype html><html lang="en"><title>${title}</title><style>body{margin:0}</style>${body}</html>`;

/** Every way to have a video, each below the other. The number is the line of 400 pixels it is on. */
const PLACES = {
  plain: video(),
  // Like most players: something transparent on top takes the pointer.
  covered: `<div style="position:relative;width:640px">${video()}<div style="position:absolute;inset:0"><i>x</i></div></div>`,
  untouchable: `<div style="width:640px">${video('class="untouchable"')}</div>`,
  shadow: `<x-player data-mode="open"></x-player>`,
  closed: `<x-player data-mode="closed"></x-player>`,
  frame: `<iframe src="/frame-with-video" style="border:0;width:640px;height:360px"></iframe>`,
  written: `<iframe srcdoc="<body style='margin:0'>${video().replaceAll('"', "&quot;")}" style="border:0;width:640px;height:360px"></iframe>`,
  late: `<div id="late"></div>`,
  small: `<video style="width:120px;height:80px;background:#246"></video>`,
  none: "<p>Only text",
};

Object.assign(routes, {
  "/videos": (_, response) =>
    sendPage(response, html("Videos", `
      <style>.untouchable { pointer-events: none } div { color: red !important; opacity: 0.99 } .row { height: 400px }
        button { display: none !important } [popover] { transform: scale(0) }</style>
      ${Object.values(PLACES).map((place) => `<section class="row">${place}</section>`).join("")}
      <script>
        customElements.define("x-player", class extends HTMLElement {
          constructor() {
            super();
            this.attachShadow({ mode: this.dataset.mode }).innerHTML =
              '<div style="position:relative;width:640px">${video()}<div style="position:absolute;inset:0"></div></div>';
          }
        });
        setTimeout(() => (document.querySelector("#late").innerHTML = '${video()}'), 200);
      </script>`)),
  "/frame-with-video": (_, response) => sendPage(response, html("Frame", video())),
  "/watch": (_, response) => sendPage(response, html("(3) A film", video())),
  "/dialog": (_, response) =>
    sendPage(response, html("Dialog", `${video()}<dialog style="width:500px;height:300px;margin:20px"><p>Cookies?</dialog>
      <script>document.querySelector("dialog").showModal()</script>`)),
  "/stream": (_, response) =>
    sendPage(response, html("A stream", `${video()}<script>
      fetch("/hls/film/master.m3u8").then(() => fetch("/hls/film/720/index.m3u8")).then(() => (document.title = "Playing"))
    </script>`)),
  "/hls/film/master.m3u8": (_, response) => response.writeHead(200).end("#EXTM3U"),
  "/hls/film/720/index.m3u8": (_, response) => response.writeHead(200).end("#EXTM3U"),
  "/file": (_, response) => sendPage(response, html("A file", video('src="/clip%20one.bin"'))),
  "/posts": (_, response) =>
    sendPage(response, html("All posts", ["one", "two"].map((name) => `<article style="height:420px">
      <h2><a href="/posts/${name}?from=list">Post ${name}</a></h2>${video()}</article>`).join(""))),
  "/links": (_, response) =>
    sendPage(response, html("Course: material", `
      <p id="part">See <a href="/a/handbook.pdf">Handbook</a> and <a href="/a/photos.zip">Photos</a>,
        or http://plain.example.org/notes.txt</p>
      <a href="/a/slides.pdf">Slides</a> <a href="/a/handbook.pdf#page=2">Handbook again</a>
      <a href="/about">About us</a> <a href="javascript:alert(1)">Script</a> <a href="mailto:a@b">Mail</a>
      <a href="#top">Top</a> <a href="magnet:?xt=urn:btih:1">Torrent</a> <img src="/image.png" alt="A picture">
      <script>
        document.body.append(Object.assign(document.createElement("a"), { href: "/a/late.mp4", textContent: "Late" }));
      </script>`)),
});

const preview = (more) => ({
  url: "", title: "The real title", author: "Somebody", site: "Example", duration: 635, is_live: false, thumbnail: null,
  qualities: [{ height: 1080, fps: 60, is_hdr: false, size: 310e6 }, { height: 480, fps: 30, is_hdr: false, size: 62e6 }],
  audio_size: 10e6, subtitles: [], entries: [], ...more,
});

/**
 * `inside` calls a function with the closed shadow root of the button or panel, `move` and `press` are the mouse and
 * `key` the keyboard, `api` runs code in the extension, and `menu` chooses an entry of the context menu.
 */
export function pageChecks({ openPage, openExtensionPage, inside, move, press, key, api, menu, takeScreenshots }) {
  const boxOf = (tab, wanted) =>
    inside(tab, (root, wanted) => {
      const byText = (button) => button.checkVisibility() && button.textContent.includes(wanted.slice(5));
      const element = wanted.startsWith("text=")
        ? [...root.querySelectorAll("button")].find(byText)
        : root.querySelector(wanted);
      const { x, y, width, height } = element?.getBoundingClientRect() ?? {};
      return element ? { x: x + width / 2, y: y + height / 2, width, height } : null;
    }, wanted);
  const textOf = (tab) => inside(tab, (root) => root.querySelector(".panel")?.innerText.replace(/\s+/g, " ") ?? null);
  const hasText = (tab, text, timeout) =>
    until(`“${text}”`, async () => (await textOf(tab))?.includes(text), timeout);

  /** Twice, because a single event may come before the page is ready for it. */
  const point = async (tab, x, y) => {
    await move(tab, x, y);
    await sleep(30);
    await move(tab, x + 3, y + 3);
  };
  const clickOn = async (tab, wanted) => {
    const { x, y } = await until(wanted, () => boxOf(tab, wanted));
    await move(tab, x, y);
    await press(tab, x, y);
  };
  /** Like somebody who tries again when the page moves something at the wrong moment. */
  const showPanel = async (tab, x = 300, y = 200) => {
    await until("the panel", async () => {
      await point(tab, x, y);
      await clickOn(tab, ".button");
      await sleep(100);
      return boxOf(tab, ".panel");
    });
    await sleep(READ_MS);
  };
  const settings = (changes) => api(`chrome.storage.local.set(${JSON.stringify(changes)})`);

  return {
    async "shows a button on videos wherever they are, and takes it away again"() {
      const tab = await openPage(`${site}/videos`);
      await until("the late video", () => tab.evaluate(`!!document.querySelector("#late video")`));
      for (const [index, place] of Object.keys(PLACES).entries()) {
        const scrolled = await tab.evaluate(`(scrollTo(0, ${index * 400}), new Promise((resolve) =>
          requestAnimationFrame(() => resolve(${index * 400} - scrollY))))`);
        await move(tab, 720, 5);
        await until("no button", async () => !(await boxOf(tab, ".button")));
        await point(tab, 60, scrolled + 60);
        if (["small", "none"].includes(place)) {
          await sleep(300);
          assert.equal(await boxOf(tab, ".button"), null, place);
        } else {
          const box = await until(`the button on “${place}”`, () => boxOf(tab, ".button"));
          assert.ok(box.width > 60 && Math.round(box.height) === 32, `${place}: ${JSON.stringify(box)}`);
        }
      }
      // It goes with the pointer, and leaves nothing behind.
      await tab.evaluate("scrollTo(0, 0)");
      await point(tab, 60, 60);
      await until("the button", () => boxOf(tab, ".button"));
      const before = await tab.evaluate("document.documentElement.scrollHeight");
      await move(tab, 720, 60);
      await until("the button to go", async () => !(await tab.evaluate(`!!document.querySelector("html > div")`)));
      assert.equal(await tab.evaluate("document.documentElement.scrollHeight"), before);
      await tab.close();
    },

    async "leaves videos alone that something else covers"() {
      const tab = await openPage(`${site}/dialog`);
      await point(tab, 200, 150);
      await sleep(400);
      assert.equal(await boxOf(tab, ".button"), null);
      await tab.close();
    },

    async "offers what is on the page, and passes on the choice with the cookies of the site"() {
      const requests = await useAnswers({
        "media.inspect": () => preview({ url: `${site}/watch?canonical` }),
        "download.add": ({ if_known }) =>
          if_known === "refuse" ? { refused: { code: KNOWN, message: "it is there", data: { id: 1 } } } : downloadInfo(),
      });
      const tab = await openPage(`${site}/watch`);
      await showPanel(tab);
      await hasText(tab, "480p 62 MB");
      const text = await textOf(tab);
      assert.match(text, /^The real title 10:35 · Somebody · Example Best quality 1080p60 · 310 MB Sound only 10 MB/);
      await takeScreenshots(tab, "video-panel", true);

      const [asked] = requests.of("media.inspect");
      assert.equal(asked.url, `${site}/watch`);
      assert.deepEqual(asked.cookies.find(({ name }) => name === "session"), {
        domain: "127.0.0.1", path: "/", name: "session", value: secret, secure: false, expires: null,
      });

      await clickOn(tab, "text=480p");
      await hasText(tab, "Already in the list. Download again?");
      await sleep(READ_MS);
      await clickOn(tab, "text=Download again");
      await hasText(tab, "Added");
      const [first, second] = requests.of("download.add");
      assert.deepEqual([first.url, first.referrer], [`${site}/watch?canonical`, `${site}/watch`]);
      assert.deepEqual([first.media.format, first.media.max_height, first.cookies], ["best", 480, null]);
      assert.equal(first.media.cookies.find(({ name }) => name === "session").value, secret);
      assert.deepEqual([first.if_known, second.if_known], ["refuse", "add"]);
      await tab.close();
    },

    async "does not make anybody wait who knows what they want"() {
      let answer;
      const requests = await useAnswers({
        "media.inspect": () => new Promise((resolve) => (answer = () => resolve(preview()))),
      });
      const tab = await openPage(`${site}/watch`);
      await showPanel(tab);
      assert.match(await textOf(tab), /^A film 127\.0\.0\.1 Best quality Sound only Looking for more…/);
      await clickOn(tab, "text=Sound only");
      await hasText(tab, "Looking for the video…");
      // The rest happens without the panel.
      await key(tab, "Escape");
      await until("the panel to go", async () => !(await boxOf(tab, ".panel")));
      answer();
      const [added] = await until("the download", () => requests.of("download.add").length > 0 && requests.of("download.add"));
      assert.deepEqual([added.media.format, added.media.max_height], ["audio", null]);

      // Without a choice, nobody needs the answer any more.
      await sleep(300);
      await tab.evaluate(`history.replaceState(null, "", "/watch?other")`);
      await showPanel(tab);
      const search = await until("the search", () => requests.findLast(({ method, params }) =>
        method === "media.inspect" && params.url.endsWith("other")));
      await key(tab, "Escape");
      await until("the end of the search", () => search.isGone);
      await tab.close();
    },

    async "goes on with a stream, or else with the file, where the page is not known"() {
      const requests = await useAnswers({
        "media.inspect": ({ url }) =>
          url.endsWith("master.m3u8")
            ? preview({ title: "master", qualities: [{ height: 0, fps: 0, is_hdr: false, size: null }] })
            : refusal(NO_VIDEO, "there is no video here"),
      });
      let tab = await openPage(`${site}/stream`);
      await until("the stream", async () => (await tab.evaluate("document.title")) === "Playing");
      await showPanel(tab);
      await hasText(tab, "Sound only as MP3");
      assert.match(await textOf(tab), /^Playing 10:35 · Somebody · Example Best quality Sound only 10 MB Sound only as MP3/);
      assert.deepEqual(requests.of("media.inspect").map(({ url }) => url), [`${site}/stream`, `${site}/hls/film/master.m3u8`]);
      await clickOn(tab, "text=Best quality");
      await hasText(tab, "Added");
      const [stream] = requests.of("download.add");
      assert.deepEqual([stream.url, stream.filename, stream.referrer], [`${site}/hls/film/master.m3u8`, "Playing", `${site}/stream`]);
      await tab.close();

      tab = await openPage(`${site}/file`);
      await showPanel(tab);
      await hasText(tab, "clip one.bin");
      await clickOn(tab, "text=Download the file");
      await hasText(tab, "Added");
      const file = requests.of("download.add").at(-1);
      assert.deepEqual([file.url, file.media, file.referrer], [`${site}/clip%20one.bin`, null, `${site}/file`]);
      assert.match(file.cookies, new RegExp(`session=${secret}`));
      await tab.close();

      tab = await openPage(`${site}/watch`);
      await showPanel(tab);
      await hasText(tab, "There is no video here. Play the video for a moment, then try again. Try again");
      await tab.close();
    },

    async "asks for the post in a list, not for the list"() {
      const requests = await useAnswers({ "media.inspect": () => preview() });
      const tab = await openPage(`${site}/posts`);
      const top = await tab.evaluate(`(scrollTo(0, 1000), document.querySelectorAll("video")[1].getBoundingClientRect().top)`);
      await showPanel(tab, 200, top + 100);
      await hasText(tab, "1080p60");
      assert.equal(requests.of("media.inspect")[0].url, `${site}/posts/two`);
      await tab.close();
    },

    async "asks before it fetches programs for videos, and goes on with them"() {
      await useDemo("empty");
      const tab = await openPage(`${site}/watch`);
      await showPanel(tab);
      await clickOn(tab, "text=Best quality");
      await hasText(tab, "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72 MB).");
      await takeScreenshots(tab, "video-tools", true);
      assert.equal(engineList().length, 0);
      await sleep(READ_MS);
      await clickOn(tab, "text=Get them");
      await hasText(tab, "Getting the programs for videos…");
      await hasText(tab, "Added", 15_000);
      assert.equal(engineList()[0].kind, "media");
      await tab.close();
    },

    async "lets no page press the button or see what happens in the panel"() {
      const requests = await useAnswers({ "media.inspect": () => preview() });
      const tab = await openPage(`${site}/watch`);
      await tab.evaluate(`(() => {
        globalThis.seen = [];
        for (const type of ["click", "mousedown", "pointerdown", "keydown", "keyup", "focusin"]) {
          for (const target of [window, document]) {
            for (const capture of [true, false]) {
              target.addEventListener(type, (event) => {
                if (event.target?.popover) seen.push(type);
                if (type === "keydown") event.preventDefault();
              }, { capture });
            }
          }
        }
      })()`);
      await point(tab, 300, 200);
      const box = await until("the button", () => boxOf(tab, ".button"));
      const host = `document.querySelector("html > [popover]")`;
      assert.equal(await tab.evaluate(`${host}.shadowRoot === null && ${host}.childNodes.length === 0`), true);
      await tab.evaluate(`(() => {
        const at = { clientX: ${box.x}, clientY: ${box.y}, bubbles: true, composed: true, detail: 1 };
        for (const type of ["pointerdown", "pointerup", "mousedown", "mouseup", "click"]) {
          ${host}.dispatchEvent(new MouseEvent(type, at));
        }
        ${host}.dispatchEvent(new MouseEvent("click", { ...at, detail: 0 }));
        ${host}.click();
        postMessage({ type: "ask", key: "x", title: "x" }, "*");
      })()`);
      await sleep(300);
      assert.equal(await boxOf(tab, ".panel"), null);
      assert.deepEqual(requests.of("media.inspect"), []);
      await tab.evaluate("void (seen.length = 0)");

      // Other extensions write harmless things into every element, however often.
      for (let index = 0; index < 9; index += 1) await tab.evaluate(`${host}.style.setProperty("--other", ${index})`);
      assert.ok(await boxOf(tab, ".button"));

      // Hiding the panel, to have it clicked by somebody who does not see it, is undone.
      await point(tab, 320, 220);
      await clickOn(tab, ".button");
      await until("the panel", () => boxOf(tab, ".panel"));
      await tab.evaluate(`${host}.setAttribute("style", "opacity: 0 !important; left: 0 !important")`);
      await until("the repair", () => tab.evaluate(`getComputedStyle(${host}).opacity === "1"`));
      await sleep(READ_MS);
      await hasText(tab, "1080p60");
      await key(tab, "ArrowDown");
      await key(tab, "Enter");
      await hasText(tab, "Added");
      assert.equal(requests.of("download.add")[0].media.format, "audio");
      // Of the keyboard, a page learns that something was clicked, but not what.
      assert.deepEqual((await tab.evaluate("seen")).filter((type) => type !== "click"), []);
      await tab.close();
    },

    async "can be used with the keyboard and gives the focus back"() {
      await useAnswers({ "media.inspect": () => preview() });
      const tab = await openPage(`${site}/watch`);
      await tab.evaluate(`(() => {
        const field = Object.assign(document.createElement("input"), { id: "field" });
        document.body.append(field);
        field.focus();
      })()`);
      await showPanel(tab);
      await hasText(tab, "480p");
      const focused = () => inside(tab, (root) => root.activeElement?.textContent ?? null);
      assert.match(await focused(), /^Best quality/);
      await key(tab, "ArrowDown");
      await key(tab, "ArrowDown");
      assert.match(await focused(), /^480p/);
      await key(tab, "ArrowUp");
      assert.match(await focused(), /^Sound only/);
      const described = await inside(tab, (root) => {
        const panel = root.querySelector("[role=dialog]");
        return root.getElementById(panel.getAttribute("aria-labelledby")).textContent;
      });
      assert.equal(described, "The real title");
      await key(tab, "Escape");
      await until("the panel to go", async () => !(await boxOf(tab, ".panel")));
      assert.equal(await tab.evaluate("document.activeElement.id"), "field");
      await tab.close();
    },

    async "works in full screen"() {
      await useAnswers({ "media.inspect": () => preview() });
      const tab = await openPage(`${site}/videos`);
      await tab.evaluate(`document.querySelectorAll("section")[1].firstElementChild.requestFullscreen()`);
      await until("full screen", () => tab.evaluate("!!document.fullscreenElement && innerHeight > 300"));
      await sleep(300);
      await showPanel(tab, 100, 100);
      await hasText(tab, "1080p60");
      await clickOn(tab, "text=Best quality");
      await hasText(tab, "Added");
      // It stays when the page gets its normal size back.
      await tab.evaluate("document.exitFullscreen()");
      await sleep(300);
      await hasText(tab, "Added");
      await tab.close();
    },

    async "keeps the button away from a site, and brings it back"() {
      await useAnswers({ "media.inspect": () => preview() });
      const scripts = () => api("chrome.scripting.getRegisteredContentScripts().then((all) => all.map(({ id }) => id).sort())");
      const tab = await openPage(`${site}/watch`);
      const hasButton = async () => {
        await tab.activate();
        await point(tab, 300, 200);
        await sleep(400);
        const box = await boxOf(tab, ".button");
        await move(tab, 720, 300);
        await until("no button", async () => !(await boxOf(tab, ".button")));
        return box !== null;
      };
      try {
        await showPanel(tab);
        await clickOn(tab, "[aria-expanded]");
        await clickOn(tab, "text=Hide the button on 127.0.0.1");
        await hasText(tab, "The button stays away from 127.0.0.1.");
        await sleep(READ_MS);
        await clickOn(tab, "text=OK");
        assert.equal(await hasButton(), false);
        await tab.evaluate("location.reload()");
        await sleep(500);
        assert.equal(await hasButton(), false);

        const popup = await openExtensionPage("popup.html");
        const flip = (selector) => popup.evaluate(`document.querySelector("${selector}").click()`);
        await until("the switch", () => popup.evaluate(`!document.querySelector("#site-button").disabled`));
        assert.equal(await popup.evaluate(`document.querySelector("#site-button").checked`), false);
        await flip("#site-button");
        await until("the button", hasButton);

        // Off means that nothing runs in any page.
        await flip("#video-button");
        await until("no script", async () => !(await scripts()).includes("video-watch"));
        assert.equal(await hasButton(), false);
        await flip("#video-button");
        await until("the script", async () => (await scripts()).includes("video-watch"));
        await until("the button", hasButton);
        await popup.close();
      } finally {
        await settings({ videoButton: true, hiddenSites: [] });
      }
      await tab.close();
    },

    async "asks in the page about a video from the context menu"() {
      const requests = await useAnswers({
        "media.inspect": ({ url }) => (url.endsWith("unknown") ? refusal(NO_VIDEO, "there is no video here") : preview()),
      });
      const tab = await openPage(`${site}/links`);
      await tab.evaluate(`(document.body.innerHTML = '<p>Text</p><a id="menu" href="/film/of-the-day">The film</a>')`);
      await menu(tab, "link-video", "#menu", { linkUrl: `${site}/film/of-the-day`, linkText: "The film" });
      await hasText(tab, "1080p60");
      assert.equal(requests.of("media.inspect")[0].url, `${site}/film/of-the-day`);
      await key(tab, "Escape");
      await until("the panel to go", async () => !(await boxOf(tab, ".panel")));

      // What the page plays is not what is behind the link.
      await tab.evaluate(`fetch("/hls/film/master.m3u8").then(() => {})`);
      await tab.evaluate(`void (document.querySelector("#menu").href = "/film/unknown")`);
      await menu(tab, "link-video", "#menu", { linkUrl: `${site}/film/unknown`, linkText: "The film" });
      await hasText(tab, "There is no video here.");
      assert.deepEqual(requests.of("media.inspect").map(({ url }) => url).slice(1), [`${site}/film/unknown`]);
      await key(tab, "Escape");
      await until("the panel to go", async () => !(await boxOf(tab, ".panel")));
      requests.length = 0;

      await menu(tab, "page-video", "p", {});
      await hasText(tab, "1080p60");
      assert.equal(requests.of("media.inspect")[0].url, `${site}/links`);
      await sleep(READ_MS);
      await clickOn(tab, "text=1080p60");
      await hasText(tab, "Added");
      await tab.close();
    },

    async "lists the links of a page and adds the chosen ones"() {
      const requests = await useAnswers({
        "links.read": ({ text }) => text.split(/\s+/).filter((word) => /^(https?|magnet):/.test(word)).map((url) => {
          const [name, , ending] = /([^/]+)\.(\w+)$/.exec(url) ?? [];
          const category = { pdf: "document", zip: "archive", mp4: "video", png: "picture", txt: "document" }[ending] ?? null;
          const kind = url.startsWith("magnet:") ? "torrent" : category ? "file" : "page";
          return { url, kind, filename: name ?? null, category, label: "" };
        }),
        "settings.get": () => ({ categories: [
          { id: "video", name: "Videos" }, { id: "picture", name: "Pictures" },
          { id: "document", name: "Papers" }, { id: "archive", name: "Archives" },
        ] }),
        "download.add": ({ url }) =>
          url.endsWith("photos.zip") ? { refused: { code: KNOWN, message: "it is there", data: { id: 1 } } } : downloadInfo(),
      });
      const tab = await openPage(`${site}/links`);
      const id = await api(`chrome.tabs.query({}).then((all) => all.findLast(({ url }) => url === "${site}/links").id)`);
      const page = await openExtensionPage(`links.html?tab=${id}`);
      const read = (expression) => page.evaluate(expression);
      const names = () => read(`[...document.querySelectorAll("#list li:not([hidden]) .name")].map(({ textContent }) => textContent)`);
      await until("the links", async () => (await names()).length > 0);
      assert.deepEqual(await names(),
        ["handbook.pdfHandbook", "photos.zipPhotos", "slides.pdfSlides", "About us", "Torrent", "image.pngA picture", "late.mp4Late"]);
      assert.equal(await read(`document.querySelector("#folder").value`), "Course: material");
      assert.equal(await read(`document.querySelector("#download").disabled`), true);

      const tick = (index, shiftKey = false) => read(`document.querySelectorAll("#list li:not([hidden]) input")[${index}]
        .dispatchEvent(new MouseEvent("click", { shiftKey: ${shiftKey}, bubbles: true, cancelable: true })) && null`);
      const chosen = () => read(`document.querySelector("#all-text").textContent`);
      await tick(0);
      await tick(3, true);
      assert.equal(await chosen(), "4 of 7 chosen");
      await tick(3);
      await read(`[...document.querySelectorAll("#categories button")].find((it) => it.textContent.startsWith("Papers")).click()`);
      assert.deepEqual([await names(), await chosen()],
        [["handbook.pdfHandbook", "slides.pdfSlides"], "2 of 2 chosen, 1 more that are not shown"]);
      await read(`document.querySelector("#categories button").click()`);
      await read(`(() => {
        const search = document.querySelector("#search");
        search.value = "LATE";
        search.dispatchEvent(new Event("input"));
      })()`);
      assert.deepEqual(await names(), ["late.mp4Late"]);
      await read(`document.querySelector("#all").click()`);
      await takeScreenshots(page, "links", true);
      await read(`document.querySelector("#download").click()`);
      const result = await until("the result", () => read(`document.querySelector("#result").textContent`));
      assert.equal(result, "3 added, 1 in the list already.");

      const added = requests.of("download.add");
      assert.deepEqual(added.map(({ url }) => url),
        ["handbook.pdf", "photos.zip", "slides.pdf", "late.mp4"].map((name) => `${site}/a/${name}`));
      for (const { folder, referrer, cookies, if_known } of added) {
        assert.deepEqual([folder, referrer, if_known], ["Course: material", `${site}/links`, "refuse"]);
        assert.match(cookies, new RegExp(`session=${secret}`));
      }
      await page.close();
      await tab.close();
    },

    async "takes the links of a selection, also those that are only text"() {
      const read = ({ text }) => (text.match(/https?:\S+/g) ?? []).map((url) =>
        ({ url, kind: "file", filename: null, category: null, label: "" }));
      const requests = await useAnswers({ "links.read": read });
      const tab = await openPage(`${site}/links`);
      const select = (selector) => tab.evaluate(`getSelection().selectAllChildren(document.querySelector("${selector}"))`);
      await select("#part");
      await menu(tab, "selection", "#part", { selectionText: "See Handbook and Photos" });
      const page = await until("the page of links", () => openExtensionPage(/links\.html\?.*selected=0/));
      await until("the links", () => page.evaluate(`document.querySelectorAll("#list li").length === 3`));
      assert.equal(await page.evaluate(`document.querySelector("#all-text").textContent`), "3 of 3 chosen");
      assert.equal(await page.evaluate("document.title"), "Selected links");
      await page.close();

      // A single one needs no question.
      await tab.evaluate(`(document.body.innerHTML = '<p id="one">Just <a href="/a/one.pdf">one</a></p>')`);
      await select("#one");
      await menu(tab, "selection", "#one", { selectionText: "Just one" });
      const [added] = await until("the download", () => requests.of("download.add").length > 0 && requests.of("download.add"));
      assert.equal(added.url, `${site}/a/one.pdf`);
      await tab.close();
    },

    async "pauses and resumes downloads in the popup"() {
      const downloads = ["one", "two", "three", "four"].map((name, index) => downloadInfo({
        id: index + 1, filename: `${name}.iso`, state: "downloading", total: 100, downloaded: 40, url: "http://secret.example/",
        text: { status: "", size: "", speed: "", eta: "", summary: "40 B of 100 B" },
      }));
      const turn = (state) => ({ id }) => Object.assign(downloads.find((it) => it.id === id), { state });
      const requests = await useAnswers({
        "download.list": () => downloads,
        "download.pause": turn("paused"),
        "download.resume": turn("connecting"),
      });
      const popup = await openExtensionPage("popup.html");
      const read = (expression) => popup.evaluate(expression);
      const labels = () => read(`[...document.querySelectorAll("#downloads button")].map(({ ariaLabel }) => ariaLabel)`);
      await until("the downloads", async () => (await labels()).length === 3);
      assert.deepEqual(await labels(), ["Pause one.iso", "Pause two.iso", "Pause three.iso"]);
      assert.equal(await read(`document.querySelector("#downloads progress").value`), 0.4);
      assert.equal(await read(`document.querySelector("#open").textContent`), "Show all 4 downloads");
      await read(`document.querySelectorAll("#downloads button")[1].click()`);
      // Those that run come first.
      await until("the pause", async () => (await labels()).join() === "Pause one.iso,Pause three.iso,Pause four.iso");
      await read(`document.querySelectorAll("#downloads button")[0].click()`);
      await read(`document.querySelectorAll("#downloads button")[1].click()`);
      await until("the way back", async () => (await labels()).includes("Resume two.iso"));
      await read(`[...document.querySelectorAll("#downloads button")].find((it) => it.ariaLabel === "Resume two.iso").click()`);
      await until("the resume", () => requests.of("download.resume").length === 1);
      assert.deepEqual(requests.of("download.resume"), [{ id: 2 }]);
      await popup.close();
    },

    async "offers the videos of the page in the popup, too"() {
      const requests = await useAnswers({ "media.inspect": () => preview() });
      const tab = await openPage(`${site}/posts`);
      const popup = await openExtensionPage("popup.html");
      const titles = () => popup.evaluate(`[...document.querySelectorAll("#videos button")].map(({ title }) => title)`);
      await until("the videos", async () => (await titles()).join() === "Post one,Post two");
      await popup.evaluate(`document.querySelectorAll("#videos button")[1].click()`);
      const inPanel = (code) => popup.evaluate(`((root) => ${code})(document.querySelector("#panel").shadowRoot)`);
      await until("the qualities", () => inPanel(`root.textContent.includes("1080p60")`));
      assert.equal(requests.of("media.inspect")[0].url, `${site}/posts/two`);
      assert.ok(requests.of("media.inspect")[0].cookies.some(({ name }) => name === "session"));
      await takeScreenshots(popup, "popup-video");
      await inPanel(`root.querySelector("[data-choice=audio]").click()`);
      await until("the download", () => inPanel(`root.textContent.includes("Added")`));
      assert.equal(requests.of("download.add")[0].media.format, "audio");
      await popup.close();
      await tab.close();
    },
  };
}
