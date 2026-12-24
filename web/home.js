// The front page's big button gets the game for the system it's seen on,
// where there is one; a phone plays in the browser; else it goes to the list
// of them.
const agent = navigator.userAgent;
const phone = /Android|iPhone|iPad|Mobile/.test(agent)
  || (/Mac OS X/.test(agent) && navigator.maxTouchPoints >= 2); // (An iPad says it's a Mac.)
const system = phone ? null
  : /Windows/.test(agent) ? "windows"
  : /Mac OS X/.test(agent) ? "macos"
  : /Linux/.test(agent) && !/aarch64|arm/.test(agent) ? "linux"
  : null;
const card = document.querySelector(`[data-system="${system}"]`);
const get = document.getElementById("get");
if (phone) {
  get.textContent = "Play in the browser";
  get.href = "/play";
} else if (card) {
  get.textContent = `Download for ${card.querySelector("h3").textContent}`;
  get.href = card.querySelector("a").href;
}
