// The front page's big button gets the game for the system it's seen on,
// where there is one; else it goes to the list of them.
const agent = navigator.userAgent;
const system = /Android|iPhone|iPad|Mobile/.test(agent) ? null
  : /Windows/.test(agent) ? "windows"
  : /Mac OS X/.test(agent) && navigator.maxTouchPoints < 2 ? "macos" // (An iPad says it's a Mac.)
  : /Linux/.test(agent) && !/aarch64|arm/.test(agent) ? "linux"
  : null;
const card = document.querySelector(`[data-system="${system}"]`);
if (card) {
  const get = document.getElementById("get");
  get.textContent = `Download for ${card.querySelector("h3").textContent}`;
  get.href = card.querySelector("a").href;
}
