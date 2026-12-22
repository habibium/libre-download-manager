/** The `Cookie` header the browser would send, including httpOnly and partitioned cookies. */
export async function cookiesFor(url, { storeId, embeddedIn }) {
  const topLevel = [url, embeddedIn].filter(Boolean).map((page) => new URL(page));
  // An empty key asks for the cookies of all partitions, of which only this page's belong here.
  const cookies = await chrome.cookies.getAll({ url, partitionKey: {}, ...(storeId && { storeId }) });
  return cookies
    .filter(({ partitionKey }) => {
      if (!partitionKey?.topLevelSite) return true;
      const site = new URL(partitionKey.topLevelSite);
      return topLevel.some(
        ({ protocol, hostname }) =>
          protocol === site.protocol && `.${hostname}`.endsWith(`.${site.hostname}`),
      );
    })
    .map(({ name, value }) => (name ? `${name}=${value}` : value))
    .join("; ");
}
