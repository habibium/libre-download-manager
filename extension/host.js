const HOST = "io.github.habibium.libre_download_manager";

// The host gives up after 10 s, and Chromium carries on with its own download after 15 s.
const TIMEOUT_MS = 12_000;
/** A little more than the host allows for looking at a page or adding many links. */
const SLOW_TIMEOUT_MS = 80_000;

/** The host takes 1 MiB, and there is a little more in a request than its links. */
const MOST_BYTES = 1_000_000;

/** As many links as fit into one request, because each has all cookies of its site with it. */
export function* inRequests(links) {
  const encoder = new TextEncoder();
  let [part, size] = [[], 0];
  for (const link of links) {
    const length = encoder.encode(JSON.stringify(link)).length + 1;
    if (part.length > 0 && size + length > MOST_BYTES) {
      yield part;
      [part, size] = [[], 0];
    }
    part.push(link);
    size += length;
  }
  if (part.length > 0) yield part;
}

/** The message can be shown to the user, and `code` tells what might help. */
export class HostError extends Error {
  constructor(message, code) {
    super(sentence(message));
    this.code = code;
  }
}

export function callHost(request) {
  return withTimeout(send(request));
}

/**
 * For what takes longer than a browser lets a quiet extension live: an open connection keeps it awake,
 * and closing that ends the search. `signal` does so.
 */
export function callSlowHost(request, signal) {
  return new Promise((resolve, reject) => {
    signal?.throwIfAborted();
    const port = chrome.runtime.connectNative(HOST);
    const finish = (settle, value) => {
      clearTimeout(timer);
      signal?.removeEventListener("abort", abort);
      port.disconnect();
      settle(value);
    };
    const abort = () => finish(reject, signal.reason);
    const timer = setTimeout(() => finish(reject, tooSlow()), SLOW_TIMEOUT_MS);
    signal?.addEventListener("abort", abort);
    port.onMessage.addListener((response) => {
      try {
        finish(resolve, unpack(response));
      } catch (error) {
        finish(reject, error);
      }
    });
    port.onDisconnect.addListener(() => finish(reject, explain(port.error ?? chrome.runtime.lastError)));
    port.postMessage(request);
  });
}

/** Resolves once the engine has accepted the download, with what `discardDownload` needs. */
export async function addDownload(download) {
  const answer = send({ type: "add", ...download });
  try {
    return await withTimeout(answer);
  } catch (error) {
    // By now the browser has gone on, so an acceptance that comes later is a duplicate.
    answer.then(discardDownload).catch(() => {});
    throw error;
  }
}

/**
 * Drops a download, including its file, that the browser has finished by itself. `known` ones are
 * torrents that the user had before.
 */
export async function discardDownload({ id, known }) {
  if (!known) await callHost({ type: "discard", id });
}

async function send(request) {
  let response;
  try {
    response = await chrome.runtime.sendNativeMessage(HOST, request);
  } catch (error) {
    throw explain(error);
  }
  return unpack(response);
}

function unpack(response) {
  if (response?.ok !== true) {
    throw new HostError(response?.error || "The app gave no usable answer.", response?.code);
  }
  return response;
}

function explain(error) {
  const text = error?.message ?? "";
  if (/not found|no such native application/i.test(text)) {
    return new HostError("The app is not installed for this browser.", "unreachable");
  }
  if (/forbidden/i.test(text)) {
    return new HostError("The app does not accept this copy of the extension.", "unreachable");
  }
  return new HostError("The app could not be started.", "unreachable");
}

function withTimeout(promise) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(tooSlow()), TIMEOUT_MS);
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}

function tooSlow() {
  return new HostError("The app did not answer in time.", "timeout");
}

/** The engine writes its messages for the middle of a sentence. */
export function sentence(message) {
  return message.charAt(0).toUpperCase() + message.slice(1);
}
