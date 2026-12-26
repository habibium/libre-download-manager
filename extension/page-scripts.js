import { loadSettings } from "./settings.js";

const WEB = ["http://*/*", "https://*/*"];

/**
 * Firefox lets the user choose this extension for magnet links, see `protocol_handlers` in the
 * manifest. Chromium knows no such thing yet and hands them to whatever program the system has for
 * them. Clicks are only taken over if the user has asked for that.
 */
export const hasMagnetSwitch = Boolean(chrome.downloads.onDeterminingFilename);

/** Each belongs to one switch. If that is off, the script is in no page. */
function wantedScripts({ capture, altClick, videoButton, hiddenSites, magnets }) {
  const script = (id, more) => ({
    id,
    js: [`${id}.js`],
    matches: WEB,
    allFrames: true,
    runAt: "document_start",
    ...more,
  });
  return [
    videoButton &&
      script("video-watch", {
        matchOriginAsFallback: true,
        ...(hiddenSites.length > 0 && { excludeMatches: hiddenSites.map(patternOf) }),
      }),
    capture && altClick && script("alt-click"),
    hasMagnetSwitch && magnets && script("magnet-links"),
  ].filter(Boolean);
}

/** Below a number there is nothing, and a pattern that says otherwise is refused. */
function patternOf(site) {
  return /^[\d.]+$|^\[/.test(site) ? `*://${site}/*` : `*://*.${site}/*`;
}

export function followSettings() {
  chrome.storage.local.onChanged.addListener(apply);
  chrome.runtime.onInstalled.addListener(apply);
  chrome.runtime.onStartup.addListener(apply);
}

let last = Promise.resolve();

/** One after the other, because each run compares with what the one before has left. */
function apply() {
  last = last.then(applyNow).catch((error) => console.warn("Cannot change the page scripts:", error.message));
}

async function applyNow() {
  const wanted = wantedScripts(await loadSettings());
  const present = await chrome.scripting.getRegisteredContentScripts();
  const isPresent = ({ id }) => present.some((script) => script.id === id);
  const outdated = present.filter(({ id }) => !wanted.some((script) => script.id === id)).map(({ id }) => id);
  if (outdated.length > 0) await chrome.scripting.unregisterContentScripts({ ids: outdated });

  const kept = wanted.filter(isPresent);
  // Without the field, an update would keep the old list.
  if (kept.length > 0) {
    await chrome.scripting.updateContentScripts(kept.map((script) => ({ excludeMatches: [], ...script })));
  }
  const added = wanted.filter((script) => !isPresent(script));
  if (added.length > 0) await chrome.scripting.registerContentScripts(added);

  const isNew = (script) => {
    const { excludeMatches = [] } = present.find(({ id }) => id === script.id) ?? { excludeMatches: ["new"] };
    return String(excludeMatches) !== String(script.excludeMatches ?? []);
  };
  await runInOpenPages(wanted.filter(isNew).flatMap(({ js }) => js));
}

/** They would otherwise need to be loaded again. A script that is there already does nothing twice. */
async function runInOpenPages(files) {
  if (files.length === 0) return;
  for (const { id } of await chrome.tabs.query({ url: WEB })) {
    chrome.scripting.executeScript({ target: { tabId: id, allFrames: true }, files }).catch(() => {});
  }
}
