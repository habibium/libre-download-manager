import { addDownload, discardDownload } from "./host.js";
import { SMALL_FILE_BYTES, loadSettings } from "./settings.js";

const REQUEST_MEMORY_MS = 60_000;
const ACCEPTED_BADGE_MS = 2_500;
const MENU_KINDS = ["link", "image", "video", "audio"];

// The browser installs these instead of saving them.
const INSTALLABLE_TYPES = ["application/x-chrome-extension", "application/x-xpinstall"];

// Flagged by Safe Browsing: the browser shows its warning and lets the user decide.
const HARMLESS = ["safe", "accepted", "file"];

/**
 * Latest response per URL. The engine can only repeat a plain GET, and `downloads` tells neither
 * the method nor whether a page's service worker made the file up. So only a download that was
 * seen here as a GET is taken over; without a record, the browser keeps it. Memory is enough: a
 * download starts right after its response, whose event wakes this worker if it was asleep.
 */
const responses = new Map();

chrome.webRequest.onResponseStarted.addListener(
  ({ url, method, type, tabId }) => {
    const now = Date.now();
    for (const [key, { time }] of responses) {
      if (now - time < REQUEST_MEMORY_MS) break;
      responses.delete(key);
    }
    // Deleting first keeps the map ordered by age.
    responses.delete(url);
    responses.set(url, { method, type, tabId, time: now });
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame", "other"] },
);

if (chrome.downloads.onDeterminingFilename) {
  // Runs before the "Save as" dialog and holds the download back until `suggest` is called.
  chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
    const response = repeatableResponse(item);
    if (!response) return false;
    takeOver(item, response).finally(() => suggest());
    return true;
  });
} else {
  // Firefox. Not paused meanwhile: Firefox cannot resume a download that has no data yet.
  chrome.downloads.onCreated.addListener((item) => {
    const response = repeatableResponse(item);
    if (response) takeOver(item, response);
  });
}

function repeatableResponse(item) {
  const response = responses.get(withoutFragment(finalUrl(item)));
  const eligible =
    response?.method === "GET" &&
    item.state === "in_progress" &&
    !item.incognito &&
    !item.byExtensionId &&
    HARMLESS.includes(item.danger) &&
    !INSTALLABLE_TYPES.includes(item.mime);
  return eligible ? response : undefined;
}

/** Never rejects. Whatever goes wrong, the browser's own download goes on. */
async function takeOver(item, response) {
  try {
    const { capture, skipSmall } = await loadSettings();
    const size = item.totalBytes > 0 ? item.totalBytes : undefined;
    if (!capture || (skipSmall && size < SMALL_FILE_BYTES)) return;

    const url = finalUrl(item);
    const filename = item.filename.split(/[\\/]/).pop();
    // The engine rejects a wrong length, or a web page in place of a file whose name says
    // otherwise. With neither to go by it could end up with, say, the login page.
    if (size === undefined && !/\.\w+$/.test(filename)) return;

    const id = await addDownload({
      url,
      filename,
      cookies: await cookiesFor(url, {
        storeId: item.cookieStoreId,
        embeddedIn: response.type === "sub_frame" ? await tabUrl(response.tabId) : undefined,
      }),
      referrer: item.referrer,
      userAgent: navigator.userAgent,
      expectedSize: size,
    });
    await giveUpBrowserCopy(item.id, id);
  } catch (error) {
    console.info("Left to the browser:", error.message);
  }
}

async function giveUpBrowserCopy(browserId, engineId) {
  const [current] = await chrome.downloads.search({ id: browserId });
  let keepBrowserCopy = current?.state === "complete" || current?.error === "USER_CANCELED";
  if (current && !keepBrowserCopy) {
    // Firefox refuses when the download has just finished.
    await chrome.downloads.cancel(browserId).catch(() => (keepBrowserCopy = true));
  }
  if (keepBrowserCopy) {
    await discardDownload(engineId);
    return;
  }
  await chrome.downloads.erase({ id: browserId });
  showAccepted();
}

chrome.runtime.onInstalled.addListener(async () => {
  await chrome.contextMenus.removeAll();
  for (const kind of MENU_KINDS) {
    chrome.contextMenus.create({
      id: kind,
      title: `Download ${kind} with Libre Download Manager`,
      contexts: [kind],
      targetUrlPatterns: ["http://*/*", "https://*/*"],
    });
  }
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const isLink = info.menuItemId === "link";
  const url = isLink ? info.linkUrl : info.srcUrl;
  try {
    await addDownload({
      url,
      cookies: await cookiesFor(url, {
        storeId: tab?.cookieStoreId,
        embeddedIn: isLink ? undefined : info.pageUrl,
      }),
      referrer: referrerFor(info.frameUrl || info.pageUrl, url),
      userAgent: navigator.userAgent,
    });
    showAccepted();
  } catch (error) {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "icons/icon-128.png",
      title: "Download not started",
      message: `${error.message}\n${url}`,
    });
  }
});

/** The `Cookie` header the browser would send, including httpOnly and partitioned cookies. */
async function cookiesFor(url, { storeId, embeddedIn }) {
  const topLevel = [url, embeddedIn].filter(Boolean).map((page) => new URL(page));
  // An empty key asks for the cookies of all partitions, of which only this page's belong here.
  const cookies = await chrome.cookies.getAll({ url, partitionKey: {}, ...(storeId && { storeId }) });
  return cookies
    .filter(({ partitionKey }) => {
      if (!partitionKey?.topLevelSite) return true;
      const site = new URL(partitionKey.topLevelSite);
      return topLevel.some(
        ({ protocol, hostname }) =>
          protocol === site.protocol && `.${hostname}`.endsWith(`.${site.hostname}`),
      );
    })
    .map(({ name, value }) => (name ? `${name}=${value}` : value))
    .join("; ");
}

/** Follows the browsers' default policy, strict-origin-when-cross-origin. */
function referrerFor(page, target) {
  if (!/^https?:/.test(page ?? "")) return undefined;
  const from = new URL(page);
  const to = new URL(target);
  if (from.origin === to.origin) {
    return from.origin + from.pathname + from.search;
  }
  return from.protocol === "https:" && to.protocol === "http:" ? undefined : `${from.origin}/`;
}

async function tabUrl(tabId) {
  return tabId >= 0 ? (await chrome.tabs.get(tabId)).url : undefined;
}

function finalUrl(item) {
  return item.finalUrl || item.url;
}

function withoutFragment(url) {
  return url.split("#", 1)[0];
}

async function showState() {
  const { capture } = await loadSettings();
  await chrome.action.setBadgeBackgroundColor({ color: "#5e5c64" });
  await chrome.action.setBadgeText({ text: capture ? "" : "off" });
}

async function showAccepted() {
  await chrome.action.setBadgeBackgroundColor({ color: "#2b7038" });
  await chrome.action.setBadgeText({ text: "↓" });
  setTimeout(showState, ACCEPTED_BADGE_MS);
}

chrome.storage.onChanged.addListener(showState);
chrome.runtime.onStartup.addListener(showState);
showState();
