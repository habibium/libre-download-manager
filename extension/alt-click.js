// Runs in web pages while "Alt-click keeps it in the browser" is on.
if (!globalThis.ldmWatchesAlt) {
  globalThis.ldmWatchesAlt = true;

  addEventListener(
    "click",
    (event) => {
      if (!event.altKey || !event.isTrusted || !chrome.runtime?.id) return;
      const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement && node.href);
      chrome.runtime.sendMessage({ type: "keep", url: link?.href.split("#", 1)[0] }).catch(() => {});
    },
    { capture: true, passive: true },
  );
}
