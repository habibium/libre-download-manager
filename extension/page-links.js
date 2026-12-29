// Collects what a page leads to, as it is now: after its scripts have run and with the user logged in.
globalThis.ldmCollectLinks ??= (() => {
  const MOST = 10_000;
  const LONGEST_LABEL = 200;
  const LONGEST_TEXT = 100_000;
  const WANTED = "a[href], area[href], img, video, audio, source[src]";

  const shadowOf = (element) => {
    if (element.shadowRoot) return element.shadowRoot;
    try {
      return chrome.dom?.openOrClosedShadowRoot(element) ?? element.openOrClosedShadowRoot;
    } catch {
      return undefined;
    }
  };

  function* rootsIn(root) {
    yield root;
    for (const element of root.querySelectorAll("*")) {
      const shadow = shadowOf(element);
      if (shadow) yield* rootsIn(shadow);
    }
  }

  const labelOf = (element) => {
    const picture = element.querySelector?.("img[alt]");
    const texts = [element.innerText, element.ariaLabel, element.title, element.alt, picture?.alt];
    const text = texts.find((text) => text?.trim()) ?? "";
    return text.replace(/\s+/g, " ").trim().slice(0, LONGEST_LABEL);
  };

  function* addressesOf(element) {
    switch (element.localName) {
      case "a":
      case "area":
        // An SVG link has an object there.
        yield { type: "link", url: element.href?.baseVal ?? element.href };
        break;
      case "img":
        yield { type: "picture", url: element.currentSrc || element.src };
        break;
      case "source":
        // Those of a <picture> are other sizes of the same.
        if (element.parentElement instanceof HTMLMediaElement) yield { type: element.parentElement.localName, url: element.src };
        break;
      default:
        yield { type: element.localName, url: element.currentSrc || element.src };
    }
  }

  const addressOf = (text) => {
    try {
      const url = new URL(text, document.baseURI);
      const isSame = url.href.split("#")[0] === location.href.split("#")[0];
      if (!/^(?:https?|ftps?|magnet):$/.test(url.protocol) || isSame) return undefined;
      if (url.protocol !== "magnet:") url.hash = "";
      return url.href;
    } catch {
      return undefined;
    }
  };

  return (onlySelection) => {
    const selection = getSelection();
    const found = new Map();
    const roots = onlySelection ? [document] : rootsIn(document);
    for (const root of roots) {
      for (const element of root.querySelectorAll(WANTED)) {
        if (onlySelection && !selection.containsNode(element, true)) continue;
        for (const { type, url } of addressesOf(element)) {
          const address = url && addressOf(url);
          if (!address || found.size >= MOST) continue;
          const known = found.get(address);
          if (known) known.label ||= labelOf(element);
          else found.set(address, { url: address, type, label: labelOf(element) });
        }
      }
    }
    return {
      title: document.title,
      address: location.href,
      links: [...found.values()],
      text: onlySelection ? selection.toString().slice(0, LONGEST_TEXT) : "",
    };
  };
})();

// Firefox wants to pass on the last value, which it cannot do with functions.
undefined;
