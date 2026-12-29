// All links, pictures and videos of a tab, or only the selected ones, to choose from.
import { showAccepted } from "./badge.js";
import { cookieRecordsFor, cookiesFor, referrerFor } from "./cookies.js";
import { callHost, callSlowHost, inRequests } from "./host.js";

const MOST_LINKS = 10_000;
/** Below the limit of the browsers for one message, which is counted in bytes. */
const MOST_CHARACTERS = 250_000;
const MOST_AT_ONCE = 100;
/** Thousands of rows would keep the browser busy for seconds after every letter of a search. */
const ROWS_AT_ONCE = 200;
const TOOLS_MS = 1_000;

/** What a page is made of, as opposed to what it offers. */
const OTHER = { id: "page", name: "Web pages" };
const TORRENTS = { id: "torrent", name: "Torrents" };
const VIDEO_PAGES = { id: "media", name: "Video pages" };
const FILES = { id: "file", name: "Other files" };
/** For what the address does not tell. */
const BY_ELEMENT = { picture: "picture", video: "video", audio: "music" };

const find = (selector) => document.querySelector(selector);
const [list, all, search, result, download] = ["#list", "#all", "#search", "#result", "#download"].map(find);

const query = new URL(location.href).searchParams;
const tabId = Number(query.get("tab"));
const selectedIn = query.has("selected") ? Number(query.get("selected")) : undefined;

/** `{url, page, name, label, kind, category, isChosen, row}` in the order of the page. */
let links = [];
/** Those that match, of which the list holds the first. */
let shown = [];
let names = new Map();
let category = "";
let tab;
/** The last one that was clicked, among `shown`. */
let last;

function create(name, properties = {}, ...children) {
  const element = Object.assign(document.createElement(name), properties);
  element.append(...children);
  return element;
}

function say(text, isProblem = false) {
  result.textContent = text;
  result.classList.toggle("problem", isProblem);
}

// Reading

async function collect() {
  tab = await chrome.tabs.get(tabId);
  const target = { tabId, ...(selectedIn === undefined ? { allFrames: true } : { frameIds: [selectedIn] }) };
  await chrome.scripting.executeScript({ target, files: ["page-links.js"] });
  const func = (onlySelection) => globalThis.ldmCollectLinks(onlySelection);
  const frames = await chrome.scripting.executeScript({ target, func, args: [selectedIn !== undefined] });
  // The page itself first, then what is embedded in it.
  const results = frames.sort((a, b) => a.frameId - b.frameId).flatMap(({ result }) => result ?? []);
  const found = new Map();
  for (const { address, links } of results) {
    for (const link of links) if (!found.has(link.url)) found.set(link.url, { ...link, page: address });
  }
  return { title: tab.title, text: results.map(({ text }) => text).join("\n"), address: results[0]?.address, found };
}

/** The engine knows the categories of the user and which sites have videos. */
async function classify(texts) {
  const kinds = new Map();
  let categories = [];
  for (const text of texts) {
    const answer = await callSlowHost({ type: "links", text });
    categories = answer.categories;
    for (const link of answer.links) kinds.set(link.url, link);
  }
  return { kinds, categories };
}

function* inParts(urls) {
  let part = "";
  for (const url of urls) {
    // The engine would take a pattern in brackets for many addresses.
    const line = `${escape(url)}\n`;
    if (part.length + line.length > MOST_CHARACTERS) {
      yield part;
      part = "";
    }
    part += line;
  }
  yield part;
}

function escape(url) {
  return url.replace(/[[\]{}]/g, encodeURIComponent);
}

function categoryOf(type, kind) {
  if (kind?.category) return kind.category;
  if (kind?.kind === "torrent") return TORRENTS.id;
  if (type in BY_ELEMENT) return BY_ELEMENT[type];
  if (kind?.kind === "media") return VIDEO_PAGES.id;
  return kind?.kind === "file" ? FILES.id : OTHER.id;
}

async function read() {
  const { title, text, address, found } = await collect();
  find("#folder").value = title ?? "";
  const { kinds, categories } = await classify(inParts(found.keys()));
  if (selectedIn !== undefined && text.trim()) {
    find("h1").textContent = document.title = "Selected links";
    const written = await classify([text]);
    for (const link of written.kinds.values()) {
      kinds.set(escape(link.url), link);
      if (!found.has(link.url)) found.set(link.url, { url: link.url, type: "link", label: "", page: address });
    }
  }
  links = [...found.values()].slice(0, MOST_LINKS).map(({ url, type, label, page }) => {
    const kind = kinds.get(escape(url)) ?? kinds.get(url);
    const isFile = kind?.kind === "file" || type !== "link";
    const name = (isFile && (kind?.filename || nameIn(url))) || label || nameIn(url) || withoutPassword(url);
    return {
      url,
      page,
      name,
      label: label === name ? "" : label,
      kind: type === "link" ? kind?.kind : "file",
      category: categoryOf(type, kind),
      isChosen: selectedIn !== undefined,
    };
  });
  show([...categories, VIDEO_PAGES, TORRENTS, FILES, OTHER]);
}

function nameIn(url) {
  const name = URL.canParse(url) ? new URL(url).pathname.split("/").pop() : "";
  try {
    return decodeURIComponent(name);
  } catch {
    return name;
  }
}

/** For the eyes only. */
function withoutPassword(address) {
  const url = URL.canParse(address) ? new URL(address) : undefined;
  return url?.password ? address.replace(/^([^:]+:\/\/[^:/@]*):[^/?#]*@/, "$1:•••@") : address;
}

// List

function show(categories) {
  find("#origin bdi").textContent = [tab.title, new URL(tab.url).hostname].filter(Boolean).join(" · ");
  names = new Map(categories.map(({ id, name }) => [id, name]));
  for (const link of links) if (!names.has(link.category)) link.category = OTHER.id;

  const count = (id) => links.filter((link) => !id || link.category === id).length;
  const present = [...names.keys()].filter((id) => count(id) > 0);
  const button = (id, name) => {
    const element = create("button", { type: "button", ariaPressed: "false" }, name, create("small", { textContent: count(id) }));
    element.dataset.category = id;
    element.addEventListener("click", () => {
      category = id;
      filter();
    });
    return element;
  };
  find("#categories").replaceChildren(button("", "All"), ...present.map((id) => button(id, names.get(id))));
  find("#filters").hidden = links.length === 0;
  // Most links of a page lead to other pages, which hardly anybody wants to save.
  if (present.length > 1 && present.includes(OTHER.id) && selectedIn === undefined) {
    const files = present.filter((id) => id !== OTHER.id);
    if (files.length === 1) [category] = files;
  }
  filter();
}

function rowOf(link) {
  if (link.row) return link.row;
  const input = create("input", { type: "checkbox" });
  const title = create("span", { className: "name", dir: "auto" }, link.name);
  if (link.label) title.append(create("small", { textContent: link.label }));
  const shownUrl = withoutPassword(link.url);
  const address = create("span", { className: "address", dir: "ltr", textContent: shownUrl, title: shownUrl });
  const kind = create("span", { className: "kind", textContent: names.get(link.category) });
  link.row = create("li", {}, create("label", {}, input, create("span", {}, title, address), kind));
  return link.row;
}

const inputOf = ({ row }) => row.querySelector("input");

function addRows() {
  const next = shown.slice(list.children.length, list.children.length + ROWS_AT_ONCE);
  list.append(...next.map(rowOf));
  for (const link of next) inputOf(link).checked = link.isChosen;
}

new IntersectionObserver(([{ isIntersecting }]) => isIntersecting && addRows(), { rootMargin: "1000px" })
  .observe(find("#end"));

function filter() {
  const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
  shown = links.filter((link) => {
    const text = `${link.name} ${link.label} ${link.url}`.toLowerCase();
    return (!category || link.category === category) && words.every((word) => text.includes(word));
  });
  list.replaceChildren();
  addRows();
  for (const button of find("#categories").children) {
    button.ariaPressed = String(button.dataset.category === category);
  }
  const empty = find("#empty");
  empty.hidden = shown.length > 0;
  empty.textContent = links.length === 0 ? "There are no links here." : "No link matches.";
  last = undefined;
  count();
}

function count() {
  const chosen = links.filter(({ isChosen }) => isChosen);
  const chosenHere = shown.filter(({ isChosen }) => isChosen).length;
  all.checked = shown.length > 0 && chosenHere === shown.length;
  all.indeterminate = chosenHere > 0 && !all.checked;
  find("#all-row").hidden = shown.length === 0;
  const elsewhere = chosen.length - chosenHere;
  find("#all-text").textContent =
    `${chosenHere} of ${shown.length} chosen${elsewhere > 0 ? `, ${elsewhere} more that are not shown` : ""}`;
  download.disabled = chosen.length === 0;
  download.textContent = chosen.length > 0 ? `Download ${chosen.length}` : "Download";
  find("#quality-row").hidden = !chosen.some(({ kind }) => kind === "media");
}

function choose(some, isChosen) {
  for (const link of some) {
    link.isChosen = isChosen;
    if (link.row) inputOf(link).checked = isChosen;
  }
}

all.addEventListener("change", () => {
  choose(shown, all.checked);
  count();
});

search.addEventListener("input", filter);

// With Shift, everything from the last one to this one gets the same.
list.addEventListener("click", (event) => {
  if (!(event.target instanceof HTMLInputElement)) return;
  const at = [...list.children].indexOf(event.target.closest("li"));
  const from = event.shiftKey && last !== undefined ? last : at;
  choose(shown.slice(Math.min(from, at), Math.max(from, at) + 1), event.target.checked);
  last = at;
  count();
});

// Downloading

find("#form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const chosen = links.filter(({ isChosen }) => isChosen);
  download.disabled = true;
  try {
    if (chosen.some(({ kind }) => kind === "media") && !(await hasTools())) return;
    await addAll(chosen);
  } catch (error) {
    say(error.message, true);
  } finally {
    count();
  }
});

async function addAll(chosen) {
  const counts = { added: 0, known: 0, failed: 0 };
  const [format, height] = find("#quality").value.split("-");
  const folder = find("#folder").value.trim();
  let problem;
  for (let start = 0; start < chosen.length; start += MOST_AT_ONCE) {
    if (chosen.length > MOST_AT_ONCE) say(`Adding, ${start} of ${chosen.length}…`);
    const part = chosen.slice(start, start + MOST_AT_ONCE);
    let done = 0;
    for (const links of inRequests(await Promise.all(part.map(describe)))) {
      const answer = await callSlowHost({
        type: "add-links",
        links,
        folder,
        userAgent: navigator.userAgent,
        format,
        height: height && Number(height),
      });
      for (const name of Object.keys(counts)) counts[name] += answer[name];
      problem ??= answer.error;
      choose(part.slice(done, (done += links.length)), false);
    }
  }
  if (counts.added > 0) showAccepted();
  say(summary(counts, problem), counts.failed > 0);
  find("#open").hidden = false;
}

async function describe({ url, kind, page }) {
  if (!/^https?:/.test(url)) return { url };
  const context = { storeId: tab.cookieStoreId, from: page };
  const link = { url, referrer: referrerFor(page, url) };
  if (kind === "media") return { ...link, video: await cookieRecordsFor(url, context) };
  return { ...link, cookies: await cookiesFor(url, context) };
}

function summary({ added, known, failed }, problem) {
  const parts = [
    `${added} added`,
    known > 0 && `${known} in the list already`,
    failed > 0 && `${failed} could not be added${problem ? `: ${problem}` : ""}`,
  ];
  return `${parts.filter(Boolean).join(", ")}.`;
}

/** Asks if they are missing. "Get them" goes on by itself. */
async function hasTools() {
  const { tools } = await callHost({ type: "tools" });
  if (tools.isReady) return true;
  if (!tools.isSupported) throw new Error("Videos of web pages cannot be fetched on this device.");
  const names = new Intl.ListFormat("en").format(tools.missing.length > 0 ? tools.missing : ["yt-dlp", "FFmpeg"]);
  const isOne = tools.missing.length === 1;
  const origin = isOne ? "It is free and comes from its project" : "Both are free and come from their projects";
  const size = tools.size > 0 ? ` (${Math.round(tools.size / 1e6)}\u00a0MB)` : "";
  find("#tools p").textContent = `Videos need ${names}. ${origin} on GitHub${size}.`;
  find("#tools").hidden = false;
  find("#get-tools").focus();
  return false;
}

find("#get-tools").addEventListener("click", async ({ target }) => {
  const progress = find("#tools progress");
  target.hidden = true;
  progress.hidden = false;
  try {
    let answer = await callHost({ type: "install-tools" });
    while (!answer.tools.isReady) {
      if (answer.tools.progress === null) throw new Error(answer.error ?? "The programs could not be fetched.");
      progress.value = answer.tools.progress;
      await new Promise((resolve) => setTimeout(resolve, TOOLS_MS));
      answer = await callHost({ type: "tools" });
    }
    find("#tools").hidden = true;
    find("#form").requestSubmit();
  } catch (error) {
    say(error.message, true);
  } finally {
    target.hidden = false;
    progress.hidden = true;
  }
});

find("#open").addEventListener("click", () => callHost({ type: "open" }).catch((error) => say(error.message, true)));

document.documentElement.dir = globalThis.ldmDirection;
count();
try {
  await read();
} catch (error) {
  const isGone = /No tab with id|Invalid tab ID|Cannot access|Missing host permission/i.test(error.message);
  say(isGone ? "The page is no longer open, or the browser protects it." : error.message, true);
}
