// What the panel for a video asks for. The panel sits in a page and is told no more than it shows; what it
// says about itself is checked, because a page could have taken over its own process.
import { showAccepted } from "./badge.js";
import { cookieRecordsFor, cookiesFor, referrerFor } from "./cookies.js";
import { addDownload, callHost, callSlowHost, HostError, inRequests } from "./host.js";
import { isListed, loadSettings, saveSettings, siteOf } from "./settings.js";
import { streamsOf } from "./streams.js";

const SCRIPTS = ["direction.js", "video-source.js", "video-panel.js", "video-overlay.js"];
const FOUND_MS = 5 * 60_000;
const MOST_FOUND = 20;
const MOST_STREAMS = 3;
const TOOLS_MS = 1_000;
/** The host has a minute for each request. */
const MOST_ENTRIES = 100;

/** What was looked up lately, so that opening the panel again shows it at once. */
const found = new Map();

/** Of what the background has chosen for a panel, which only gets a key. */
const MOST_ASKED = 10;

export function serveVideos() {
  chrome.runtime.onConnect.addListener((port) => {
    if (port.name === "video") new Talk(port);
  });
  chrome.storage.local.onChanged.addListener(({ videoButton, hiddenSites }) => {
    if (videoButton || hiddenSites) tellPages();
  });
}

/** Pages that are open have the script already, whatever the browser does with new ones. */
async function tellPages() {
  for (const tab of await chrome.tabs.query({ url: ["http://*/*", "https://*/*"] })) {
    const message = { type: "video-button", isOn: await wantsButton(tab) };
    chrome.tabs.sendMessage(tab.id, message).catch(() => {});
  }
}

async function wantsButton(tab) {
  const { videoButton, hiddenSites } = await loadSettings();
  return videoButton && !isListed(tab.url, hiddenSites);
}

/** The panel's scripts come only once somebody points at a video. False where the user wants no button. */
export async function prepareButton({ tab, frameId }) {
  if (!tab || !(await wantsButton(tab))) return false;
  await loadPanel(tab.id, frameId);
  return true;
}

function loadPanel(tabId, frameId) {
  return chrome.scripting.executeScript({ target: { tabId, frameIds: [frameId] }, files: SCRIPTS });
}

/**
 * Asks in the page what to download, or in the app where no extension may show anything. `source` is
 * `{page, title?, src?, isLink?}`, and `videoSrc` names a video of the page that is meant instead.
 */
export async function askInPage(tab, frameId, source, videoSrc) {
  const key = await remember({ ...source, ...placeOf(tab, frameId) });
  try {
    await loadPanel(tab.id, frameId);
    const message = { type: "ask", key, title: source.title, videoSrc };
    await chrome.tabs.sendMessage(tab.id, message, { frameId });
  } catch {
    await callHost({ type: "open", url: source.page });
  }
}

/** Not in a variable, because the browser may stop this script while the panel waits for its user. */
async function remember(target) {
  const { asked } = await chrome.storage.session.get({ asked: [] });
  const key = crypto.randomUUID();
  await chrome.storage.session.set({ asked: [...asked, { key, target }].slice(-MOST_ASKED) });
  return key;
}

class Talk {
  #port;
  #targeting;
  #target;
  #isOpen = true;
  #finding;
  #choice;
  #search = new AbortController();

  constructor(port) {
    this.#port = port;
    port.onMessage.addListener((message) => this.#hear(message));
    port.onDisconnect.addListener(() => {
      this.#isOpen = false;
      if (!this.#choice) this.#search.abort();
    });
  }

  #say(message) {
    if (this.#isOpen) this.#port.postMessage(message);
  }

  async #hear(message) {
    try {
      this.#target = await (this.#targeting ??= targetOf(message, this.#port.sender));
      switch (message.type) {
        case "look":
          return this.#look();
        case "choose":
          return await this.#choose(message);
        case "get-tools":
          return await this.#getTools();
        case "hide":
          return await this.#hide(message.everywhere === true);
        case "open-app":
          return await callHost({ type: "open", ...(message.withVideo && { url: this.#target.page }) });
      }
    } catch (error) {
      await this.#explain(error);
    }
  }

  #look() {
    const finding = find(this.#target, this.#search.signal);
    this.#finding = finding;
    finding.then(
      (result) => this.#choice || this.#say({ type: "found", ...forPanel(result) }),
      (error) => this.#choice || this.#explain(error),
    );
  }

  async #choose({ format, height, again, wholeFile, count }) {
    this.#choice = {
      format: ["audio", "mp3"].includes(format) ? format : "best",
      height: Number.isInteger(height) ? height : undefined,
      again: again === true,
      wholeFile: wholeFile === true,
    };
    if (!this.#choice.wholeFile && !this.#finding) this.#look();
    try {
      const result = this.#choice.wholeFile ? { file: this.#target.src } : await this.#finding;
      if (result.file && this.#choice.format !== "best") {
        this.#choice = undefined;
        this.#say({ type: "found", ...forPanel(result), isOnlyWhole: true });
        return;
      }
      // Whoever was faster than the search has only seen a single video.
      const several = result.video?.entries.length ?? 0;
      if (several > 0 && !(count > 0)) {
        this.#choice = undefined;
        if (this.#isOpen) this.#say({ type: "found", ...forPanel(result), isNews: true });
        else notify(`This is a list with ${several === 1 ? "1 video" : `${several} videos`}. Open it again to choose.`, this.#target);
        return;
      }
      const counts = await add(result, this.#choice, this.#target);
      showAccepted();
      this.#say({ type: "added", ...counts });
    } catch (error) {
      await this.#explain(error);
    }
  }

  async #explain(error) {
    if (error.name === "AbortError") return;
    if (!this.#isOpen) {
      if (this.#choice) notify(error.message, this.#target);
      return;
    }
    const hasFile = Boolean(this.#target?.src);
    if (error.code === "needs-tools") {
      const { tools } = await callHost({ type: "tools" });
      this.#say({ type: "needs-tools", hasFile, ...tools });
      return;
    }
    this.#say({ type: "problem", message: error.message, code: error.code, hasFile });
    // "Try again" starts from here.
    if (error.code !== "known") this.#finding = undefined;
    this.#choice = undefined;
  }

  /** Goes on with what was asked for once they are there. */
  async #getTools() {
    let answer = await callHost({ type: "install-tools" });
    while (!answer.tools.isReady) {
      if (answer.tools.progress === null) {
        throw new HostError(answer.error ?? "The programs for videos could not be fetched.", "tools");
      }
      this.#say({ type: "getting-tools", progress: answer.tools.progress });
      if (!this.#isOpen && !this.#choice) return;
      await new Promise((resolve) => setTimeout(resolve, TOOLS_MS));
      answer = await callHost({ type: "tools" });
    }
    this.#say({ type: "has-tools" });
    this.#look();
    if (this.#choice) await this.#choose(this.#choice);
  }

  async #hide(everywhere) {
    const site = siteOf(this.#target.around);
    const { hiddenSites } = await loadSettings();
    if (everywhere) await saveSettings({ videoButton: false });
    else if (site && !hiddenSites.includes(site)) await saveSettings({ hiddenSites: [...hiddenSites, site] });
    this.#say({ type: "hidden", site: everywhere ? undefined : site });
  }
}

/**
 * A page can only be asked about itself: a panel in one frame gets nothing from another site, and no
 * address goes to the engine that the browser does not confirm.
 */
async function targetOf(message, sender) {
  if (sender.id !== chrome.runtime.id) throw new Error("not from this extension");
  if (message.key) {
    const { asked } = await chrome.storage.session.get({ asked: [] });
    const target = asked.find(({ key }) => key === message.key)?.target;
    if (target && target.tabId === sender.tab?.id) return target;
    throw new HostError("This has expired. Open it again.");
  }
  const { page, src, title } = message;
  const about = { title: String(title ?? "").slice(0, 300), src: /^https?:/.test(src) ? src : undefined };
  const isPopup = sender.url?.startsWith(chrome.runtime.getURL("popup.html"));
  const { tab, frameId } = isPopup ? { tab: await chrome.tabs.get(message.tabId), frameId: message.frameId } : sender;
  const addresses = isPopup ? await addressesOf(tab.id, frameId) : [sender.url, sender.origin];
  // A frame may be written by its page, or have no origin at all.
  const own = [...addresses, tab.url].find((address) => siteOf(address));
  const isOwn = URL.canParse(page) && new URL(page).origin === new URL(own).origin;
  return { ...about, page: isOwn ? page : own, ...placeOf(tab, frameId) };
}

/** What a content script would have as its sender. */
async function addressesOf(tabId, frameId) {
  const func = () => [location.href, origin];
  const frames = await chrome.scripting.executeScript({ target: { tabId, frameIds: [frameId] }, func }).catch(() => []);
  return frames[0]?.result ?? [];
}

function placeOf(tab, frameId) {
  return { tabId: tab.id, frameId, storeId: tab.cookieStoreId, around: tab.url };
}

/**
 * What can be fetched: `{video, url}` for a page or stream that yt-dlp understands, or else `{file}` for the
 * address that the page plays.
 */
async function find(target, signal) {
  const key = JSON.stringify([target.page, target.src, target.tabId, target.storeId]);
  const known = found.get(key);
  if (known && Date.now() - known.time < FOUND_MS) return known.result;

  const result = await findNow(target, signal);
  // What a player loads may be something else by now.
  if (!result.video || result.isStream) return result;
  found.set(key, { result, time: Date.now() });
  for (const [old, { time }] of found) {
    if (found.size > MOST_FOUND || Date.now() - time > FOUND_MS) found.delete(old);
  }
  return result;
}

async function findNow(target, signal) {
  let problem;
  try {
    const video = await inspect(target.page, target, signal);
    return { video, url: video.url || target.page };
  } catch (error) {
    if (signal.aborted || ["needs-tools", "unreachable"].includes(error.code)) throw error;
    problem = error;
  }
  // Those of the tab have nothing to do with a link.
  const streams = target.isLink ? [] : await streamsOf(target.tabId, target.frameId);
  for (const url of streams.slice(0, MOST_STREAMS)) {
    try {
      const video = await inspect(url, target, signal);
      return { video: { ...video, title: target.title || video.title }, url, isStream: true };
    } catch (error) {
      if (signal.aborted) throw error;
    }
  }
  if (target.src) return { file: target.src };
  throw problem;
}

async function inspect(url, target, signal) {
  const cookies = await cookieRecordsFor(url, url === target.page ? asPage(target) : asPart(target));
  return (await callSlowHost({ type: "inspect", url, cookies }, signal)).video;
}

/** For the cookies: a link is asked for as if it was clicked, a frame as part of the page around it. */
function asPage({ storeId, frameId, around, page, isLink }) {
  return { storeId, embeddedIn: frameId === 0 || isLink ? undefined : around, from: isLink ? around : page };
}

function asPart({ storeId, around, page }) {
  return { storeId, embeddedIn: around, from: page };
}

async function add({ video, url, file, isStream }, { format, height, again }, target) {
  if (file) {
    await addDownload({
      url: file,
      cookies: await cookiesFor(file, asPart(target)),
      referrer: referrerFor(target.page, file),
      userAgent: navigator.userAgent,
    });
    return { added: 1 };
  }
  if (video.entries.length > 0) return addEntries(video, { format, height }, target);
  await callHost({
    type: "add-video",
    url,
    format,
    height,
    again,
    cookies: await cookieRecordsFor(url, isStream ? asPart(target) : asPage(target)),
    referrer: referrerFor(target.isLink ? target.around : target.page, url),
    ...(isStream && { filename: target.title }),
  });
  return { added: 1 };
}

async function addEntries({ entries, title }, choice, target) {
  const counts = { added: 0, known: 0, failed: 0 };
  for (let start = 0; start < entries.length; start += MOST_ENTRIES) {
    const part = entries.slice(start, start + MOST_ENTRIES);
    // All of one site, as a rule.
    const cookies = await cookieRecordsFor(part[0].url, asPage(target));
    const links = part.map(({ url }) => ({
      url,
      referrer: referrerFor(target.page, url),
      video: siteOf(url) === siteOf(part[0].url) ? cookies : [],
    }));
    for (const some of inRequests(links)) {
      const answer = await callSlowHost({ type: "add-links", links: some, folder: title, ...choice });
      for (const count of Object.keys(counts)) counts[count] += answer[count];
      if (answer.failed > 0 && counts.added === 0) throw new HostError(answer.error, answer.code);
    }
  }
  return counts;
}

/** Without addresses, which are none of the page's business. */
function forPanel({ video, file }) {
  if (file) return { file: nameOf(file) };
  const { title, author, site, duration, isLive, qualities, audioSize, entries } = video;
  return { video: { title, author, site, duration, isLive, qualities, audioSize, count: entries.length } };
}

function nameOf(url) {
  const name = new URL(url).pathname.split("/").pop();
  try {
    return decodeURIComponent(name) || "video";
  } catch {
    return name;
  }
}

function notify(message, target) {
  chrome.notifications.create({
    type: "basic",
    iconUrl: "icons/icon-128.png",
    title: "Video not downloaded",
    message: `${message}\n${target.title || target.page}`,
  });
}
