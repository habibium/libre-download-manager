// Downloads that the user wants to keep in the browser, by holding Alt while clicking.

/** For the link itself, however long its server takes. */
const LINK_MS = 60_000;
/** For whatever the page starts instead. */
const NEXT_MS = 8_000;

let clicks = [];

export function keepClick(url) {
  const now = Date.now();
  clicks = clicks.filter(({ time }) => now - time < LINK_MS);
  clicks.push({ url, time: now });
}

/** `addresses` are all that lead to the download. A click counts once. */
export function wasKept(addresses) {
  const now = Date.now();
  const index = clicks.findLastIndex(({ url, time }) =>
    now - time < (addresses.includes(url) ? LINK_MS : NEXT_MS),
  );
  if (index < 0) return false;
  clicks.splice(index, 1);
  return true;
}
