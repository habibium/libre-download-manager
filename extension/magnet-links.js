// Runs in web pages, but only after the user has switched on "Magnet links" in the popup.
if (!globalThis.ldmWatchesMagnets) {
  globalThis.ldmWatchesMagnets = true;

  // At the very end, so that a page may handle the click itself.
  addEventListener("click", async (event) => {
    // Pages can make up clicks, but not trusted ones.
    if (!event.isTrusted || event.defaultPrevented || event.button !== 0) return;
    const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement && node.href);
    // Without an ID, the extension was updated or removed since the page was loaded.
    if (link?.protocol !== "magnet:" || !chrome.runtime?.id) return;
    event.preventDefault();
    const url = link.href;
    const isTaken = await chrome.runtime.sendMessage({ type: "magnet", url }).catch(() => false);
    if (!isTaken) location.assign(url);
  });
}
