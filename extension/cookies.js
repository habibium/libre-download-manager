/** Chromium treats cookies that say nothing about other sites like "lax" ones. */
const WITHOUT_SAME_SITE = chrome.downloads.onDeterminingFilename ? "lax" : "no_restriction";
/** Firefox gives what is embedded in a page of another site only the cookies that it got there. */
const HAS_JARS_PER_SITE = !chrome.downloads.onDeterminingFilename;

/**
 * The `Cookie` header the browser would send, including httpOnly and partitioned cookies.
 * `from` is the page that asks, `embeddedIn` the one around a frame or picture.
 */
export async function cookiesFor(url, context) {
  const cookies = await cookiesSentTo(url, context);
  return cookies.map(({ name, value }) => (name ? `${name}=${value}` : value)).join("; ");
}

/** The same ones as records, for a program that asks more than one address of the site. */
export async function cookieRecordsFor(url, context) {
  const cookies = await cookiesSentTo(url, context);
  return cookies.map(({ domain, path, name, value, secure, expirationDate }) => ({
    domain,
    path,
    name,
    value,
    secure,
    ...(expirationDate && { expires: Math.floor(expirationDate) }),
  }));
}

async function cookiesSentTo(url, { storeId, embeddedIn, from }) {
  const topLevel = new URL(embeddedIn || url);
  // An empty key asks for the cookies of all partitions, of which only this page's belong here.
  const query = { url, partitionKey: {}, ...(storeId && { storeId }) };
  const cookies = await chrome.cookies.getAll(query).catch(() => isolatedCookies(query, topLevel));
  const isEmbedded = isForeign(url, embeddedIn, cookies);
  const withheld = isEmbedded ? ["strict", "lax"] : isForeign(url, from, cookies) ? ["strict"] : [];
  return cookies
    .filter(({ sameSite }) => !withheld.includes(sameSite === "unspecified" ? WITHOUT_SAME_SITE : sameSite))
    .filter(({ partitionKey }) => {
      if (!partitionKey?.topLevelSite) return !isEmbedded || !HAS_JARS_PER_SITE;
      const site = new URL(partitionKey.topLevelSite);
      return topLevel.protocol === site.protocol && isWithin(topLevel, site.hostname);
    });
}

/** Firefox refuses to list cookies without this key while its first-party isolation is on. */
async function isolatedCookies(query, topLevel) {
  const cookies = await chrome.cookies.getAll({ ...query, firstPartyDomain: null });
  return cookies.filter(({ firstPartyDomain }) => firstPartyDomain && isWithin(topLevel, firstPartyDomain));
}

/**
 * Only a list could tell for sure which hosts are of one site. Those with a cookie for both are, as no browser
 * takes one for all of "co.uk".
 */
function isForeign(url, page, cookies) {
  if (!page) return false;
  const [a, b] = [new URL(url), new URL(page)];
  const isShared = ({ domain, hostOnly }) => !hostOnly && isWithin(b, domain.replace(/^\./, ""));
  return !isWithin(a, b.hostname) && !isWithin(b, a.hostname) && !cookies.some(isShared);
}

function isWithin({ hostname }, domain) {
  return `.${hostname}`.endsWith(`.${domain}`);
}

/** Follows the browsers' default policy, strict-origin-when-cross-origin. */
export function referrerFor(page, target) {
  if (!/^https?:/.test(page ?? "")) return undefined;
  const from = new URL(page);
  const to = new URL(target);
  if (from.origin === to.origin) {
    return from.origin + from.pathname + from.search;
  }
  return from.protocol === "https:" && to.protocol === "http:" ? undefined : `${from.origin}/`;
}
