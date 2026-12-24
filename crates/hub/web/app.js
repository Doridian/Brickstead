// The hub's website: making an account, signing in to it, and
// letting games in. Everything shown comes in as text, never as HTML.

const $ = (id) => document.getElementById(id);

async function call(path, body) {
  const response = await fetch(path, body === undefined ? {} : {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const answer = await response.json().catch(() => ({ error: `error ${response.status}` }));
  if (!response.ok) {
    const error = new Error(answer.error);
    error.status = response.status;
    throw error;
  }
  return answer;
}

function say(text, kind = "good") {
  $("message").textContent = text;
  $("message").className = kind;
  $("message").hidden = !text;
}

/// Do `work`, saying what goes wrong; no second click meanwhile.
async function attempt(work) {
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

function needPasskeys() {
  if (!window.PublicKeyCredential?.parseCreationOptionsFromJSON) {
    throw new Error("This browser can't use passkeys: try a newer one.");
  }
}

async function makePasskey(where, body) {
  needPasskeys();
  const { ceremony, options } = await call(`${where}/start`, body);
  const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey);
  const made = await navigator.credentials.create({ publicKey });
  await call(`${where}/finish`, { ceremony, credential: made.toJSON() });
}

async function usePasskey(where, body) {
  needPasskeys();
  const { ceremony, options } = await call(`${where}/start`, body);
  const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey);
  const used = await navigator.credentials.get({ publicKey });
  await call(`${where}/finish`, { ceremony, credential: used.toJSON() });
}

/// The code of a game that wants in, from the address it opened.
const linkCode = () => new URLSearchParams(location.hash.slice(1)).get("link");
/// What lets someone make an account while that's closed, from its address.
const inviteCode = () => new URLSearchParams(location.hash.slice(1)).get("invite");

function forget(what) {
  const params = new URLSearchParams(location.hash.slice(1));
  params.delete(what);
  history.replaceState(null, "", location.pathname + (params.size ? `#${params}` : ""));
}

const forgetLink = () => forget("link");

const day = (secs) => new Date(secs * 1000).toLocaleDateString();

function list(where, items, remove) {
  where.replaceChildren(...items.map((item) => {
    const li = document.createElement("li");
    const what = document.createElement("span");
    what.textContent = `${item.label}, added ${day(item.created)}, last used ${day(item.used)}`;
    li.append(what);
    if (remove) {
      const button = document.createElement("button");
      button.textContent = remove.label;
      button.className = "second";
      button.addEventListener("click", () => attempt(() => remove.act(item)));
      li.append(button);
    }
    return li;
  }));
}

async function show() {
  let me = null;
  try {
    me = await call("/api/me");
  } catch (e) {
    if (e.status !== 401) throw e;
  }
  const code = linkCode();
  let link = null;
  if (me && code) {
    try {
      link = await call(`/api/me/link/${encodeURIComponent(code)}`);
    } catch (e) {
      forgetLink();
      say(e.message, "bad");
    }
  }
  $("enter").hidden = !!me;
  $("link").hidden = !link;
  $("account").hidden = !me || !!link;
  $("deleting").hidden = true;
  $("enter-why").textContent = code ? "Sign in to let the game in." : "";
  if (!me) {
    const { open } = await call("/api/registration");
    const invited = !!inviteCode();
    $("register").hidden = !open && !invited;
    $("closed").hidden = open || invited;
    if (!open && invited && !code) {
      $("enter-why").textContent = "You're invited: choose a name and create your account.";
    }
  }
  if (link) {
    $("link-device").textContent = link.device;
    $("link-name").textContent = me.name;
    $("link-code").textContent = link.code;
  }
  if (me) {
    $("account-name").textContent = me.name;
    $("account-id").textContent = me.id;
    list($("devices"), me.devices, {
      label: "Sign out",
      act: async (item) => {
        await call("/api/me/device/remove", { id: item.id });
        await show();
      },
    });
    $("no-devices").hidden = me.devices.length > 0;
    list($("passkeys"), me.passkeys, me.passkeys.length > 1 && {
      label: "Remove",
      act: async (item) => {
        if (!confirm("Remove this passkey? You'll have to sign in again with another.")) return;
        await call("/api/me/passkey/remove", { id: item.id });
        await show();
      },
    });
    const wait = me.rename_from * 1000 > Date.now();
    $("rename-when").textContent = wait
      ? `It can be changed again from ${day(me.rename_from)}.`
      : "It can be changed once in 30 days. The old one stays yours for as long.";
  }
}

$("enter-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const name = $("enter-name").value;
  const register = e.submitter?.value === "register";
  attempt(async () => {
    if (register) {
      await makePasskey("/api/register", { name, invite: inviteCode() });
      forget("invite");
    } else {
      await usePasskey("/api/login", { name }).catch((e) => {
        if (e.status === 404) e.message += ". If you're new here, choose Create account.";
        throw e;
      });
    }
    await show();
    if (register && !linkCode()) say(`Welcome, ${name}! Your account is ready to play with.`);
  });
});

$("link-yes").addEventListener("click", () => attempt(async () => {
  await call(`/api/me/link/${encodeURIComponent(linkCode())}/approve`, {});
  forgetLink();
  await show();
  say("Done: go back to the game.");
}));

$("link-no").addEventListener("click", () => attempt(async () => {
  forgetLink();
  await show();
}));

$("add-passkey").addEventListener("click", () => attempt(async () => {
  await makePasskey("/api/me/passkey", {});
  await show();
  say("Passkey added.");
}));

$("rename-form").addEventListener("submit", (e) => {
  e.preventDefault();
  attempt(async () => {
    await call("/api/me/rename", { name: $("rename-name").value });
    $("rename-name").value = "";
    await show();
  });
});

$("logout").addEventListener("click", () => attempt(async () => {
  await call("/api/logout", {});
  await show();
}));

$("delete").addEventListener("click", () => attempt(async () => {
  const { open } = await call("/api/registration");
  $("delete-invite").hidden = open;
  $("delete-name").textContent = $("account-name").textContent;
  $("account").hidden = true;
  $("deleting").hidden = false;
  scrollTo(0, 0);
}));

$("delete-no").addEventListener("click", () => attempt(show));

$("delete-yes").addEventListener("click", () => attempt(async () => {
  await usePasskey("/api/me/delete", {});
  await show();
  say("Your account is deleted.");
}));

window.addEventListener("hashchange", () => attempt(show));
attempt(show);
