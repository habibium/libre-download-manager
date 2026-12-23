import { showAccepted } from "./badge.js";
import { addDownload } from "./host.js";
import { loadSettings } from "./settings.js";

const SCRIPT = {
  id: "magnets",
  js: ["magnet-links.js"],
  matches: ["http://*/*", "https://*/*"],
  allFrames: true,
  runAt: "document_start",
};

/**
 * Firefox lets the user choose this extension for magnet links, see `protocol_handlers` in the
 * manifest. Chromium knows no such thing yet and hands them to whatever program the system has for
 * them. Clicks are only taken over if the user has asked for that, and until then no script runs in
 * any page.
 */
export const hasSwitch = Boolean(chrome.downloads.onDeterminingFilename);

export function followMagnetLinks() {
  if (!hasSwitch) return;
  chrome.storage.onChanged.addListener(({ magnets }) => magnets && applySetting(magnets.newValue));
  chrome.runtime.onInstalled.addListener(applySavedSetting);
  chrome.runtime.onStartup.addListener(applySavedSetting);
  chrome.runtime.onMessage.addListener((message, sender, answer) => {
    if (message?.type !== "magnet" || sender.id !== chrome.runtime.id) return false;
    take(message.url).then(answer);
    return true;
  });
}

async function applySavedSetting() {
  await applySetting((await loadSettings()).magnets);
}

async function applySetting(wanted) {
  const registered = await chrome.scripting.getRegisteredContentScripts({ ids: [SCRIPT.id] });
  if (!wanted) {
    if (registered.length) await chrome.scripting.unregisterContentScripts({ ids: [SCRIPT.id] });
    return;
  }
  if (registered.length) return;
  await chrome.scripting.registerContentScripts([SCRIPT]);
  // Pages that are open already would otherwise need to be loaded again.
  for (const { id } of await chrome.tabs.query({ url: SCRIPT.matches })) {
    chrome.scripting.executeScript({ target: { tabId: id, allFrames: true }, files: SCRIPT.js }).catch(() => {});
  }
}

/** Resolves with whether the link is in good hands. */
async function take(url) {
  // It may have been switched off since the page was loaded.
  if (!(await loadSettings()).magnets) return false;
  try {
    await addMagnet(url);
    return true;
  } catch (error) {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "icons/icon-128.png",
      title: "Torrent not added",
      message: error.message,
    });
    return false;
  }
}

export async function addMagnet(url) {
  await addDownload({ url });
  showAccepted();
}
