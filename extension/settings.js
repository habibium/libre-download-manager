const DEFAULTS = {
  capture: true,
  /** Bytes below which the browser keeps a file; `0` for none. */
  minSize: 0,
  /** Endings of file names, and sites with those below them, that stay with the browser. */
  keptTypes: [],
  keptSites: [],
  altClick: true,
  videoButton: true,
  /** Sites without that button. */
  hiddenSites: [],
  // Another program may be in charge of magnet links, so that needs a decision.
  magnets: false,
};

const LONGEST_LIST = 500;

export function loadSettings() {
  return chrome.storage.local.get(DEFAULTS);
}

export function saveSettings(changes) {
  return chrome.storage.local.set(changes);
}

/** The first version only knew one size. */
export async function renewSettings() {
  const { skipSmall } = await chrome.storage.local.get("skipSmall");
  if (skipSmall) await saveSettings({ minSize: 1_000_000 });
  await chrome.storage.local.remove("skipSmall");
}

/**
 * Whether the app gets a download. `size` may be undefined, and `addresses` are those of the file and of
 * the page it was started on, as far as they are known.
 */
export async function wantsCapture({ size, filename = "", addresses = [] }) {
  const { capture, minSize, keptTypes, keptSites } = await loadSettings();
  if (!capture) return false;
  // A torrent file is small, but what it stands for is not.
  if (size < minSize && !/\.torrent$/i.test(filename)) return false;
  if (keptTypes.some((type) => filename.toLowerCase().endsWith(`.${type}`))) return false;
  return !addresses.some((address) => address && isListed(address, keptSites));
}

export function isListed(address, sites) {
  const host = siteOf(address);
  return host !== undefined && sites.some((site) => `.${host}`.endsWith(`.${site}`));
}

/** The name of the site, or `undefined` for what is not on the web. */
export function siteOf(address) {
  const url = parse(address);
  return url && /^https?:$/.test(url.protocol) ? url.hostname.replace(/^www\./, "") : undefined;
}

function parse(address) {
  try {
    return new URL(address);
  } catch {
    return undefined;
  }
}

/** From what somebody types: "PDF, .zip *.iso". */
export function readTypes(text) {
  const types = text.toLowerCase().split(/[\s,;]+/).map((type) => type.replace(/^[*.]+/, ""));
  return unique(types.filter((type) => /^[\p{L}\p{N}][\p{L}\p{N}._-]{0,30}$/u.test(type)));
}

/** Also takes whole addresses. */
export function readSites(text) {
  const words = text.split(/[\s,;]+/).filter(Boolean);
  const sites = words.map((word) => siteOf(/^https?:\/\//i.test(word) ? word : `https://${word.replace(/^\*?\./, "")}`));
  return unique(sites.filter(Boolean));
}

function unique(values) {
  return [...new Set(values)].slice(0, LONGEST_LIST);
}
