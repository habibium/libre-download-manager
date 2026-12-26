// Runs in web pages while "Leave Alt+clicks to the browser" is on.
if (!globalThis.ldmWatchesAlt) {
  globalThis.ldmWatchesAlt = true;

  /** Firefox does nothing by itself when a link is clicked with Alt, while others save what is behind it. */
  const isFirefox = typeof cloneInto === "function";

  addEventListener(
    "click",
    async (event) => {
      if (!event.altKey || !event.isTrusted || !chrome.runtime?.id) return;
      const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement && node.href);
      const follows = isFirefox && link && !event.ctrlKey && !event.shiftKey && !event.metaKey;
      if (follows) {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
      await chrome.runtime.sendMessage({ type: "keep", url: link?.href.split("#", 1)[0] }).catch(() => {});
      if (follows) link.click();
    },
    { capture: true },
  );
}
