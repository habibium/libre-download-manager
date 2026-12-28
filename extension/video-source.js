// The address and title that belong to a video. Many sites show several on one page, and only the address
// of the post leads to the right one.
globalThis.ldmVideoSource ??= (() => {
  /**
   * `own` is where the page itself is the one of the video. `post` holds a video with its text, `link` leads to
   * it, and `keep` is the part of that address that matters.
   */
  const SITES = [
    {
      host: /(?:^|\.)(?:x|twitter)\.com$/,
      post: "article",
      link: 'a[href*="/status/"]:has(time), a[href*="/status/"]',
      keep: /^\/[^/]+\/status\/\d+/,
      text: '[data-testid="tweetText"]',
    },
    {
      host: /(?:^|\.)reddit\.com$/,
      post: "shreddit-post, .thing[data-permalink], article",
      attribute: ["permalink", "data-permalink"],
      link: 'a[href*="/comments/"]',
      keep: /^\/(?:r|user)\/[^/]+\/comments\/[^/]+(?:\/[^/]+)?/,
      text: "[slot=title], a.title, h1, h3",
    },
    {
      host: /(?:^|\.)instagram\.com$/,
      own: /^(?:\/[^/]+)?\/(?:p|reels?|tv)\/[^/]+/,
      post: "article",
      link: 'a[href*="/p/"], a[href*="/reel/"]',
      keep: /^(?:\/[^/]+)?\/(?:p|reels?|tv)\/[^/]+/,
      text: "h1",
    },
    {
      host: /(?:^|\.)facebook\.com$/,
      own: /^\/(?:reel\/|watch\/?$|[^/]+\/videos\/)/,
      post: '[role="article"], [data-pagelet^="FeedUnit"], [aria-posinset]',
      link: 'a[href*="/reel/"], a[href*="/videos/"], a[href*="/watch/?v="], a[href*="/watch?v="], a[href*="/posts/"], a[href*="story_fbid="]',
      query: ["v", "story_fbid", "id"],
      text: '[data-ad-preview="message"], [data-ad-comet-preview="message"]',
    },
    {
      host: /(?:^|\.)tiktok\.com$/,
      own: /^\/@[^/]+\/video\/\d+/,
      post: '[data-e2e="recommend-list-item-container"], article',
      find: (post) => {
        const player = post.querySelector('[id^="xgwrapper-"]')?.id.match(/\d{10,}$/)?.[0];
        const author = post.querySelector('a[href^="/@"]')?.getAttribute("href").match(/^\/@[^/?]+/)?.[0];
        return player && author && `${author}/video/${player}`;
      },
      link: 'a[href*="/video/"]',
      text: '[data-e2e="video-desc"]',
    },
    {
      host: /(?:^|\.)youtube(?:-nocookie)?\.com$/,
      own: /^\/(?:watch|shorts|live|embed|clip)/,
      post: "ytd-video-preview, ytd-channel-video-player-renderer, ytd-rich-item-renderer, ytd-video-renderer, yt-lockup-view-model",
      link: 'a[href*="/watch?v="], a[href*="/shorts/"]',
      query: ["v"],
      text: "#video-title, h3",
    },
    {
      host: /(?:^|\.)linkedin\.com$/,
      post: "[data-urn], [data-id^='urn:li:']",
      find: (post) => {
        const name = post.getAttribute("data-urn") ?? post.getAttribute("data-id");
        return /^urn:li:[a-zA-Z]+:\d+$/.test(name) && `/feed/update/${name}`;
      },
    },
    {
      host: /(?:^|\.)threads\.(?:net|com)$/,
      post: "[data-pressable-container]",
      link: 'a[href*="/post/"]:has(time), a[href*="/post/"]',
      keep: /^\/@[^/]+\/post\/[^/]+/,
    },
    {
      host: /(?:^|\.)bsky\.app$/,
      post: '[data-testid^="feedItem-by-"], [data-testid^="postThreadItem-by-"]',
      link: 'a[href*="/post/"]',
      keep: /^\/profile\/[^/]+\/post\/[^/]+/,
      text: '[data-testid="postText"]',
    },
    { host: /(?:^|\.)pinterest\.[a-z.]+$/, own: /^\/pin\//, post: '[data-test-id="pin"]', link: 'a[href*="/pin/"]' },
  ];

  /** For blogs, forums and the like: the date or heading of an article usually leads to it. */
  const OTHER_SITE = {
    post: 'article, [role="article"], .h-entry, .hentry, .status',
    link: 'a[rel~="bookmark"], a.u-url, a:has(> time), :is(h1, h2, h3) a[href]',
    text: "h1, h2, h3",
    isInList: true,
  };

  const LONGEST_TITLE = 200;
  const SMALLEST_AREA = 200 * 112;
  const MOST = 8;

  const shadowOf = (element) => {
    if (element.shadowRoot) return element.shadowRoot;
    try {
      return chrome.dom?.openOrClosedShadowRoot(element) ?? element.openOrClosedShadowRoot;
    } catch {
      return undefined;
    }
  };

  function* videosIn(root) {
    yield* root.querySelectorAll("video");
    for (const element of root.querySelectorAll("*")) {
      const shadow = shadowOf(element);
      if (shadow) yield* videosIn(shadow);
    }
  }

  /** Also through shadow roots, whose content knows nothing of what is around it. */
  function closest(node, selector) {
    for (let at = node; at; at = at.getRootNode().host) {
      const found = at.closest(selector);
      if (found) return found;
    }
    return undefined;
  }

  const shorten = (text) => text.replace(/\s+/g, " ").trim().slice(0, LONGEST_TITLE);

  // Without the number of unread messages in front.
  const pageTitle = () => shorten(document.title.replace(/^\(\d+\+?\)\s*/, "")) || location.hostname;

  /** A frame that was written by its page has no address of its own, and its <base> may name any site. */
  function pageAddress() {
    if (/^https?:/.test(location.href)) return location.href;
    return new URL(document.baseURI).origin === origin ? document.baseURI : origin;
  }

  function addressOf(post, { attribute = [], find, link, keep, query = [] }) {
    const named = attribute.map((name) => post.getAttribute(name)).find(Boolean) ?? find?.(post);
    const target = named || (link && post.querySelector(link)?.getAttribute("href"));
    if (!target || !URL.canParse(target, document.baseURI)) return undefined;
    const url = new URL(target, document.baseURI);
    if (url.origin !== location.origin) return undefined;
    const kept = keep ? url.pathname.match(keep)?.[0] : url.pathname;
    if (!kept) return undefined;
    const parameters = [...url.searchParams].filter(([name]) => query.includes(name));
    const search = parameters.length > 0 ? `?${new URLSearchParams(parameters)}` : "";
    return url.origin + kept + search;
  }

  function describe(video) {
    const own = { page: pageAddress(), title: pageTitle() };
    const src = [video.currentSrc, video.src].find((address) => /^https?:/.test(address));
    const site = SITES.find(({ host }) => host.test(location.hostname)) ?? OTHER_SITE;
    const post = !site.own?.test(location.pathname) && closest(video, site.post);
    // An article on its own page may well have a heading that leads elsewhere.
    const isAlone = site.isInList && post && document.querySelectorAll(site.post).length < 2;
    const page = post && !isAlone && addressOf(post, site);
    if (!page) return { ...own, src };
    const text = site.text && post.querySelector(site.text)?.textContent;
    return { page, title: shorten(text ?? "") || own.title, src };
  }

  const areaOf = (video) => {
    const { width, height } = video.getBoundingClientRect();
    return width * height;
  };

  /** Those of the page that are worth it, the largest first. */
  function describeAll() {
    const large = [...videosIn(document)].filter((video) => areaOf(video) >= SMALLEST_AREA);
    large.sort((a, b) => areaOf(b) - areaOf(a));
    return large.slice(0, MOST).map((video) => ({ ...describe(video), area: areaOf(video) }));
  }

  return { describe, describeAll, shadowOf };
})();

// Firefox wants to pass on the last value, which it cannot do with functions.
undefined;
