/**
 * The `Cookie` header the browser would send, including httpOnly and partitioned cookies.
 * `from` is the page that asks, `embeddedIn` the one around a frame or picture.
 */
export async function cookiesFor(url, { storeId, embeddedIn, from }) {
  const topLevel = [url, embeddedIn].filter(Boolean).map((page) => new URL(page));
  // An empty key asks for the cookies of all partitions, of which only this page's belong here.
  const query = { url, partitionKey: {}, ...(storeId && { storeId }) };
  const cookies = await chrome.cookies.getAll(query).catch(() => isolatedCookies(query, topLevel));
  const withheld = isForeign(url, embeddedIn) ? ["strict", "lax"] : isForeign(url, from) ? ["strict"] : [];
  return cookies
    .filter(({ sameSite }) => !withheld.includes(sameSite))
    .filter(({ partitionKey }) => {
      if (!partitionKey?.topLevelSite) return true;
      const site = new URL(partitionKey.topLevelSite);
      return topLevel.some((page) => page.protocol === site.protocol && isWithin(page, site.hostname));
    })
    .map(({ name, value }) => (name ? `${name}=${value}` : value))
    .join("; ");
}

/** Firefox refuses to list cookies without this key while its first-party isolation is on. */
async function isolatedCookies(query, topLevel) {
  const cookies = await chrome.cookies.getAll({ ...query, firstPartyDomain: null });
  return cookies.filter(
    ({ firstPartyDomain }) => firstPartyDomain && topLevel.some((page) => isWithin(page, firstPartyDomain)),
  );
}

/** Takes hosts of one site that are not within each other for foreign, as only a list could tell. */
function isForeign(url, page) {
  if (!page) return false;
  const [a, b] = [new URL(url), new URL(page)];
  return !isWithin(a, b.hostname) && !isWithin(b, a.hostname);
}

function isWithin({ hostname }, domain) {
  return `.${hostname}`.endsWith(`.${domain}`);
}
