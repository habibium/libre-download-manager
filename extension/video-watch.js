// Runs in every page while "Button on videos" is on. It only looks where the pointer is, and only if there
// is a video at all; the button and its panel are loaded once the pointer is over one.
if (!globalThis.ldmVideoWatch) {
  const LOOK_MS = 120;
  const SMALLEST = { width: 200, height: 112 };
  /**
   * Whatever covers a video belongs to its player, unless their common container is larger by more. An upright
   * video in a wide player takes less than a third of it.
   */
  const PLAYER_SHARE = 3.5;

  const shadowOf = (element) => {
    if (element.shadowRoot) return element.shadowRoot;
    try {
      return chrome.dom?.openOrClosedShadowRoot(element) ?? element.openOrClosedShadowRoot;
    } catch {
      return undefined;
    }
  };

  const isLarge = ({ width, height }) => width >= SMALLEST.width && height >= SMALLEST.height;
  const holds = (rect, { x, y }) => x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;

  /** All around an element, also through shadow roots. */
  function* containersOf(element) {
    for (let at = element; at; at = at.parentElement ?? at.getRootNode().host) yield at;
  }

  function belongsTo(video, cover) {
    const containers = new Set(containersOf(video));
    const covers = [...containersOf(cover)];
    const common = covers.find((element) => containers.has(element));
    // A dialog or menu that the browser shows on top of everything.
    if (covers.some((element) => element.matches(":modal, :popover-open") && !containers.has(element))) return false;
    if (!common || common === video) return common === video;
    if (common.matches(":fullscreen")) return true;
    const [outer, own] = [common, video].map((element) => element.getBoundingClientRect());
    return outer.width * outer.height <= own.width * own.height * PLAYER_SHARE;
  }

  function videoAt(point, root, cover) {
    const elements = root.elementsFromPoint(point.x, point.y);
    const top = cover ?? elements[0];
    if (!top) return undefined;
    // Not only those that were hit: players make their video transparent for the pointer.
    for (const video of root.querySelectorAll("video")) {
      const rect = video.getBoundingClientRect();
      if (isLarge(rect) && holds(rect, point) && isVisible(video) && belongsTo(video, top)) return video;
    }
    for (const element of elements) {
      const shadow = element.getRootNode() === root && shadowOf(element);
      const video = shadow && videoAt(point, shadow, element === top ? undefined : top);
      if (video) return video;
    }
    return undefined;
  }

  const isVisible = (video) => video.checkVisibility({ opacityProperty: true, visibilityProperty: true });

  const watch = {
    isOn: true,
    /** The element of the button and panel, while there is one, and who gets its events. */
    host: undefined,
    receive: undefined,
    videoAt: (point) => videoAt(point, document),
  };
  globalThis.ldmVideoWatch = watch;

  const videos = document.getElementsByTagName("video");
  let point;
  let timer;
  let loading;

  async function look() {
    timer = undefined;
    // Without an ID, the extension was updated or removed since the page was loaded.
    if (!chrome.runtime?.id) return stop();
    const video = watch.videoAt(point);
    if (!video) return;
    loading ??= chrome.runtime.sendMessage({ type: "video-here" }).catch(() => false);
    if (await loading) globalThis.ldmVideoOverlay?.enter(video, point);
    else stop();
  }

  function onPointer(event) {
    if (event.target === watch.host) return;
    if (videos.length === 0 && !event.composedPath().some((node) => node instanceof ShadowRoot)) return;
    point = { x: event.clientX, y: event.clientY };
    timer ??= setTimeout(look, LOOK_MS);
  }

  function start() {
    watch.isOn = true;
    loading = undefined;
    addEventListener("pointerover", onPointer, { capture: true, passive: true });
  }

  function stop() {
    watch.isOn = false;
    removeEventListener("pointerover", onPointer, { capture: true });
    globalThis.ldmVideoOverlay?.retire();
  }

  start();

  // First in line, as this runs before any script of the page: keys meant for the panel must not reach a
  // player, which would pause or take the focus back.
  watch.EVENTS = [
    ...["pointerdown", "pointerup", "mousedown", "mouseup", "click", "auxclick", "dblclick", "contextmenu"],
    ...["keydown", "keypress", "keyup", "focusin", "focus", "beforetoggle"],
  ];
  for (const type of watch.EVENTS) {
    addEventListener(type, (event) => watch.receive?.(event), { capture: true });
  }

  chrome.runtime.onMessage.addListener((message) => {
    if (message.type !== "video-button" || message.isOn === watch.isOn) return;
    if (message.isOn) start();
    else stop();
  });
}
