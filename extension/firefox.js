import { showAccepted } from "./badge.js";
import { isReleaseFile } from "./github.js";
import { addDownload } from "./host.js";
import { wasKept } from "./kept-clicks.js";
import { wantsCapture } from "./settings.js";

const NAVIGATIONS = { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] };

const SHOWN_BY_FIREFOX =
  /^application\/(?:(?:.+\+)?(?:json|xml)|pdf|(?:x-)?(?:ecma|java)script|ogg|(?:vnd\.apple\.|x-)mpegurl|http-index-format)$/;

/**
 * What Firefox sent, by request, until the response is there. More exact than the cookies API,
 * which does not tell which cookies SameSite or the isolation between sites would hold back.
 */
const sent = new Map();

/** The address before any redirect, by request. */
const clicked = new Map();

/** The permanent address of a release file and what Firefox sent there, by request. */
const releaseFiles = new Map();

/** Downloads left to Firefox that it has not begun yet, by request. */
const released = new Map();

/**
 * Firefox has no `onDeterminingFilename`, and a download it has begun leaves a trace in its list
 * and blocks the file name. So a response that can only become a download is held back until the
 * engine has answered, and only then dropped or let through.
 */
export function captureInFirefox() {
  const { onSendHeaders, onHeadersReceived, onResponseStarted, onErrorOccurred } = chrome.webRequest;
  onSendHeaders.addListener(
    ({ requestId, requestHeaders, url }) => {
      sent.set(requestId, requestHeaders);
      if (!clicked.has(requestId)) clicked.set(requestId, url);
      if (isReleaseFile(url)) releaseFiles.set(requestId, { url, requestHeaders });
    },
    NAVIGATIONS,
    ["requestHeaders"],
  );
  onHeadersReceived.addListener(
    (response) => {
      const headers = sent.get(response.requestId);
      sent.delete(response.requestId);
      // Comes again for the target of a redirect.
      if (response.statusCode >= 300 && response.statusCode < 400) return undefined;
      const release = releaseFiles.get(response.requestId);
      releaseFiles.delete(response.requestId);
      const from = clicked.get(response.requestId);
      clicked.delete(response.requestId);
      const download = headers && toDownload(response, headers);
      if (!download || wasKept([withoutFragment(from), response.url])) return undefined;
      return takeOver(response, release ? { ...download, ...requestTo(release) } : download);
    },
    NAVIGATIONS,
    ["blocking", "responseHeaders"],
  );
  onResponseStarted.addListener(({ requestId }) => released.delete(requestId), NAVIGATIONS);
  onErrorOccurred.addListener(({ requestId }) => {
    for (const requests of [sent, clicked, releaseFiles]) requests.delete(requestId);
    restart(requestId);
  }, NAVIGATIONS);
}

/** `undefined` unless Firefox is certain to save the response and the engine can repeat the request. */
function toDownload({ url, method, statusCode, type, originUrl, responseHeaders }, requestHeaders) {
  if (method !== "GET" || statusCode !== 200) return undefined;

  const disposition = header(responseHeaders, "content-disposition") ?? "";
  const contentType = header(responseHeaders, "content-type")?.split(";")[0].trim().toLowerCase();
  if (!isSaved(url, disposition, contentType)) return undefined;

  // Firefox blocks downloads that a secure page starts insecurely.
  if (originUrl?.startsWith("https:") && url.startsWith("http:")) return undefined;
  // It also blocks those of sandboxed frames, which cannot be told apart here. A click can.
  if (type === "sub_frame" && header(requestHeaders, "sec-fetch-user") !== "?1") return undefined;

  const suggested = suggestedName(disposition);
  const name = suggested ?? lastSegment(url);
  const hasEnding = /\.\w+$/.test(name);
  // Then only Firefox may know the name, from the `download` attribute of the link.
  if (!suggested && !hasEnding) return undefined;

  const encoding = header(responseHeaders, "content-encoding") ?? "identity";
  const length = Number(header(responseHeaders, "content-length"));
  const expectedSize = encoding === "identity" && length > 0 ? length : undefined;
  // The engine rejects a wrong length, or a web page in place of a file whose name says
  // otherwise. With neither to go by it could end up with, say, the login page.
  if (!expectedSize && !hasEnding) return undefined;

  return {
    ...requestTo({ url, requestHeaders }),
    name,
    filename: expectedSize ? undefined : name,
    expectedSize,
  };
}

function requestTo({ url, requestHeaders }) {
  return {
    url,
    cookies: header(requestHeaders, "cookie"),
    referrer: header(requestHeaders, "referer"),
    userAgent: header(requestHeaders, "user-agent"),
  };
}

function isSaved(url, disposition, contentType) {
  if (contentType === "application/x-xpinstall") return false;
  if (/^\s*attachment\b/i.test(disposition)) return true;
  // Opens in the PDF viewer all the same.
  if (contentType === "application/octet-stream" && /\.pdf$/i.test(lastSegment(url))) return false;
  return /^(?:application|binary)\//.test(contentType) && !SHOWN_BY_FIREFOX.test(contentType);
}

/** Never rejects. Whatever goes wrong, Firefox goes on with the response. */
async function takeOver({ requestId, type, tabId, originUrl, cookieStoreId, url }, { name, ...download }) {
  try {
    const wanted = { size: download.expectedSize, filename: name, addresses: [url, download.url, originUrl] };
    if (!(await wantsCapture(wanted))) return {};
    await addDownload(download);
  } catch (error) {
    console.info("Left to the browser:", error.message);
    released.set(requestId, { ...download, cookieStoreId });
    return {};
  }
  showAccepted();
  if (type === "main_frame") closeIfBlank(tabId, originUrl).catch(() => {});
  return { cancel: true };
}

/** For a page that was left while its download was held back: Firefox drops the request with it. */
function restart(requestId) {
  const download = released.get(requestId);
  if (!released.delete(requestId)) return;
  const { url, cookieStoreId, referrer } = download;
  const headers = referrer ? [{ name: "Referer", value: referrer }] : [];
  chrome.downloads
    .download({ url, cookieStoreId, headers })
    .catch((error) => console.warn("Cannot restart the download:", error.message));
}

/** Firefox closes a new tab that turns out to be a download, but not when its request is cancelled. */
async function closeIfBlank(tabId, originUrl) {
  const { openerTabId, url } = await chrome.tabs.get(tabId);
  // A blank page has no address here, but neither has a local file. That would be its own origin.
  if (openerTabId !== undefined && url === undefined && /^https?:/.test(originUrl)) {
    await chrome.tabs.remove(tabId);
  }
}

function header(headers, name) {
  return headers.find((entry) => entry.name.toLowerCase() === name)?.value;
}

function suggestedName(disposition) {
  const encoded = /;\s*filename\*\s*=\s*utf-8'[^']*'([^;\s]+)/i.exec(disposition);
  if (encoded) return decode(encoded[1]);
  const plain = /;\s*filename\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;\s]+))/i.exec(disposition);
  const name = plain?.[1]?.replace(/\\(["\\])/g, "$1") ?? plain?.[2];
  return name && decodeBytes(name);
}

/** Every character is a byte of the header, and servers put UTF-8 as well as Latin-1 into names. */
function decodeBytes(text) {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(text, (char) => char.charCodeAt(0)));
  } catch {
    return text;
  }
}

function withoutFragment(url) {
  return url.split("#", 1)[0];
}

function lastSegment(url) {
  return decode(new URL(url).pathname.split("/").pop());
}

function decode(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}
