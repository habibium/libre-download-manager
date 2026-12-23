const HOST = "io.github.habibium.libre_download_manager";

// The host gives up after 10 s, and Chromium carries on with its own download after 15 s.
const TIMEOUT_MS = 12_000;

/** Rejects with an error whose message can be shown to the user. */
export function callHost(request) {
  return withTimeout(send(request));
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
    throw new Error(explain(error));
  }
  if (response?.ok !== true) {
    throw new Error(response?.error || "The app gave no usable answer.");
  }
  return response;
}

function explain(error) {
  const text = error?.message ?? "";
  if (/not found|no such native application/i.test(text)) {
    return "The app is not installed for this browser.";
  }
  if (/forbidden/i.test(text)) {
    return "The app does not accept this copy of the extension.";
  }
  return "The app could not be started.";
}

function withTimeout(promise) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error("The app did not answer in time.")), TIMEOUT_MS);
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}
