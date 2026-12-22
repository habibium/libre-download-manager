// The browser lets the user withhold this at any time. Without it, no download is seen.
const WEBSITES = { origins: ["http://*/*", "https://*/*"] };

export function hasWebsiteAccess() {
  return chrome.permissions.contains(WEBSITES);
}

/** Only works right after a click. */
export function requestWebsiteAccess() {
  return chrome.permissions.request(WEBSITES);
}
