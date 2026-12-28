// What the hub's pages have in common. Everything shown comes in as text,
// never as HTML.

export const $ = (id) => document.getElementById(id);

export async function call(path, body) {
  const response = await fetch(path, body === undefined ? {} : {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  // (A proxy that wants to see whether this is a browser answers with a page
  // of its own, and says all's well.)
  const answer = await response.json().catch(() => undefined);
  if (!response.ok || answer === undefined) {
    const error = new Error(answer?.error
      ?? (response.ok ? "please reload this page and try again" : `error ${response.status}`));
    error.status = response.status;
    throw error;
  }
  return answer;
}

export function say(text, kind = "good") {
  $("message").textContent = text;
  $("message").className = kind;
  $("message").hidden = !text;
}

/// Do `work`, saying what goes wrong; no second click meanwhile.
export async function attempt(work) {
  const buttons = [...document.querySelectorAll("button")];
  buttons.forEach((b) => { b.disabled = true; });
  say("");
  try {
    await work();
  } catch (e) {
    const cancelled = e.name === "NotAllowedError";
    const have = e.name === "InvalidStateError";
    // (The server says it as part of a sentence.)
    const said = e.message.charAt(0).toUpperCase() + e.message.slice(1);
    say(cancelled ? "That was cancelled, or took too long."
      : have ? "That device has a passkey for this account already."
      : said, "bad");
  } finally {
    buttons.forEach((b) => { b.disabled = false; });
  }
}

/// What's after the # in the address: codes and invites, which aren't sent to
/// the server with it.
export const fromHash = (what) => new URLSearchParams(location.hash.slice(1)).get(what);

/// The address without `what`.
export function forget(what) {
  const params = new URLSearchParams(location.hash.slice(1));
  params.delete(what);
  history.replaceState(null, "", location.pathname + (params.size ? `#${params}` : ""));
}
