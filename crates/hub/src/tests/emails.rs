//! Accounts and their e-mail: activating, signing in, changing the address.

use super::*;

fn sign_up(ann: &mut Visitor, email: &str) {
    ann.post::<()>("/api/register", json!({"email": email}))
        .unwrap();
}

/// What `/api/me` says.
fn me(who: &mut Visitor) -> Value {
    who.get("/api/me").unwrap()
}

#[test]
fn an_account_is_looked_after_but_not_played_with_until_activated() {
    let site = site();
    let mut ann = Visitor::new(&site);
    let nonsense = json!({"email": "ann"});
    assert!(ann.post::<()>("/api/register", nonsense).is_err());
    sign_up(&mut ann, "a@example.com");
    let first = me(&mut ann);
    assert_eq!(
        (&first["activated"], &first["email"]),
        (&json!(false), &Value::Null)
    );
    assert_eq!(first["pending"]["email"], "a@example.com");

    // A passkey goes; a name doesn't, so nobody keeps it from others.
    ann.make_passkey("/api/me/passkey", json!({})).unwrap();
    let name = json!({"name": "Ann"});
    let early = ann.post::<()>("/api/me/rename", name.clone());
    assert!(early.unwrap_err().contains("activate"));

    // No game, neither here nor elsewhere, and nobody knows of her.
    let game = Identity::generate();
    let ask = json!(Signed::new(&game, &site.url, paths::SITE_ACCOUNT, &()));
    assert_eq!(
        ann.post(paths::SITE_ACCOUNT, ask.clone()),
        Ok(None::<Account>)
    );
    let device = "desk".into();
    let start = Signed::new(&game, &site.url, paths::LINK, &LinkStart { device });
    let link: Link = http::post(&site.url, paths::LINK, &start).unwrap();
    let approve = format!("/api/me/link/{}/approve", link.code);
    let refused = ann.post::<()>(&approve, json!({}));
    assert!(refused.unwrap_err().contains("activate"));
    assert_eq!(http::user(&site.url, "Ann").unwrap(), None);

    // The mail's sent again, to another address if she likes.
    ann.post::<()>("/api/me/email/resend", json!({})).unwrap();
    let old = site.token("a@example.com");
    ann.post::<()>("/api/me/email", json!({"email": "b@example.com"}))
        .unwrap();
    assert!(
        ann.post::<Value>("/api/mail/use", json!({"token": old}))
            .is_err()
    );
    // Looking at the link doesn't use it; it signs in where it's opened.
    let mut phone = Visitor::new(&site);
    let token = json!({"token": site.token("b@example.com")});
    let shown: Value = phone.post("/api/mail/show", token).unwrap();
    assert_eq!(
        (&shown["does"], &shown["here"]),
        (&json!("activate"), &json!(false))
    );
    // (Here where it was made.)
    assert_eq!(ann.use_mail("b@example.com").unwrap(), "activated");
    assert_eq!(me(&mut ann)["email"], "b@example.com");
    assert_eq!(me(&mut ann)["passkeys"].as_array().unwrap().len(), 1);
    // Then she chooses a name, and that's all.
    let nameless = ann.post::<()>(&approve, json!({}));
    assert!(nameless.unwrap_err().contains("choose a name"));
    let none = ann.post::<Option<Account>>(paths::SITE_ACCOUNT, ask.clone());
    assert_eq!(none, Ok(None));
    ann.post::<()>("/api/me/rename", name).unwrap();
    ann.post::<()>(&approve, json!({})).unwrap();
    ann.post::<()>("/api/logout", json!({})).unwrap();
    ann.login("Ann").0.unwrap();
    assert!(
        ann.post::<Option<Account>>(paths::SITE_ACCOUNT, ask)
            .unwrap()
            .is_some()
    );
}

/// Someone makes an account with her address, adds a passkey, and waits for her
/// to activate it.
#[test]
fn who_made_an_account_with_anothers_address_is_out_once_its_activated() {
    let site = site();
    let mut eve = Visitor::new(&site);
    sign_up(&mut eve, "ann@example.com");
    eve.make_passkey("/api/me/passkey", json!({})).unwrap();
    // She's sent to it, too, as she signs in by mail.
    let mut ann = Visitor::new(&site);
    ann.post::<()>("/api/login/mail", json!({"email": "ann@example.com"}))
        .unwrap();
    assert_eq!(ann.use_mail("ann@example.com").unwrap(), "activated");
    assert!(eve.get::<Value>("/api/me").is_err(), "signed out");
    assert!(me(&mut ann)["passkeys"].as_array().unwrap().is_empty());
    ann.post::<()>("/api/me/rename", json!({"name": "Ann"}))
        .unwrap();
    let start = eve.post::<Value>("/api/login/start", json!({"name": "Ann"}));
    assert!(start.unwrap_err().contains("no passkey"));
}

/// Whoever has her cookie, say, can't let themselves in for good.
#[test]
fn a_passkey_takes_more_than_being_signed_in() {
    let site = site();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    let mut thief = Visitor::new(&site);
    thief.cookie = ann.cookie.clone();
    site.app.db().let_sessions_age();
    assert_eq!(me(&mut thief)["fresh"], false);
    let add = thief.make_passkey("/api/me/passkey", json!({}));
    assert!(add.unwrap_err().contains("sign in again"));
    assert!(
        thief
            .post::<Value>("/api/me/email/passkey/finish", json!({}))
            .is_err()
    );
    // One of hers will do, for a while and for that session only.
    let mut other = Visitor::new(&site);
    ann.post::<()>("/api/login/mail", json!({"email": "Ann@example.com"}))
        .unwrap();
    other.use_mail("Ann@example.com").unwrap();
    site.app.db().let_sessions_age();
    let done = ann.use_passkey("/api/me/prove", json!({}));
    ann.post::<()>("/api/me/prove/finish", done).unwrap();
    ann.passkeys = SoftPasskey::new(true);
    ann.make_passkey("/api/me/passkey", json!({})).unwrap();
    assert!(other.make_passkey("/api/me/passkey", json!({})).is_err());
    // And so will a link sent to her.
    ann.post::<()>("/api/login/mail", json!({"email": "Ann@example.com"}))
        .unwrap();
    other.use_mail("Ann@example.com").unwrap();
    other.make_passkey("/api/me/passkey", json!({})).unwrap();
    assert_eq!(me(&mut ann)["passkeys"].as_array().unwrap().len(), 3);
}

#[test]
fn one_signs_out_everywhere_else() {
    let site = site();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    // (The one she registered in ended as the link signed her in.)
    assert_eq!(me(&mut ann)["elsewhere"], 0);
    let first = ann.cookie.clone();
    ann.login("Ann").0.unwrap();
    assert_eq!(me(&mut ann)["elsewhere"], 1);
    let mut bob = Visitor::new(&site);
    bob.register("Bob").unwrap();
    ann.post::<()>("/api/me/sessions/end", json!({})).unwrap();
    assert_eq!(me(&mut ann)["elsewhere"], 0);
    assert_eq!(me(&mut bob)["name"], "Bob");
    ann.cookie = first;
    assert!(ann.get::<Value>("/api/me").is_err());
    let nobody = ann.post::<()>("/api/me/sessions/end", json!({}));
    assert!(nobody.is_err());
}

#[test]
fn one_signs_in_by_mail_and_nobody_learns_who_has_an_account() {
    let site = site();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    let sent = || site.letters.lock().unwrap().len();
    let before = sent();
    let mut other = Visitor::new(&site);
    let mut ask = |email: &str| other.post::<()>("/api/login/mail", json!({"email": email}));
    assert_eq!(ask("nobody@example.com"), Ok(()));
    assert_eq!(sent(), before);
    assert_eq!(ask("ann@EXAMPLE.com"), Ok(()));
    assert_eq!(other.use_mail("ann@EXAMPLE.com").unwrap(), "signed-in");
    assert_eq!(me(&mut other)["name"], "Ann");
    assert!(other.use_mail("ann@EXAMPLE.com").is_err(), "once");

    // Making one with her address looks like any other, but she's told, and
    // there's no link in it.
    let mut bob = Visitor::new(&site);
    sign_up(&mut bob, "Ann@example.com");
    assert_eq!(me(&mut bob)["activated"], false);
    let letters = site.letters.lock().unwrap();
    let last = letters.last().unwrap();
    assert!(last.subject.contains("has a Brickstead account"));
    assert!(!last.text.contains("#mail="));
}

#[test]
fn an_address_is_changed_from_both_or_with_a_passkey() {
    let site = site();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    let old = "Ann@example.com";
    let to = |email: &str| json!({"email": email});
    ann.post::<()>("/api/me/email", to("new@example.com"))
        .unwrap();
    let mut mailbox = Visitor::new(&site);
    assert_eq!(mailbox.use_mail("new@example.com").unwrap(), "waiting");
    assert!(
        mailbox.get::<Value>("/api/me").is_err(),
        "it isn't theirs yet"
    );
    let now = me(&mut ann);
    assert_eq!(
        (&now["email"], &now["activated"]),
        (&json!(old), &json!(true))
    );
    assert_eq!(mailbox.use_mail(old).unwrap(), "changed");
    // Whoever was signed in isn't any more: it may be why it was changed.
    assert!(ann.get::<Value>("/api/me").is_err());
    ann.login("Ann").0.unwrap();
    assert_eq!(me(&mut ann)["email"], "new@example.com");
    assert!(
        site.letters.lock().unwrap().last().unwrap().to == old,
        "told"
    );

    // With a passkey the old one isn't asked.
    let done = ann.use_passkey("/api/me/email/passkey", to("third@example.com"));
    let mut bob = Visitor::new(&site);
    bob.register("Bob").unwrap();
    let his = bob.post::<()>("/api/me/email/passkey/finish", done);
    assert!(his.is_err(), "only for who started it");
    let done = ann.use_passkey("/api/me/email/passkey", to("third@example.com"));
    ann.post::<()>("/api/me/email/passkey/finish", done)
        .unwrap();
    assert_eq!(me(&mut ann)["email"], "new@example.com");
    assert_eq!(ann.use_mail("third@example.com").unwrap(), "changed");

    // One can think better of it.
    ann.post::<()>("/api/me/email", to("fourth@example.com"))
        .unwrap();
    ann.post::<()>("/api/me/email/keep", json!({})).unwrap();
    assert!(ann.use_mail("fourth@example.com").is_err());
    assert_eq!(me(&mut ann)["email"], "third@example.com");
}

/// They have a passkey, and no address.
#[test]
fn accounts_from_before_play_on_and_can_add_an_address() {
    let site = site();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    site.app.db().forget_email("Ann");
    let game = Identity::generate();
    let ask = json!(Signed::new(&game, &site.url, paths::SITE_ACCOUNT, &()));
    let account = ann.post::<Option<Account>>(paths::SITE_ACCOUNT, ask);
    assert!(account.unwrap().is_some());
    // The passkey is the only way in, and what it takes.
    let only = json!({"id": me(&mut ann)["passkeys"][0]["id"]});
    let last = ann.post::<()>("/api/me/passkey/remove", only.clone());
    assert!(last.unwrap_err().contains("last passkey"));
    let to = json!({"email": "a@example.com"});
    let without = ann.post::<()>("/api/me/email", to.clone());
    assert!(without.unwrap_err().contains("passkey"));
    let done = ann.use_passkey("/api/me/email/passkey", to);
    ann.post::<()>("/api/me/email/passkey/finish", done)
        .unwrap();
    assert_eq!(me(&mut ann)["activated"], true);
    assert_eq!(ann.use_mail("a@example.com").unwrap(), "changed");
    ann.post::<()>("/api/me/passkey/remove", only).unwrap();
}

#[test]
fn an_account_without_a_passkey_is_deleted_by_mail() {
    let site = site();
    let mut ann = Visitor::new(&site);
    sign_up(&mut ann, "a@example.com");
    ann.use_mail("a@example.com").unwrap();
    let start = ann.post::<Value>("/api/me/delete/start", json!({}));
    assert!(start.unwrap_err().contains("no passkey"));
    ann.post::<()>("/api/me/delete/mail", json!({})).unwrap();
    assert_eq!(ann.use_mail("a@example.com").unwrap(), "deleted");
    assert!(ann.get::<Value>("/api/me").is_err());
    assert_eq!(site.app.db().left(), 0);
}

#[test]
fn without_mail_nobody_new_comes_in() {
    let site = site_that(Db::in_memory(), |s| s.mail = None);
    let mut ann = Visitor::new(&site);
    let body = json!({"email": "a@example.com"});
    let refused = ann.post::<()>("/api/register", body);
    assert!(refused.unwrap_err().contains("can't send e-mail"));
    assert_eq!(site.app.db().left(), 0);
}
