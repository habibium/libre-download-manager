// The choices for one video, in web pages as well as in the popup. Titles come from strangers and are only
// ever set as text. Whoever shows a panel passes on the clicks, because in a page not all of them count.
globalThis.ldmVideoPanel ??= (() => {
  const STYLE = `
    :host { color-scheme: light dark; }
    .panel {
      --background: light-dark(#ffffff, #242428);
      --text: light-dark(#1f1f23, #f2f2f4);
      --muted: light-dark(#5d5d66, #b4b4bd);
      --line: light-dark(#e2e2e7, #3a3a40);
      --button: light-dark(#ececf0, #3a3a40);
      --button-hover: light-dark(#e0e0e6, #47474e);
      --accent: light-dark(#26703a, #7ddc84);
      --on-accent: light-dark(#ffffff, #10321a);
      --problem: light-dark(#b3261e, #ff9c93);
      display: flex;
      flex-direction: column;
      box-sizing: border-box;
      max-block-size: inherit;
      background: var(--background);
      color: var(--text);
      font: 14px/1.4 system-ui, sans-serif;
      text-align: start;
    }
    [hidden] { display: none !important; }
    /* A title in another direction still begins where everything does. */
    [dir=auto] { text-align: -webkit-match-parent; text-align: match-parent; }
    header { display: flex; align-items: flex-start; gap: 4px; padding: 12px 8px 10px 16px; }
    :dir(rtl) header, header:dir(rtl) { padding: 12px 16px 10px 8px; }
    .about { flex: 1; min-inline-size: 0; }
    h2, p { margin: 0; }
    h2 {
      display: -webkit-box;
      overflow: hidden;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      font-size: 14px;
      font-weight: 600;
      overflow-wrap: anywhere;
    }
    .facts, .note { color: var(--muted); font-size: 13px; }
    .facts { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
    .main { overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; padding: 0 8px 8px; }
    .message { padding: 0 16px 8px; overflow-wrap: anywhere; }
    .main > .note, .more > .note { padding: 0 8px 8px; }
    .choice + .note { padding-block-start: 8px; }
    button {
      box-sizing: border-box;
      margin: 0;
      border: 0;
      border-radius: 8px;
      background: transparent;
      color: inherit;
      font: inherit;
      text-align: start;
      cursor: pointer;
    }
    button:hover { background: var(--button-hover); }
    button:active { opacity: 0.8; }
    button:disabled { opacity: 0.55; cursor: default; }
    button:disabled:hover { background: transparent; }
    button:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
    .icon { flex: none; display: grid; place-items: center; inline-size: 32px; block-size: 32px; color: var(--muted); }
    .icon svg { inline-size: 18px; block-size: 18px; }
    .choice {
      display: flex;
      align-items: baseline;
      justify-content: space-between;
      gap: 12px;
      inline-size: 100%;
      padding: 7px 8px;
    }
    .choice .size { flex: none; color: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
    .choice.first { background: var(--accent); color: var(--on-accent); font-weight: 600; }
    .choice.first:hover { background: color-mix(in srgb, var(--accent) 88%, var(--text)); }
    .choice.first:disabled { background: var(--accent); }
    .choice.first .size { color: inherit; font-weight: 400; }
    .choice.first:focus-visible { outline-color: var(--text); }
    .first + .choice { margin-block-start: 4px; }
    .more { margin-block-start: 6px; padding-block-start: 6px; border-block-start: 1px solid var(--line); }
    .waiting { display: flex; align-items: center; gap: 8px; padding: 7px 8px; color: var(--muted); font-size: 13px; }
    .waiting::before {
      content: "";
      flex: none;
      inline-size: 12px;
      block-size: 12px;
      border: 2px solid var(--line);
      border-block-start-color: var(--accent);
      border-radius: 50%;
      animation: turn 1s linear infinite;
    }
    @keyframes turn { to { rotate: 1turn; } }
    .done { display: flex; align-items: center; gap: 8px; padding: 2px 8px 10px; font-weight: 600; }
    .done svg { flex: none; inline-size: 20px; block-size: 20px; color: var(--accent); }
    .more > .note { padding-block-start: 6px; }
    .actions { display: flex; flex-wrap: wrap; gap: 8px; padding: 4px 8px 6px; }
    .action { padding: 6px 14px; background: var(--button); }
    .action.first { background: var(--accent); color: var(--on-accent); font-weight: 600; }
    .action.first:hover { background: color-mix(in srgb, var(--accent) 88%, var(--text)); }
    .action.first:focus-visible { outline-color: var(--text); }
    .menu { margin: 0 8px 8px; border: 1px solid var(--line); border-radius: 8px; padding: 4px; }
    .menu button { display: block; inline-size: 100%; padding: 6px 8px; }
    progress { display: block; inline-size: calc(100% - 16px); margin: 4px 8px 12px; accent-color: var(--accent); }
    footer { border-block-start: 1px solid var(--line); padding: 4px 8px; }
    footer button { inline-size: 100%; padding: 7px 8px; color: var(--muted); }
    @media (prefers-reduced-motion: reduce) { .waiting::before { animation-duration: 4s; } }
    @media (forced-colors: active) {
      button { border: 1px solid ButtonBorder; }
      .choice.first, .action.first { forced-color-adjust: none; background: Highlight; color: HighlightText; }
    }`;

  const ICONS = {
    close: "M5 5l10 10M15 5L5 15",
    more: "M4.5 10h.01M10 10h.01M15.5 10h.01",
    check: "M4 10.5l4 4 8-9",
  };

  /** Problems for which the message alone does not tell what helps. */
  const HELP = {
    "needs-login": "Log in on the site in this browser, then try again.",
    "no-video": "Play the video for a moment, then try again.",
    timeout: "The site may be slow. Try again in a moment.",
  };

  function create(name, { className, text, ...properties } = {}, ...children) {
    const element = document.createElement(name);
    if (className) element.className = className;
    if (text !== undefined) element.textContent = text;
    for (const [key, value] of Object.entries(properties)) element.setAttribute(key, value);
    element.append(...children.filter(Boolean));
    return element;
  }

  const waiting = (text) => create("p", { className: "waiting" }, create("span", { dir: "auto", text }));

  function icon(name) {
    const [svg, line] = ["svg", "path"].map((tag) => document.createElementNS("http://www.w3.org/2000/svg", tag));
    const attributes = { viewBox: "0 0 20 20", fill: "none", stroke: "currentColor", "aria-hidden": "true" };
    for (const [key, value] of Object.entries(attributes)) svg.setAttribute(key, value);
    svg.setAttribute("stroke-width", name === "more" ? 3 : 2);
    svg.setAttribute("stroke-linecap", "round");
    line.setAttribute("d", ICONS[name]);
    svg.append(line);
    return svg;
  }

  function formatSize(bytes) {
    if (!bytes) return "";
    const units = ["B", "kB", "MB", "GB", "TB"];
    const power = Math.min(Math.floor(Math.log10(bytes) / 3), units.length - 1);
    const value = bytes / 1000 ** power;
    return `${value.toLocaleString("en", { maximumFractionDigits: value < 100 && power > 1 ? 1 : 0 })}\u00a0${units[power]}`;
  }

  function formatDuration(seconds) {
    if (!seconds) return "";
    const [hours, minutes] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60];
    const two = (number) => String(number).padStart(2, "0");
    const end = two(Math.floor(seconds % 60));
    return hours > 0 ? `${hours}:${two(minutes)}:${end}` : `${minutes}:${end}`;
  }

  /** A space, if there is none, still takes a line. */
  const hostOf = (page) => (URL.canParse(page) ? new URL(page).hostname.replace(/^www\./, "") : "\u00a0");

  /** Without a height, the site has not told it, and there is only this one. */
  const qualityName = ({ height, fps, isHdr }) => height > 0 && `${height}p${fps > 30 ? fps : ""}${isHdr ? " HDR" : ""}`;

  const listNames = (names) => new Intl.ListFormat("en", { type: "conjunction" }).format(names);

  return class VideoPanel {
    #port;
    #actions = new WeakMap();
    #parts = {};
    #video;
    #choice;

    /**
     * `target` is what the background needs to know about the video, see `targetOf` there. `site` is where the
     * button can be hidden, if this belongs to one. `changed` hears of new content, of "grown" one that has
     * kept its place, and when all is "done".
     */
    constructor(target, { site, close, changed } = {}) {
      this.target = target;
      this.close = close;
      this.changed = changed;
      const title = create("h2", { id: "title", dir: "auto", text: target.title || "Video" });
      // Keeps the place of what comes later.
      const facts = create("p", { className: "facts", dir: "auto", text: hostOf(target.page) });
      const menuButton = site !== undefined && this.#button("icon", () => this.#toggleMenu(), icon("more"));
      if (menuButton) setAll(menuButton, { "aria-label": "Hide the button", "aria-expanded": "false" });
      const closing = close && this.#button("icon", close, icon("close"));
      if (closing) closing.setAttribute("aria-label", "Close");
      const header = create("header", {}, create("div", { className: "about" }, title, facts), menuButton, closing);
      const main = create("div", { className: "main" });
      const menu = create(
        "div",
        { className: "menu", hidden: "" },
        site && this.#button("", () => this.#say("hide"), `Hide the button on ${site}`),
        this.#button("", () => this.#say("hide", { everywhere: true }), "Hide the button on all sites"),
      );
      const openApp = this.#button("", () => this.#openApp(true), "More options in the app");
      const footer = create("footer", {}, openApp);
      const status = create("p", { role: "status", className: "message", dir: "auto", hidden: "" });
      this.#parts = { title, facts, menuButton, menu, main, status, footer };
      this.element = create(
        "div",
        { className: "panel", role: "dialog", "aria-labelledby": "title", dir: globalThis.ldmDirection },
        header,
        menu,
        status,
        main,
        footer,
      );
      this.style = create("style", { text: STYLE });
      this.#showChoices();
      this.#say("look");
    }

    /** Ends the search, unless something has been chosen. */
    disconnect() {
      this.#port?.disconnect();
      this.#port = undefined;
    }

    press(node) {
      const button = node?.closest?.("button");
      if (button && !button.disabled) this.#actions.get(button)?.();
    }

    /** Arrow keys go through the choices, like Tab. */
    move(step) {
      const buttons = [...this.element.querySelectorAll("button:not(:disabled)")].filter((it) => it.checkVisibility());
      const at = buttons.indexOf(this.element.getRootNode().activeElement);
      buttons.at((at + step) % buttons.length)?.focus();
    }

    focus() {
      (this.#parts.main.querySelector("button:not(:disabled)") ?? this.element.querySelector("button")).focus();
    }

    #connect() {
      this.#port = chrome.runtime.connect({ name: "video" });
      this.#port.onMessage.addListener((message) => this.#hear(message));
      this.#port.onDisconnect.addListener(() => {
        void chrome.runtime.lastError;
        this.#port = undefined;
      });
    }

    #say(type, more = {}) {
      try {
        // The browser may have stopped the background meanwhile, which then knows nothing of this panel.
        if (!this.#port) this.#connect();
        this.#port.postMessage({ type, ...this.target, ...more });
      } catch {
        this.#problem("The extension was updated. Load the page again.");
      }
    }

    #hear(message) {
      switch (message.type) {
        case "found":
          if (message.file) return this.#showFile(message);
          return message.isNews ? this.#askAboutList(message.video) : this.#showVideo(message.video);
        case "added":
          return this.#showAdded(message);
        case "problem":
          return message.code === "known" ? this.#askAgain() : this.#problem(message.message, message);
        case "needs-tools":
          return this.#askForTools(message);
        case "getting-tools":
          return this.#showProgress(message.progress);
        case "has-tools":
          return this.#choice ? this.#wait("Looking for the video…") : this.#showChoices();
        case "hidden":
          return this.#showHidden(message.site);
      }
    }

    #button(className, action, ...content) {
      const button = create("button", { type: "button", className }, ...content);
      this.#actions.set(button, action);
      return button;
    }

    #choiceButton(label, size, choice, isFirst) {
      const button = this.#button(
        isFirst ? "choice first" : "choice",
        () => this.#choose(choice),
        create("span", { dir: "auto", text: label }),
        create("span", { className: "size", dir: "auto", text: size }),
      );
      button.dataset.choice = [choice.format, choice.height].filter(Boolean).join("-");
      return button;
    }

    #actionButton(label, action, isFirst) {
      return this.#button(isFirst ? "action first" : "action", action, label);
    }

    /** `message` is read out by screen readers, `children` is what can be done now. */
    #show(message, ...children) {
      const { main, status } = this.#parts;
      const hadFocus = main.contains(this.element.getRootNode().activeElement);
      status.hidden = !message;
      status.textContent = message ?? "";
      main.replaceChildren(...children.filter(Boolean));
      if (hadFocus) this.focus();
      this.changed?.();
    }

    #showChoices(question) {
      this.#choice = undefined;
      const [best, sound] = [
        this.#choiceButton("Best quality", "", { format: "best" }, true),
        this.#choiceButton("Sound only", "", { format: "audio" }),
      ];
      const more = create("div", { className: "more" }, waiting("Looking for more…"));
      Object.assign(this.#parts, { best, sound, more });
      this.#show(question, best, sound, more);
      if (this.#video) this.#showVideo(this.#video);
    }

    /** Something was chosen before anybody knew that there are several. */
    #askAboutList(video) {
      this.#video = video;
      this.#showChoices(`This is a list with ${video.count === 1 ? "1 video" : `${video.count} videos`}. Download all of them?`);
    }

    /** What is there already stays at its place, because somebody may be about to click it. */
    #showVideo(video) {
      this.#video = video;
      const { title, facts, best, sound, more } = this.#parts;
      const { height } = title.getBoundingClientRect();
      if (height > 0) {
        title.style.minBlockSize = `${height}px`;
        title.style.webkitLineClamp = Math.max(1, Math.round(height / parseFloat(getComputedStyle(title).lineHeight)));
      }
      title.textContent = title.title = video.title || title.textContent;
      const count = video.count > 0 && `${video.count} ${video.count === 1 ? "video" : "videos"}`;
      const length = video.isLive ? "Live" : formatDuration(video.duration);
      facts.textContent = [count || length, video.author, video.site].filter(Boolean).join(" · ") || facts.textContent;

      if (video.count > 0) {
        best.firstChild.textContent = "All in the best quality";
        sound.firstChild.textContent = "Only the sound of all";
        more.replaceChildren(create("p", { className: "note", dir: "auto", text: "To choose some of them, use the app." }));
      } else {
        const [highest, ...others] = video.qualities;
        const size = (quality) => formatSize(quality?.size);
        if (highest) best.lastChild.textContent = [qualityName(highest), size(highest)].filter(Boolean).join(" · ");
        else best.hidden = true;
        sound.lastChild.textContent = formatSize(video.audioSize);
        const choices = others.map((quality) =>
          this.#choiceButton(qualityName(quality), size(quality), { format: "best", height: quality.height }));
        more.replaceChildren(...choices, this.#choiceButton("Sound only as MP3", "", { format: "mp3" }));
      }
      this.changed?.("grown");
    }

    #showFile({ file, isOnlyWhole }) {
      const size = create("p", { className: "note", dir: "auto", text: file });
      const button = this.#choiceButton("Download the file", "", { format: "best", wholeFile: true }, true);
      this.#show(isOnlyWhole ? "The sound alone cannot be fetched here, only the whole file." : undefined, button, size);
    }

    #choose(choice) {
      this.#choice = choice;
      this.#wait(this.#video || choice.wholeFile ? "Adding…" : "Looking for the video…");
      this.#say("choose", { ...choice, count: this.#video?.count });
    }

    #wait(text) {
      this.#show(undefined, waiting(text));
    }

    #showAdded({ added, known, failed }) {
      const several = added + (known ?? 0) + (failed ?? 0) > 1;
      const parts = [
        several ? `${added} added` : "Added",
        known > 0 && `${known} in the list already`,
        failed > 0 && `${failed} failed`,
      ];
      const done = create("p", { className: "done", role: "status" }, icon("check"), parts.filter(Boolean).join(", "));
      const actions = create("div", { className: "actions" }, this.#actionButton("Show downloads", () => this.#openApp(false)));
      this.#show(undefined, done, actions);
      this.#parts.footer.hidden = true;
      this.changed?.("done");
    }

    #askAgain() {
      const again = this.#actionButton("Download again", () => this.#choose({ ...this.#choice, again: true }), true);
      const back = this.#actionButton("Back", () => this.#showChoices());
      this.#show("Already in the list. Download again?", create("div", { className: "actions" }, again, back));
    }

    #askForTools({ isSupported, missing, size, hasFile }) {
      const file = hasFile && this.#actionButton("Download without them", () => this.#choose({ format: "best", wholeFile: true }));
      if (!isSupported) {
        this.#show("Videos of web pages cannot be fetched on this device.", create("div", { className: "actions" }, file));
        return;
      }
      const names = missing.length > 0 ? missing : ["yt-dlp", "FFmpeg"];
      const origin = names.length > 1
        ? "Both are free and come from their projects on GitHub"
        : "It is free and comes from its project on GitHub";
      const get = this.#actionButton("Get them", () => {
        this.#showProgress(undefined);
        this.#say("get-tools");
      }, true);
      if (names.length === 1) get.textContent = "Get it";
      this.#show(
        `Videos need ${listNames(names)}. ${origin}${size ? ` (${formatSize(size)})` : ""}.`,
        create("div", { className: "actions" }, get, file),
      );
    }

    #showProgress(progress) {
      const present = this.#parts.main.querySelector("progress");
      if (present) {
        if (progress !== undefined) present.value = progress;
        return;
      }
      this.#show("Getting the programs for videos…", create("progress", { "aria-label": "Progress" }));
    }

    #problem(message, { code, hasFile } = {}) {
      const help = HELP[code] && create("p", { className: "note", dir: "auto", text: HELP[code] });
      const again = this.#actionButton("Try again", () => {
        const choice = this.#choice;
        if (choice) return this.#choose(choice);
        this.#showChoices();
        this.#say("look");
      }, true);
      const file = hasFile && this.#actionButton("Download the file", () => this.#choose({ format: "best", wholeFile: true }));
      this.#show(/[.!?]$/.test(message) ? message : `${message}.`, help, create("div", { className: "actions" }, again, file));
    }

    #openApp(withVideo) {
      this.#say("open-app", { withVideo });
    }

    #toggleMenu() {
      const { menu, menuButton } = this.#parts;
      menu.hidden = !menu.hidden;
      menuButton.setAttribute("aria-expanded", String(!menu.hidden));
      if (!menu.hidden) menu.querySelector("button").focus();
    }

    #showHidden(site) {
      const { menu, menuButton, footer } = this.#parts;
      menu.hidden = menuButton.hidden = footer.hidden = true;
      this.#show(
        `The button stays away ${site ? `from ${site}` : "from all sites"}. The extension's icon brings it back.`,
        create("div", { className: "actions" }, this.close && this.#actionButton("OK", this.close)),
      );
    }
  };

  function setAll(element, attributes) {
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
  }
})();

// Firefox wants to pass on the last value, which it cannot do with functions.
undefined;
