import { showAccepted } from "./badge.js";
import { addDownload } from "./host.js";
import { loadSettings } from "./settings.js";

/** Resolves with whether the link is in good hands. */
export async function takeMagnet(url) {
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
