import { showAccepted } from "./badge.js";
import { cookiesFor } from "./cookies.js";
import { isReleaseFile } from "./github.js";
import { addDownload, discardDownload } from "./host.js";
import { wasKept } from "./kept-clicks.js";
import { wantsCapture } from "./settings.js";

const REQUEST_MEMORY_MS = 60_000;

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

export function captureInChromium() {
  chrome.webRequest.onResponseStarted.addListener(
    ({ url, method, type, tabId, initiator }) => {
      const now = Date.now();
      for (const [key, { time }] of responses) {
        if (now - time < REQUEST_MEMORY_MS) break;
        responses.delete(key);
      }
      // Deleting first keeps the map ordered by age.
      responses.delete(url);
      responses.set(url, { method, type, tabId, initiator, time: now });
    },
    { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame", "other"] },
  );

  // Runs before the "Save as" dialog and holds the download back until `suggest` is called.
  chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
    const response = repeatableResponse(item);
    if (!response) return false;
    takeOver(item, response).finally(() => suggest());
    return true;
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
    const size = item.totalBytes > 0 ? item.totalBytes : undefined;
    const filename = item.filename.split(/[\\/]/).pop();
    if (wasKept([withoutFragment(item.url), withoutFragment(finalUrl(item))])) return;
    const addresses = [item.url, finalUrl(item), response.initiator, item.referrer];
    if (!(await wantsCapture({ size, filename, addresses }))) return;

    const url = isReleaseFile(item.url) ? item.url : finalUrl(item);
    // The engine rejects a wrong length, or a web page in place of a file whose name says
    // otherwise. With neither to go by it could end up with, say, the login page.
    if (size === undefined && !/\.\w+$/.test(filename)) return;

    const added = await addDownload({
      url,
      filename,
      cookies: await cookiesFor(url, {
        embeddedIn: response.type === "sub_frame" ? await tabUrl(response.tabId) : undefined,
        // "null" for sandboxed pages.
        from: /^https?:/.test(response.initiator ?? "") ? response.initiator : undefined,
      }),
      referrer: item.referrer,
      userAgent: navigator.userAgent,
      expectedSize: size,
    });
    await giveUpBrowserCopy(item.id, added);
  } catch (error) {
    console.info("Left to the browser:", error.message);
  }
}

async function giveUpBrowserCopy(browserId, added) {
  const [current] = await chrome.downloads.search({ id: browserId });
  let keepBrowserCopy = current?.state === "complete" || current?.error === "USER_CANCELED";
  if (current && !keepBrowserCopy) {
    // It may have finished just now.
    await chrome.downloads.cancel(browserId).catch(() => (keepBrowserCopy = true));
  }
  if (keepBrowserCopy) {
    await discardDownload(added);
    return;
  }
  await chrome.downloads.erase({ id: browserId });
  showAccepted();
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
