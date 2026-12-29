import { showAccepted } from "./badge.js";
import { cookiesFor, referrerFor } from "./cookies.js";
import { addDownload, callHost } from "./host.js";
import { addMagnet } from "./magnets.js";
import { siteOf } from "./settings.js";
import { askInPage } from "./videos.js";

const WEB = ["http://*/*", "https://*/*"];
const WITH_NAME = "with Libre Download Manager";

/** Browsers put several entries that apply together into a menu with the name of the extension. */
const ENTRIES = [
  { id: "link", title: "Download link", contexts: ["link"], targetUrlPatterns: WEB },
  { id: "link-video", title: "Download video behind this link", contexts: ["link"], targetUrlPatterns: WEB },
  { id: "magnet", title: `Download torrent ${WITH_NAME}`, contexts: ["link"], targetUrlPatterns: ["magnet:*"] },
  { id: "image", title: `Download image ${WITH_NAME}`, contexts: ["image"], targetUrlPatterns: WEB },
  // Without a pattern, because the address of most players only works in their page.
  { id: "video", title: `Download video ${WITH_NAME}`, contexts: ["video"], documentUrlPatterns: WEB },
  { id: "audio", title: `Download sound ${WITH_NAME}`, contexts: ["audio"] },
  { id: "selection", title: `Download selected links ${WITH_NAME}`, contexts: ["selection"], documentUrlPatterns: WEB },
  { id: "page-video", title: "Download video on this page", contexts: ["page"], documentUrlPatterns: WEB },
  { id: "page-links", title: "Download links on this page…", contexts: ["page"], documentUrlPatterns: WEB },
];

const ACTIONS = {
  link: (info, tab) => addFile(info.linkUrl, info, tab),
  magnet: ({ linkUrl }) => addMagnet(linkUrl),
  image: (info, tab) => addFile(info.srcUrl, info, tab, true),
  audio: (info, tab) =>
    siteOf(info.srcUrl) ? addFile(info.srcUrl, info, tab, true) : askInPage(tab, 0, { page: tab.url, title: tab.title }),
  "link-video": ({ linkUrl, linkText, selectionText }, tab) =>
    askInPage(tab, 0, { page: linkUrl, title: linkText || selectionText || linkUrl, isLink: true }),
  video: (info, tab) => {
    const src = siteOf(info.srcUrl) && info.srcUrl;
    const source = { page: pageOf(info), title: tab.title, src };
    return askInPage(tab, info.frameId ?? 0, source, info.srcUrl);
  },
  "page-video": (_, tab) => askInPage(tab, 0, { page: tab.url, title: tab.title }),
  "page-links": (_, tab) => openLinks(tab),
  selection: addSelection,
};

export function serveMenus() {
  chrome.runtime.onInstalled.addListener(async () => {
    await chrome.contextMenus.removeAll();
    for (const entry of ENTRIES) chrome.contextMenus.create(entry);
  });
  chrome.contextMenus.onClicked.addListener(async (info, tab) => {
    try {
      await ACTIONS[info.menuItemId](info, tab);
    } catch (error) {
      chrome.notifications.create({
        type: "basic",
        iconUrl: "icons/icon-128.png",
        title: "Download not started",
        message: `${error.message}\n${info.linkUrl ?? info.srcUrl ?? info.pageUrl}`,
      });
    }
  });
}

function pageOf({ frameUrl, pageUrl }) {
  return siteOf(frameUrl) ? frameUrl : pageUrl;
}

async function addFile(url, info, tab, isPart = false) {
  const page = info.frameUrl || info.pageUrl;
  const context = { storeId: tab?.cookieStoreId, embeddedIn: isPart ? info.pageUrl : undefined, from: page };
  // An FTP server has no use for any of this.
  const request = siteOf(url) && {
    cookies: await cookiesFor(url, context),
    referrer: referrerFor(page, url),
    userAgent: navigator.userAgent,
  };
  await addDownload({ url, ...request });
  showAccepted();
}

async function addSelection(info, tab) {
  const frameId = info.frameId ?? 0;
  const { links, text } = await collectLinks(tab.id, frameId, true);
  const { links: written } = await callHost({ type: "links", text });
  const urls = new Set([...links.map(({ url }) => url), ...written.map(({ url }) => url)]);
  if (urls.size === 0) throw new Error("There is no link in the selected text.");
  if (urls.size > 1) return openLinks(tab, frameId);
  const [url] = urls;
  if (/^magnet:/i.test(url)) return addMagnet(url);
  if (written.some(({ kind }) => kind === "media")) {
    return askInPage(tab, 0, { page: url, title: links[0]?.label || url, isLink: true });
  }
  return addFile(url, info, tab);
}

async function collectLinks(tabId, frameId, onlySelection) {
  const target = { tabId, frameIds: [frameId] };
  await chrome.scripting.executeScript({ target, files: ["page-links.js"] });
  const func = (onlySelection) => globalThis.ldmCollectLinks(onlySelection);
  const [{ result }] = await chrome.scripting.executeScript({ target, func, args: [onlySelection] });
  return result;
}

/** `selectedIn` is the frame in which something is selected, if only that matters. */
export function openLinks(tab, selectedIn) {
  const query = new URLSearchParams({ tab: tab.id, ...(selectedIn !== undefined && { selected: selectedIn }) });
  return chrome.tabs.create({ url: `links.html?${query}`, index: tab.index + 1, openerTabId: tab.id });
}
