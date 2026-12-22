/** The `Cookie` header the browser would send, including httpOnly and partitioned cookies. */
export async function cookiesFor(url, { storeId, embeddedIn }) {
  const topLevel = [url, embeddedIn].filter(Boolean).map((page) => new URL(page));
  // An empty key asks for the cookies of all partitions, of which only this page's belong here.
  const query = { url, partitionKey: {}, ...(storeId && { storeId }) };
  const cookies = await chrome.cookies.getAll(query).catch(() => isolatedCookies(query, topLevel));
  return cookies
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

function isWithin({ hostname }, domain) {
  return `.${hostname}`.endsWith(`.${domain}`);
}
