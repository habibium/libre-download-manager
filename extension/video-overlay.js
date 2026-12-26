// The button on a video and the panel behind it. Both live in one element with a closed shadow root, which is
// only in the page while there is something to see, and in the top layer, so that nothing of the page moves.
globalThis.ldmVideoOverlay ??= (() => {
  const { ldmDirection: direction, ldmVideoPanel: Panel, ldmVideoWatch: watch } = globalThis;
  const { describe, shadowOf } = globalThis.ldmVideoSource;

  /** Like the controls of a player. */
  const IDLE_MS = 2_500;
  const LEAVE_MS = 250;
  /** Nobody reads and clicks faster. It also stops a double click on the button from choosing something. */
  const READ_MS = 350;
  const DONE_MS = 3_500;
  const MARGIN = 12;
  const SMALLEST = { width: 160, height: 90 };
  /** Below this, the button has no text. */
  const NARROW = 330;
  /** A page that keeps changing the element does so on purpose. */
  const MOST_REPAIRS = 5;
  const INTACT = {
    display: "block",
    position: "fixed",
    visibility: "visible",
    opacity: "1",
    transform: "none",
    translate: "none",
    scale: "none",
    rotate: "none",
    filter: "none",
    clipPath: "none",
    maskImage: "none",
    mixBlendMode: "normal",
  };

  const STYLE = `
    .button {
      display: flex;
      align-items: center;
      gap: 7px;
      box-sizing: border-box;
      block-size: 32px;
      margin: 0;
      padding: 0 12px 0 9px;
      border: 1px solid rgb(255 255 255 / 0.22);
      border-radius: 8px;
      background: rgb(20 22 21 / 0.82);
      color: #ffffff;
      font: 500 13px/1 system-ui, sans-serif;
      white-space: nowrap;
      cursor: pointer;
      user-select: none;
    }
    .button:dir(rtl) { padding: 0 9px 0 12px; }
    .button:hover { background: rgb(20 22 21 / 0.96); border-color: rgb(255 255 255 / 0.4); }
    .button:active { background: #000000; }
    .button:focus-visible { outline: 2px solid #ffffff; outline-offset: 2px; }
    .button svg { inline-size: 16px; block-size: 16px; color: #7ddc84; }
    .button.narrow { inline-size: 32px; padding: 0; justify-content: center; }
    .button.narrow span { display: none; }
    .frame {
      box-sizing: border-box;
      inline-size: 300px;
      max-inline-size: 100%;
      max-block-size: inherit;
      display: flex;
      overflow: hidden;
      border: 1px solid light-dark(#d5d5db, #46464e);
      border-radius: 12px;
      box-shadow: 0 8px 28px rgb(0 0 0 / 0.35);
    }
    .frame > .panel { flex: 1; min-inline-size: 0; }
    @media (prefers-reduced-motion: no-preference) {
      .button, .frame { animation: appear 0.14s ease-out; }
      @keyframes appear { from { opacity: 0; translate: 0 -3px; } }
    }
    @media (forced-colors: active) { .button { border: 1px solid ButtonBorder; } }`;

  const isRtl = direction === "rtl";

  let host;
  let root;
  let video;
  let corner;
  let button;
  let panel;
  let isOff = false;
  let lastMove = 0;
  let shownAt = 0;
  let repairs = 0;
  let placed;
  let timer;
  let frame;
  let focusedBefore;

  const holds = (rect, { x, y }) => x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;

  // Element

  /** `!important` wins over every rule of the page, and `all` over what it says about elements in general. */
  function styleHost(left, top, limits = "") {
    placed = { left, top };
    host.setAttribute(
      "style",
      `all: initial !important; position: fixed !important; display: block !important; inset: auto !important;
       left: ${left}px !important; top: ${top}px !important; ${limits}
       color-scheme: light dark !important; z-index: 2147483647 !important; pointer-events: auto !important;`,
    );
    observer.takeRecords();
  }

  /** Others write into the element as well, for example to give every page a dark ground. */
  function isIntact() {
    const style = getComputedStyle(host);
    const { left, top } = host.getBoundingClientRect();
    return (
      host.matches(":popover-open") &&
      !host.inert &&
      Math.abs(left - placed.left) < 1 &&
      Math.abs(top - placed.top) < 1 &&
      Object.entries(INTACT).every(([name, value]) => style[name] === value)
    );
  }

  const observer = new MutationObserver(() => {
    if (isIntact()) return;
    repairs += 1;
    if (repairs > MOST_REPAIRS) return retire(true);
    for (const { name } of [...host.attributes]) if (name !== "popover") host.removeAttribute(name);
    host.popover = "manual";
    if (!host.matches(":popover-open")) host.showPopover();
    place();
    shownAt = performance.now();
  });

  /**
   * Browsers ignore clicks on everything outside of an element in full screen or a modal dialog, so there it
   * has to be inside.
   */
  function homeFor(video) {
    let full = document.fullscreenElement;
    for (let inner; (inner = full && shadowOf(full)?.fullscreenElement); ) full = inner;
    if (full && !(full instanceof HTMLVideoElement)) return full;
    for (let at = video; at; at = at.getRootNode().host) {
      const dialog = at.closest("dialog:modal");
      if (dialog) return dialog;
    }
    return document.documentElement;
  }

  function show(content) {
    if (!host) {
      host = document.createElement("div");
      host.popover = "manual";
      root = host.attachShadow({ mode: "closed" });
      // Those of the mouse are taken before the page sees them, see `receive`.
      root.addEventListener("click", (event) => {
        event.stopPropagation();
        if (event.isTrusted) press(event.target);
      });
    }
    const style = document.createElement("style");
    style.textContent = STYLE;
    root.replaceChildren(style, ...content);
    const home = homeFor(video);
    if (host.parentNode !== home) {
      home.append(host);
      host.showPopover();
      observer.observe(host, { attributes: true });
    }
    watch && ([watch.host, watch.receive] = [host, receive]);
    shield.host = host;
    shownAt = performance.now();
    place();
  }

  function hide() {
    clearTimeout(timer);
    repairs = 0;
    observer.disconnect();
    host?.remove();
    button = undefined;
    if (watch) watch.host = watch.receive = undefined;
    shield.host = undefined;
  }

  // Place

  /** The part of the video that can be seen. */
  function visibleRect() {
    const rect = video?.isConnected ? video.getBoundingClientRect() : new DOMRect();
    // Without the scroll bar, if there is one.
    const width = Math.min(document.documentElement.clientWidth || innerWidth, innerWidth);
    const [left, top] = [Math.max(rect.left, 0), Math.max(rect.top, 0)];
    return new DOMRect(left, top, Math.min(rect.right, width) - left, Math.min(rect.bottom, innerHeight) - top);
  }

  const CORNERS = isRtl ? ["left", "right", "middle"] : ["right", "left", "middle"];

  function spot(rect, corner, width) {
    const left = {
      left: rect.left + MARGIN,
      right: rect.right - width - MARGIN,
      middle: rect.left + (rect.width - width) / 2,
    }[corner];
    return { left, top: rect.top + MARGIN };
  }

  /** Where the player has no controls of its own, as far as there is such a corner. */
  function freeCorner(rect) {
    const [width, height] = [rect.width < NARROW ? 32 : 112, 32];
    const isFree = (corner) => {
      const { left, top } = spot(rect, corner, width);
      const points = [[2, 2], [width / 2, height / 2], [width - 2, height - 2]];
      return points.every(([x, y]) => !controlAt(document, left + x, top + y, rect));
    };
    return CORNERS.find(isFree) ?? CORNERS[0];
  }

  function controlAt(scope, x, y, rect) {
    return scope.elementsFromPoint(x, y).some((element) => {
      if (element === host || element.getRootNode() !== scope) return false;
      const shadow = shadowOf(element);
      if (shadow && controlAt(shadow, x, y, rect)) return true;
      const control = element.closest("button, a[href], input, select, [role=button], [role=link], [role=slider]");
      const size = control?.getBoundingClientRect();
      // One as large as the video is no control, but starts it or leads to it.
      return size !== undefined && size.width * size.height < (rect.width * rect.height) / 3;
    });
  }

  function place() {
    const rect = visibleRect();
    if (panel) return placePanel(rect);
    if (!button) return;
    if (rect.width < SMALLEST.width || rect.height < SMALLEST.height) return leave();
    button.classList.toggle("narrow", rect.width < NARROW);
    const { left, top } = spot(rect, corner, button.getBoundingClientRect().width);
    styleHost(left, top);
  }

  function placePanel(rect) {
    const { innerWidth: width, innerHeight: height } = globalThis;
    const own = Math.min(300, width - 16);
    const isSeen = video && rect.width > 0 && rect.height > 0;
    const anchor = isSeen ? spot(rect, corner, own) : { left: isRtl ? 16 : width - own - 16, top: 16 };
    const left = Math.max(8, Math.min(anchor.left, width - own - 8));
    // Leaves room for what comes later, so that nothing moves under the pointer.
    const top = Math.max(8, Math.min(anchor.top, height - Math.min(height - 16, 440) - 8));
    styleHost(left, top, `width: ${own}px !important; max-height: ${height - top - 8}px !important;`);
  }

  /** At most once per frame, whatever the page does. */
  function follow() {
    frame ??= requestAnimationFrame(() => {
      frame = undefined;
      place();
    });
  }

  const resizes = new ResizeObserver(follow);

  // Pointer

  function enter(found, point) {
    if (isOff || panel) return;
    if (found !== video) {
      leave();
      video = found;
      corner = undefined;
      addEventListener("pointermove", onMove, { capture: true, passive: true });
      addEventListener("scroll", follow, { capture: true, passive: true });
      addEventListener("resize", follow, { passive: true });
      document.documentElement.addEventListener("pointerleave", leaveSoon);
      resizes.observe(video);
    }
    lastMove = performance.now();
    if (point) showButton();
  }

  function onMove(event) {
    if (panel) return;
    lastMove = performance.now();
    if (event.target === host) return;
    const point = { x: event.clientX, y: event.clientY };
    if (!video.isConnected || !holds(video.getBoundingClientRect(), point)) leaveSoon();
    else if (!button) showButton();
  }

  function showButton() {
    if (button || panel) return;
    const rect = visibleRect();
    if (rect.width < SMALLEST.width || rect.height < SMALLEST.height) return;
    corner ??= freeCorner(rect);
    button = document.createElement("button");
    button.type = "button";
    button.className = "button";
    button.dir = direction;
    button.setAttribute("aria-label", "Download this video");
    const label = document.createElement("span");
    label.textContent = "Download";
    button.append(arrow(), label);
    show([button]);
    waitForIdle();
  }

  function arrow() {
    const [svg, path] = ["svg", "path"].map((name) => document.createElementNS("http://www.w3.org/2000/svg", name));
    const attributes = { viewBox: "0 0 20 20", fill: "none", stroke: "currentColor", "stroke-width": 2.4 };
    for (const [name, value] of Object.entries(attributes)) svg.setAttribute(name, value);
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    path.setAttribute("d", "M10 3v9.5M5.5 8.5l4.5 4.5 4.5-4.5M4 17h12");
    svg.append(path);
    return svg;
  }

  /** One timer that looks at the last movement, instead of a new one for each. */
  function waitForIdle() {
    clearTimeout(timer);
    const rest = lastMove + IDLE_MS - performance.now();
    timer = setTimeout(() => {
      if (performance.now() - lastMove < IDLE_MS || host.matches(":hover")) {
        lastMove = Math.max(lastMove, performance.now() - IDLE_MS + 500);
        waitForIdle();
      } else hide();
    }, Math.max(rest, 100));
  }

  function leaveSoon() {
    if (panel) return;
    clearTimeout(timer);
    timer = setTimeout(() => (host?.matches(":hover") ? waitForIdle() : leave()), LEAVE_MS);
  }

  function leave() {
    if (panel) return;
    hide();
    removeEventListener("pointermove", onMove, { capture: true });
    removeEventListener("scroll", follow, { capture: true });
    removeEventListener("resize", follow);
    document.documentElement.removeEventListener("pointerleave", leaveSoon);
    resizes.disconnect();
    video = undefined;
  }

  // Panel

  function openPanel(target, site) {
    if (document.activeElement !== host) focusedBefore = document.activeElement;
    clearTimeout(timer);
    button = undefined;
    panel = new Panel(target, {
      site,
      close: closePanel,
      changed(what) {
        if (what !== "grown") shownAt = performance.now();
        if (what === "done") timer = setTimeout(closeUnlessUsed, DONE_MS);
      },
    });
    const box = document.createElement("div");
    box.className = "frame";
    box.append(panel.element);
    corner ??= CORNERS[0];
    show([panel.style, box]);
    addEventListener("scroll", follow, { capture: true, passive: true });
    addEventListener("resize", follow, { passive: true });
    panel.focus();
  }

  function closeUnlessUsed() {
    if (!panel) return;
    if (host.matches(":hover")) timer = setTimeout(closeUnlessUsed, DONE_MS);
    else closePanel();
  }

  function closePanel() {
    if (!panel) return;
    const hadFocus = root.activeElement;
    panel.disconnect();
    panel = undefined;
    leave();
    if (hadFocus && focusedBefore?.isConnected) focusedBefore.focus({ preventScroll: true });
  }

  function press(node) {
    if (performance.now() - shownAt < READ_MS && panel) return;
    if (panel) panel.press(node);
    else if (button && node?.closest?.(".button")) openPanel(describe(video), topSite());
  }

  /** The background knows the site of the tab; a frame only its own. */
  function topSite() {
    return window === window.top ? location.hostname.replace(/^www\./, "") : "this site";
  }

  /**
   * Every event of the mouse, keyboard and focus comes here before the page sees it. What belongs to the
   * button or panel goes no further, and what the page has made up does nothing.
   */
  function receive(event) {
    if (event.target !== host) {
      if (panel && event.type === "pointerdown" && event.isTrusted) closePanel();
      return;
    }
    const isByKeyboard = event.type === "click" && event.isTrusted && event.detail === 0;
    // Goes on to the element that has been activated, which only the browser knows.
    if (isByKeyboard) return;
    event.stopImmediatePropagation();
    if (!event.isTrusted) return;
    // Pressing the mouse takes the focus along, before the click.
    if (event.type === "pointerdown" && !panel) focusedBefore = document.activeElement;
    if (event.type === "click") press(root.elementFromPoint(event.clientX, event.clientY));
    if (event.type === "keydown") onKey(event);
  }

  function onKey(event) {
    const steps = { ArrowDown: 1, ArrowUp: -1 };
    if (event.key === "Escape") {
      // Or a dialog of the page would close, too.
      event.preventDefault();
      if (panel) closePanel();
      else hide();
    } else if (panel && event.key in steps) {
      event.preventDefault();
      panel.move(steps[event.key]);
    }
  }

  /** Without the watcher, when the button is switched off and the context menu asks for a panel. */
  const shield = { host: undefined };
  if (!watch) {
    for (const type of ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "keydown", "keypress", "keyup", "focusin"]) {
      addEventListener(type, (event) => shield.host && receive(event), { capture: true });
    }
  }

  document.addEventListener("fullscreenchange", () => {
    if (panel) {
      host.remove();
      show([...root.children].slice(1));
    } else hide();
  });

  /** `isForGood` if the page does not leave the element alone. */
  function retire(isForGood = false) {
    isOff = isOff || isForGood;
    if (isForGood) closePanel();
    leave();
  }

  chrome.runtime.onMessage.addListener((message, _, answer) => {
    if (message.type !== "ask") return;
    closePanel();
    leave();
    // The one that was clicked, so that the panel is next to it and asks for its post.
    video = message.videoSrc && [...document.querySelectorAll("video")].find((it) => it.currentSrc === message.videoSrc);
    openPanel(video ? describe(video) : { key: message.key, title: message.title });
    answer(true);
  });

  return { enter, retire };
})();

// Firefox wants to pass on the last value, which it cannot do with functions.
undefined;
