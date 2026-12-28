// The page to make an account. What's asked for after that is on the accounts'
// page.

import { $, attempt, call, fromHash } from "/shared.js";

/// What lets someone make an account while that's closed, from the address.
const invite = fromHash("invite");
/// The code of a game to let in afterwards.
const link = fromHash("link");

const toAccount = () => location.replace(`/account${link ? `#link=${encodeURIComponent(link)}` : ""}`);

$("register-form").addEventListener("submit", (e) => {
  e.preventDefault();
  attempt(async () => {
    await call("/api/register", {
      name: $("name").value,
      email: $("email").value,
      invite,
    });
    toAccount();
  });
});

attempt(async () => {
  const { open } = await call("/api/registration");
  $("register").hidden = !open && !invite;
  $("closed").hidden = open || !!invite;
  $("invited").hidden = open || !invite;
});
