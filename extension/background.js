import { showState } from "./badge.js";
import { captureInChromium } from "./chromium.js";
import { captureInFirefox } from "./firefox.js";
import { keepClick } from "./kept-clicks.js";
import { takeMagnet } from "./magnets.js";
import { serveMenus } from "./menus.js";
import { followSettings } from "./page-scripts.js";
import { renewSettings } from "./settings.js";
import { watchStreams } from "./streams.js";
import { prepareButton, serveVideos } from "./videos.js";

if (chrome.downloads.onDeterminingFilename) captureInChromium();
else captureInFirefox();
serveMenus();
serveVideos();
watchStreams();
followSettings();

/** From the scripts in web pages. Pages themselves cannot send any. */
const ANSWERS = {
  keep: ({ url }) => void keepClick(url),
  magnet: ({ url }) => /^magnet:\?/i.test(url) && takeMagnet(url),
  "video-here": (_, sender) => prepareButton(sender),
};

chrome.runtime.onMessage.addListener((message, sender, answer) => {
  if (sender.id !== chrome.runtime.id || !Object.hasOwn(ANSWERS, message?.type)) return false;
  Promise.resolve(ANSWERS[message.type](message, sender)).then(answer, () => answer(false));
  return true;
});

// The scripts in web pages have no use for the settings, so neither has a page that took one over.
chrome.storage.local.setAccessLevel?.({ accessLevel: "TRUSTED_CONTEXTS" }).catch(() => {});

chrome.runtime.onInstalled.addListener(renewSettings);
chrome.storage.local.onChanged.addListener(showState);
chrome.permissions.onAdded.addListener(showState);
chrome.permissions.onRemoved.addListener(showState);
chrome.runtime.onStartup.addListener(showState);
showState();
