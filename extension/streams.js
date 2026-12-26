// Playlists of videos that a tab has loaded, for pages that yt-dlp does not understand. Only in memory:
// `storage.session` never reaches the disk, and survives when the browser stops this script.

/** The browser filters by these, so that nothing here runs for any other request. */
const PLAYLISTS = ["m3u8", "mpd"].flatMap((ending) => [`http://*/*.${ending}*`, `https://*/*.${ending}*`]);
const MOST_PER_TAB = 30;
/** Within this time after a playlist, others are the parts it lists. */
const PARTS_MS = 5_000;

let tabs;
const load = () => (tabs ??= chrome.storage.session.get({ streams: {} }).then(({ streams }) => streams));

export function watchStreams() {
  chrome.webRequest.onResponseStarted.addListener(
    ({ tabId, frameId, url, method, statusCode }) => {
      if (tabId < 0 || method !== "GET" || statusCode !== 200 || !isPlaylist(url)) return;
      change((all) => {
        const streams = (all[tabId] ??= []);
        if (streams.some((stream) => stream.url === url)) return false;
        streams.push({ url, frameId, time: Date.now() });
        all[tabId] = streams.slice(-MOST_PER_TAB);
        return true;
      });
    },
    { urls: PLAYLISTS },
  );
  const forget = (tabId) => change((all) => delete all[tabId] && true, tabId);
  chrome.webRequest.onBeforeRequest.addListener(({ tabId }) => void forget(tabId), {
    urls: ["http://*/*", "https://*/*"],
    types: ["main_frame"],
  });
  chrome.tabs.onRemoved.addListener(forget);
}

function isPlaylist(url) {
  return /\.(?:m3u8|mpd)(?:$|[/?&#;])/i.test(url);
}

async function change(edit, tabId) {
  const all = await load();
  if (tabId !== undefined && !(tabId in all)) return;
  if (edit(all)) await chrome.storage.session.set({ streams: all });
}

/** What probably is the main playlist of each video, the latest first. `frameId` narrows it down. */
export async function streamsOf(tabId, frameId) {
  const all = (await load())[tabId] ?? [];
  const own = all.filter((stream) => stream.frameId === frameId);
  return mainPlaylists(own.length > 0 ? own : all);
}

export function mainPlaylists(streams) {
  const main = [];
  for (const stream of streams) {
    const isPart = main.some(
      ({ url, time, frameId }) =>
        (frameId === stream.frameId && stream.time - time < PARTS_MS) || isBelow(stream.url, url),
    );
    if (!isPart) main.push(stream);
  }
  return main.map(({ url }) => url).reverse();
}

/**
 * In the folder of the other one, where players find the qualities they change to later. A folder at the
 * top may hold all videos of the site.
 */
function isBelow(url, main) {
  const folder = new URL(".", main);
  return folder.pathname.split("/").length > 3 && url.startsWith(folder.href);
}
