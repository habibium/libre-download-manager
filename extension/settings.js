const SMALL_FILE_BYTES = 1_000_000;

// Another program may be in charge of magnet links, so that needs a decision.
const DEFAULTS = { capture: true, skipSmall: false, magnets: false };

export function loadSettings() {
  return chrome.storage.local.get(DEFAULTS);
}

export function saveSettings(changes) {
  return chrome.storage.local.set(changes);
}

/** `size` may be undefined. */
export async function wantsCapture(size, filename = "") {
  const { capture, skipSmall } = await loadSettings();
  // A torrent file is small, but what it stands for is not.
  const isSmall = size < SMALL_FILE_BYTES && !/\.torrent$/i.test(filename);
  return capture && !(skipSmall && isSmall);
}
