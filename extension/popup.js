import { hasWebsiteAccess, requestWebsiteAccess } from "./access.js";
import { callHost } from "./host.js";
import { hasSwitch } from "./magnets.js";
import { loadSettings, saveSettings } from "./settings.js";

const status = document.querySelector("#status");
const openButton = document.querySelector("#open");

async function showAccess() {
  document.querySelector("#access").hidden = await hasWebsiteAccess();
}

function showProblem(error) {
  status.textContent = error.message;
  status.classList.add("problem");
}

async function bindSwitches() {
  const settings = await loadSettings();
  document.querySelector("#magnets-row").hidden = !hasSwitch;
  const switches = [["#capture", "capture"], ["#skip-small", "skipSmall"], ["#magnets", "magnets"]];
  for (const [selector, key] of switches) {
    const input = document.querySelector(selector);
    input.checked = settings[key];
    input.disabled = false;
    input.addEventListener("change", () => saveSettings({ [key]: input.checked }));
  }
}

openButton.addEventListener("click", async () => {
  openButton.disabled = true;
  try {
    await callHost({ type: "open" });
    window.close();
  } catch (error) {
    showProblem(error);
    openButton.disabled = false;
  }
});

document.querySelector("#allow").addEventListener("click", () => requestWebsiteAccess().finally(showAccess));

showAccess();
bindSwitches();
callHost({ type: "ping" }).then(() => {
  status.textContent = "Connected";
}, showProblem);
