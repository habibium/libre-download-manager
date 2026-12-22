export const SMALL_FILE_BYTES = 1_000_000;

const DEFAULTS = { capture: true, skipSmall: false };

export function loadSettings() {
  return chrome.storage.local.get(DEFAULTS);
}

export function saveSettings(changes) {
  return chrome.storage.local.set(changes);
}
