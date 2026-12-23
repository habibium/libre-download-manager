// Firefox opens this page for magnet links once the user has chosen the extension for them. Any page
// can lead here without a click, so it asks first.
import { addMagnet } from "./magnets.js";

const LONGEST_NAME = 300;

const link = new URL(location.href).searchParams.get("link") ?? "";
const download = document.querySelector("#download");
const status = document.querySelector("#status");

function nameOf(magnet) {
  const query = new URLSearchParams(magnet.slice(magnet.indexOf("?") + 1));
  return (query.get("dn") || query.get("xt") || magnet).slice(0, LONGEST_NAME);
}

function leave() {
  if (history.length > 1) history.back();
  else window.close();
}

document.querySelector("#back").addEventListener("click", leave);

if (/^magnet:\?/i.test(link)) {
  document.querySelector("#name").textContent = nameOf(link);
} else {
  status.textContent = "This is not a magnet link.";
  download.disabled = true;
}

download.addEventListener("click", async () => {
  download.disabled = true;
  status.textContent = "";
  try {
    await addMagnet(link);
    leave();
  } catch (error) {
    status.textContent = error.message;
    download.disabled = false;
  }
});
