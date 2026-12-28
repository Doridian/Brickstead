// The accounts' page: signing in, looking after an account, letting games in,
// and what links in our mail do.

import { $, attempt, call, forget, fromHash, say } from "/shared.js";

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

/// Show again whose account this is, as adding a passkey takes. Whether that's
/// done: without a passkey it takes a link we send.
async function prove({ fresh, passkeys, email }) {
  if (fresh) return true;
  if (passkeys.length) {
    await usePasskey("/api/me/prove", {});
    return true;
  }
  await call("/api/login/mail", { email });
  say(`To be sure it's you, we sent a link to ${email}. Sign in with it, then add the passkey.`);
  return false;
}

/// The code of a game that wants in, from the address it opened.
const linkCode = () => fromHash("link");
/// The token of a link in a mail.
const mailToken = () => fromHash("mail");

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

async function whoAmI() {
  try {
    return await call("/api/me");
  } catch (e) {
    if (e.status !== 401) throw e;
    return null;
  }
}

/// What the page shows of the account, to tell when that has changed.
let shown = null;

/// An account may have no name yet.
const account = ({ name }) => (name ? `the account ${name}` : "your account");

/// What a link in a mail does, as asked before it does it, and said after.
const MAIL_ASKS = {
  "sign-in": ["Sign in?", (l) => `You'll be signed in to ${account(l)} here.`, "Sign in"],
  activate: ["Activate your account?", (l) => `Its address will be ${l.email}.${l.here ? ""
    : " It was made in another browser, which is signed out, and passkeys added there are removed."}`,
  "Activate"],
  confirm: ["Use this address?",
    (l) => `${l.email} will be the address of ${account(l)}.`, "Confirm"],
  agree: ["Change the address?",
    (l) => `The address of ${account(l)} will be ${l.email}, and this one no longer.`, "Agree"],
  delete: ["Delete the account?",
    (l) => `This deletes ${account(l)} for good. It can't be undone.`, "Delete my account"],
};
const MAIL_DONE = {
  "signed-in": "You're signed in.",
  activated: "Your account is activated.",
  changed: "The address was changed. Other browsers are signed out.",
  waiting: "Thank you. The address changes once the other one has said yes, too.",
  deleted: "The account is deleted.",
};

/// Ask about the link the page was opened with; whether there was one.
async function showMail() {
  const token = mailToken();
  if (!token) return false;
  let link;
  try {
    link = await call("/api/mail/show", { token });
  } catch (e) {
    forget("mail");
    throw e;
  }
  const [title, text, yes] = MAIL_ASKS[link.does];
  $("mail-title").textContent = title;
  $("mail-text").textContent = text(link);
  $("mail-yes").textContent = yes;
  $("mail-yes").className = link.does === "delete" ? "danger" : "";
  for (const id of ["enter", "link", "account", "deleting"]) $(id).hidden = true;
  $("mail").hidden = false;
  return true;
}

function showEmail(me) {
  const { email, activated, pending, passkeys } = me;
  $("activate").hidden = activated;
  $("activate-email").textContent = pending?.email ?? "";
  $("email-now").textContent = email ?? (activated ? "None yet" : pending?.email ?? "");
  $("email-none").hidden = !activated || !!email;
  const changing = activated && pending;
  $("email-pending").hidden = !changing;
  if (changing) {
    const from = [!pending.confirmed && pending.email, !pending.agreed && email].filter(Boolean);
    $("email-waits").textContent =
      `It will be ${pending.email}. Open the link we sent to ${from.join(", and the one to ")}.`;
  }
  // The old address or a passkey has to agree; one never confirmed doesn't.
  $("email-mail").hidden = activated && !email;
  $("email-mail").textContent = activated ? "Change by e-mail" : "Change";
  $("email-passkey").hidden = !activated || !passkeys.length;
  $("email-how").hidden = !activated;
}

async function show() {
  $("mail").hidden = true;
  if (await showMail()) return;
  const me = await whoAmI();
  shown = JSON.stringify(me);
  const code = linkCode();
  let link = null;
  if (me?.activated && me.name && code) {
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
  $("to-register").href = "/register" + (code ? `#link=${encodeURIComponent(code)}` : "");
  if (!me) {
    const { open } = await call("/api/registration");
    $("register").hidden = !open;
    $("closed").hidden = open;
  }
  if (link) {
    $("link-device").textContent = link.device;
    $("link-name").textContent = me.name;
    $("link-code").textContent = link.code;
  }
  if (me) {
    $("account-name").textContent = me.name || "Your account";
    const nameless = me.activated && !me.name;
    $("choose-form").hidden = !nameless;
    $("rename").hidden = !me.activated || nameless;
    $("account-id").textContent = me.id;
    list($("devices"), me.devices, {
      label: "Sign out",
      act: async (item) => {
        await call("/api/me/device/remove", { id: item.id });
        await show();
      },
    });
    $("no-devices").hidden = me.devices.length > 0;
    $("elsewhere").hidden = !me.elsewhere;
    $("elsewhere-many").textContent = me.elsewhere === 1 ? "One other browser is"
      : `${me.elsewhere} other browsers are`;
    $("play").hidden = !me.activated || nameless;
    showEmail(me);
    $("no-passkeys").hidden = me.passkeys.length > 0;
    // Without an address the last is the only way in.
    const removable = me.passkeys.length > 1 || me.email || !me.activated;
    list($("passkeys"), me.passkeys, removable && {
      label: "Remove",
      act: async (item) => {
        if (!confirm("Remove this passkey? You'll have to sign in again.")) return;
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
  attempt(async () => {
    await usePasskey("/api/login", { name: $("enter-name").value });
    await show();
  });
});

$("mail-form").addEventListener("submit", (e) => {
  e.preventDefault();
  attempt(async () => {
    const email = $("enter-email").value;
    await call("/api/login/mail", { email });
    say(`If ${email} has an account, a link to sign in is on its way there.`);
  });
});

$("mail-yes").addEventListener("click", () => attempt(async () => {
  const token = mailToken();
  forget("mail");
  const { done } = await call("/api/mail/use", { token });
  await show();
  say(MAIL_DONE[done]);
}));

$("mail-no").addEventListener("click", () => attempt(async () => {
  forget("mail");
  await show();
}));

$("email-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const email = $("email-new").value;
  const passkey = e.submitter?.value === "passkey";
  attempt(async () => {
    if (passkey) await usePasskey("/api/me/email/passkey", { email });
    else await call("/api/me/email", { email });
    $("email-new").value = "";
    await show();
    say("Look at your e-mail: there's a link to open.");
  });
});

for (const button of document.querySelectorAll(".resend")) {
  button.addEventListener("click", () => attempt(async () => {
    await call("/api/me/email/resend", {});
    say("Sent again. If it doesn't come, look among the spam too.");
  }));
}

$("email-keep").addEventListener("click", () => attempt(async () => {
  await call("/api/me/email/keep", {});
  await show();
}));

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
  if (!await prove(await call("/api/me"))) return;
  await makePasskey("/api/me/passkey", {});
  await show();
  say("Passkey added.");
}));

$("choose-form").addEventListener("submit", (e) => {
  e.preventDefault();
  attempt(async () => {
    const name = $("choose-name").value;
    await call("/api/me/rename", { name });
    await show();
    if (!linkCode()) say(`Welcome, ${name}! Your account is ready to play with.`);
  });
});

$("rename-form").addEventListener("submit", (e) => {
  e.preventDefault();
  attempt(async () => {
    await call("/api/me/rename", { name: $("rename-name").value });
    $("rename-name").value = "";
    await show();
  });
});

$("end-others").addEventListener("click", () => attempt(async () => {
  await call("/api/me/sessions/end", {});
  await show();
  say("Signed out everywhere else.");
}));

$("logout").addEventListener("click", () => attempt(async () => {
  await call("/api/logout", {});
  await show();
}));

$("delete").addEventListener("click", () => attempt(async () => {
  const { open } = await call("/api/registration");
  $("delete-invite").hidden = open;
  const { name, email, passkeys } = JSON.parse(shown);
  $("delete-name").textContent = name || "your account";
  $("delete-held").hidden = !name;
  $("delete-yes").hidden = !passkeys.length;
  $("delete-mail").hidden = !email;
  $("delete-how").textContent = !passkeys.length && !email
    ? "You needn't do anything: an account that isn't activated is gone after a week."
    : "To delete it, use one of its passkeys once more, or a link we send you.";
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

$("delete-mail").addEventListener("click", () => attempt(async () => {
  await call("/api/me/delete/mail", {});
  await show();
  say("Look at your e-mail: there's a link that deletes your account.");
}));

/// The link in a mail may be opened elsewhere: see whether it was, while
/// there's one to wait for.
async function look() {
  const me = shown && JSON.parse(shown);
  if (!me?.pending || document.hidden || $("account").hidden) return;
  const now = await whoAmI();
  // (That it's been a while since signing in is nothing to show.)
  if (now) now.fresh = me.fresh;
  if (JSON.stringify(now) === shown || $("account").hidden) return;
  await show();
  if (!now) say("You're signed out here. If you opened the link elsewhere, sign in again.");
  else if (!me.activated && now.activated) say(MAIL_DONE.activated);
}
setInterval(() => look().catch(() => {}), 5000);

window.addEventListener("hashchange", () => attempt(show));
// Invites from hubs up to 0.4.2 lead here.
if (fromHash("invite")) location.replace(`/register${location.hash}`);
else attempt(show);
