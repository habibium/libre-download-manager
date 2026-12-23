import { showAccepted, showState } from "./badge.js";
import { captureInChromium } from "./chromium.js";
import { cookiesFor } from "./cookies.js";
import { captureInFirefox } from "./firefox.js";
import { addDownload } from "./host.js";
import { addMagnet, followMagnetLinks, hasSwitch } from "./magnets.js";

const MENU_KINDS = ["link", "image", "video", "audio"];
const WEB = ["http://*/*", "https://*/*"];
const LINKS = [...WEB, "magnet:*"];

if (chrome.downloads.onDeterminingFilename) captureInChromium();
else captureInFirefox();
followMagnetLinks();

chrome.runtime.onInstalled.addListener(async () => {
  await chrome.contextMenus.removeAll();
  for (const kind of MENU_KINDS) {
    chrome.contextMenus.create({
      id: kind,
      title: `Download ${kind} with Libre Download Manager`,
      contexts: [kind],
      targetUrlPatterns: kind === "link" ? LINKS : WEB,
    });
  }
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const isLink = info.menuItemId === "link";
  const url = isLink ? info.linkUrl : info.srcUrl;
  try {
    if (/^magnet:/i.test(url)) return await addMagnet(url);
    await addDownload({
      url,
      cookies: await cookiesFor(url, {
        storeId: tab?.cookieStoreId,
        embeddedIn: isLink ? undefined : info.pageUrl,
        from: info.frameUrl || info.pageUrl,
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

chrome.storage.onChanged.addListener(showState);
chrome.permissions.onAdded.addListener(showState);
chrome.permissions.onRemoved.addListener(showState);
chrome.runtime.onStartup.addListener(showState);
showState();
