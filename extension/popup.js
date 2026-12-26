import { hasWebsiteAccess, requestWebsiteAccess } from "./access.js";
import { callHost } from "./host.js";
import { openLinks } from "./menus.js";
import { hasMagnetSwitch } from "./page-scripts.js";
import { isListed, loadSettings, readSites, readTypes, saveSettings, siteOf } from "./settings.js";

const REFRESH_MS = 1_000;

const find = (selector) => document.querySelector(selector);
const status = find("#status");
const list = find("#downloads ul");

function create(name, properties = {}, ...children) {
  const element = Object.assign(document.createElement(name), properties);
  element.append(...children);
  return element;
}

function showProblem(error) {
  status.textContent = error.message;
  status.classList.add("problem");
}

/** The tab below the popup, or the last one if this page is in a tab of its own. */
async function currentTab() {
  const [active] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (active && !active.url?.startsWith(location.origin)) return active;
  const tabs = await chrome.tabs.query({ url: ["http://*/*", "https://*/*"] });
  return tabs.sort((a, b) => b.lastAccessed - a.lastAccessed)[0];
}

// Downloads

function createRow({ id }) {
  const name = create("p", { className: "name", dir: "auto" });
  const progress = create("progress");
  const summary = create("p", { className: "summary", dir: "auto" });
  const button = create("button", { type: "button" });
  const row = create("li", {}, name, progress, summary, button);
  row.dataset.id = id;
  button.addEventListener("click", async () => {
    button.disabled = true;
    status.classList.remove("problem");
    try {
      await callHost({ type: row.dataset.action, id });
      await showDownloads();
    } catch (error) {
      showProblem(error);
    }
    button.disabled = false;
  });
  return row;
}

/** Changes a row in place, so that it keeps the focus. */
function updateRow(row, { name, fraction, summary, canPause, canResume }) {
  const [title, progress, facts, button] = row.children;
  title.textContent = title.title = name;
  progress.ariaLabel = `Progress of ${name}`;
  if (fraction === null) progress.removeAttribute("value");
  else progress.value = fraction;
  facts.textContent = summary;
  const action = canResume ? "resume" : "pause";
  button.hidden = !canPause && !canResume;
  if (row.dataset.action === action) return;
  row.dataset.action = action;
  button.ariaLabel = `${canResume ? "Resume" : "Pause"} ${name}`;
  button.replaceChildren(symbol(canResume ? "resume" : "pause"));
}

const SHAPES = {
  resume: "M6 4l10 6-10 6z",
  pause: "M6 4h3v12H6zM11 4h3v12h-3z",
  video: "M10 3v9.5M5.5 8.5L10 13l4.5-4.5M4 17h12",
  links: "M8.5 11.5l3-3M9 6l1.5-1.5a3.5 3.5 0 0 1 5 5L14 11M11 14l-1.5 1.5a3.5 3.5 0 0 1-5-5L6 9",
};

function symbol(name) {
  const [svg, path] = ["svg", "path"].map((name) => document.createElementNS("http://www.w3.org/2000/svg", name));
  const isLine = name === "video" || name === "links";
  const attributes = {
    viewBox: "0 0 20 20",
    width: 16,
    height: 16,
    "aria-hidden": "true",
    fill: isLine ? "none" : "currentColor",
    ...(isLine && { stroke: "currentColor", "stroke-width": 2, "stroke-linecap": "round", "stroke-linejoin": "round" }),
  };
  for (const [name, value] of Object.entries(attributes)) svg.setAttribute(name, value);
  path.setAttribute("d", SHAPES[name]);
  svg.append(path);
  return svg;
}

async function showDownloads() {
  const { downloads, count } = await callHost({ type: "downloads" });
  // What went wrong with a button stays until the next one.
  if (!status.classList.contains("problem")) status.textContent = "Connected";
  const rows = new Map([...list.children].map((row) => [Number(row.dataset.id), row]));
  for (const [index, download] of downloads.entries()) {
    const row = rows.get(download.id) ?? createRow(download);
    rows.delete(download.id);
    updateRow(row, download);
    if (list.children[index] !== row) list.insertBefore(row, list.children[index] ?? null);
  }
  for (const row of rows.values()) row.remove();
  find("#downloads").hidden = count === 0;
  find("#open").textContent = count > downloads.length ? `Show all ${count} downloads` : "Open app";
}

async function followDownloads() {
  try {
    await showDownloads();
  } catch (error) {
    // Asking again would start a host every second for nothing.
    return showProblem(error);
  }
  setTimeout(followDownloads, REFRESH_MS);
}

// Page

async function findVideos(tab) {
  const target = { tabId: tab.id, allFrames: true };
  await chrome.scripting.executeScript({ target, files: ["video-source.js"] });
  const func = () => globalThis.ldmVideoSource.describeAll();
  const frames = await chrome.scripting.executeScript({ target, func });
  const videos = frames.flatMap(({ frameId, result }) => (result ?? []).map((video) => ({ ...video, frameId })));
  videos.sort((a, b) => b.area - a.area);
  return [...new Map(videos.reverse().map((video) => [video.page, video])).values()].reverse();
}

let panel;
const panelRoot = find("#panel").attachShadow({ mode: "open" });
panelRoot.addEventListener("click", ({ target }) => panel?.press(target));
panelRoot.addEventListener("keydown", (event) => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (!step) return;
  event.preventDefault();
  panel?.move(step);
});

function openPanel(target, opener) {
  closePanel();
  const box = find("#panel");
  panel = new globalThis.ldmVideoPanel(target, {
    close() {
      closePanel();
      opener.focus();
    },
  });
  panelRoot.replaceChildren(panel.style, panel.element);
  opener.after(box);
  box.hidden = false;
  panel.focus();
}

function closePanel() {
  panel?.disconnect();
  panel = undefined;
  find("#panel").hidden = true;
}

async function showPage() {
  const tab = await currentTab();
  const site = siteOf(tab?.url);
  if (!site) return;
  find("#page").hidden = false;
  find("#links").addEventListener("click", async () => {
    await openLinks(tab);
    window.close();
  });

  find("#links").prepend(symbol("links"));
  const look = find("#look");
  look.prepend(symbol("video"));
  const videos = await findVideos(tab).catch(() => []);
  look.hidden = videos.length > 0;
  if (videos.length === 0) find("#page-title").textContent = "This page";
  look.addEventListener("click", () =>
    openPanel({ page: tab.url, title: tab.title, tabId: tab.id, frameId: 0 }, look));
  const rows = videos.map(({ page, title, src, frameId }) => {
    const label = create("span", { className: "name", dir: "auto", textContent: title });
    const button = create("button", { type: "button", className: "row", title }, symbol("video"), label);
    button.addEventListener("click", () => openPanel({ page, title, src, tabId: tab.id, frameId }, button));
    return button;
  });
  find("#videos").replaceChildren(...rows.map((button) => create("li", {}, button)));
  await bindSite(site);
}

// Settings

async function bindSettings() {
  const settings = await loadSettings();
  find("#magnets-row").hidden = !hasMagnetSwitch;
  const switches = {
    "#capture": "capture",
    "#alt-click": "altClick",
    "#video-button": "videoButton",
    "#magnets": "magnets",
  };
  for (const [selector, key] of Object.entries(switches)) {
    const input = find(selector);
    input.checked = settings[key];
    input.disabled = false;
    input.addEventListener("change", () => saveSettings({ [key]: input.checked }));
  }

  const size = find("#min-size");
  // Another size, from an earlier or later version, stays as it is.
  if (![...size.options].some(({ value }) => Number(value) === settings.minSize)) {
    size.add(new Option(`${settings.minSize / 1e6} MB`, settings.minSize));
  }
  size.value = settings.minSize;
  size.disabled = false;
  size.addEventListener("change", () => saveSettings({ minSize: Number(size.value) }));

  for (const [selector, key, read] of [["#kept-types", "keptTypes", readTypes], ["#kept-sites", "keptSites", readSites]]) {
    const input = find(selector);
    input.value = settings[key].join(", ");
    input.disabled = false;
    input.addEventListener("change", async () => {
      const values = read(input.value);
      input.value = values.join(", ");
      await saveSettings({ [key]: values });
    });
  }
  followCapture();
  find("#capture").addEventListener("change", followCapture);
}

function followCapture() {
  find("#with-capture").hidden = !find("#capture").checked;
}

async function bindSite(site) {
  const { hiddenSites } = await loadSettings();
  const [row, input, all] = ["#site-row", "#site-button", "#video-button"].map(find);
  find("#site").textContent = site;
  input.checked = !isListed(`https://${site}`, hiddenSites);
  input.disabled = false;
  input.addEventListener("change", async () => {
    const { hiddenSites } = await loadSettings();
    // Also those above it, or the button would stay away.
    const others = hiddenSites.filter((hidden) => !isListed(`https://${site}`, [hidden]));
    await saveSettings({ hiddenSites: input.checked ? others : [...others, site] });
  });
  const follow = () => (row.hidden = !all.checked);
  all.addEventListener("change", follow);
  follow();
}

// Start

async function showAccess() {
  find("#access").hidden = await hasWebsiteAccess();
}

find("#open").addEventListener("click", async ({ target }) => {
  target.disabled = true;
  status.classList.remove("problem");
  try {
    await callHost({ type: "open" });
    window.close();
  } catch (error) {
    showProblem(error);
    target.disabled = false;
  }
});

find("#allow").addEventListener("click", () => requestWebsiteAccess().finally(showAccess));

document.documentElement.dir = globalThis.ldmDirection;
showAccess();
await bindSettings();
showPage();
followDownloads();
