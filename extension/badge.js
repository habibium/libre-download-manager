import { loadSettings } from "./settings.js";

const ACCEPTED_MS = 2_500;

export async function showState() {
  const { capture } = await loadSettings();
  await chrome.action.setBadgeBackgroundColor({ color: "#5e5c64" });
  await chrome.action.setBadgeText({ text: capture ? "" : "off" });
}

export async function showAccepted() {
  await chrome.action.setBadgeBackgroundColor({ color: "#2b7038" });
  await chrome.action.setBadgeText({ text: "↓" });
  setTimeout(showState, ACCEPTED_MS);
}
