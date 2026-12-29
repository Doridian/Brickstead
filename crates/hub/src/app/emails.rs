//! Requests about e-mail: activating an account, signing in with a link,
//! changing the address; and what's written to people.
//!
//! What a link in a mail does takes a click on the page it opens, as some
//! mailboxes open links by themselves. Nobody's told whether an address has
//! an account, but whoever reads its mail.

use super::*;
use crate::db::emails::{Kind as For, Used};
use crate::mail::{self, Letter};

pub(super) const BAD_EMAIL: &str = "that isn't an e-mail address";
const NO_MAIL: &str = "this website can't send e-mail just now";

#[derive(Deserialize)]
pub(super) struct Address {
    email: String,
}

/// The token of a link in a mail.
#[derive(Deserialize)]
pub(super) struct Token {
    token: String,
}

/// What a link is for, to show before it's used.
#[derive(Serialize)]
pub(super) struct Shown {
    does: &'static str,
    /// Empty if it has none yet.
    name: String,
    email: String,
    /// Whether whoever looks at it is signed in to that account: else it may
    /// be someone else's doing.
    here: bool,
}

/// What using it did.
#[derive(Serialize)]
struct Done {
    done: &'static str,
}

/// An address that's to be an account's, as its page has it.
#[derive(Serialize)]
pub(super) struct Pending {
    email: String,
    agreed: bool,
    confirmed: bool,
}

/// What an account is called in a mail: some have no name yet.
fn called(user: &db::User) -> String {
    match user.name.as_str() {
        "" => "Brickstead account".into(),
        name => format!("Brickstead account {name}"),
    }
}

impl App {
    fn mailer(&self) -> Result<&mail::Mailer, Oops> {
        let none = || Oops(StatusCode::SERVICE_UNAVAILABLE, NO_MAIL.into());
        self.settings.mail.as_ref().ok_or_else(none)
    }

    /// Whether anyone can make an account: with no mail, nobody could
    /// activate it.
    pub(super) fn can_register(&self) -> Result<(), Oops> {
        self.mailer().map(|_| ())
    }

    fn write(&self, to: &str, subject: String, text: &str) -> Result<(), Oops> {
        self.mailer()?.send(Letter {
            to: to.into(),
            subject,
            text: format!("{text}\n\n-- \nBrickstead, {}\n", self.settings.origin),
        });
        Ok(())
    }

    /// Send `user` a link that does `kind`, about the address `email`.
    fn send_link(&self, user: &db::User, kind: For, email: &str) -> Result<(), Oops> {
        // (Before there's a link that goes nowhere.)
        self.mailer()?;
        let account = called(user);
        // Whose address it is already learns that, and nobody else.
        if kind == For::Confirm && self.db().email_taken(email, &user.id)? {
            let text = format!(
                "Somebody, maybe you, wants to use this e-mail address for a new Brickstead \
                 account, or another one. It has an account already, and can only have one.\n\n\
                 If that was you, sign in to yours with this address:\n\n{}{ACCOUNT_PAGE}\n\n\
                 If it wasn't, you needn't do anything.",
                self.settings.origin
            );
            return self.write(email, "Your address has a Brickstead account".into(), &text);
        }
        let token = self.db().new_link(&user.id, kind, email, hub::now())?;
        let link = format!("{}{ACCOUNT_PAGE}#mail={token}", self.settings.origin);
        let old = user.email.as_deref().unwrap_or_default();
        let (to, subject, text) = match kind {
            For::SignIn => (
                email,
                format!("Sign in to your {account}"),
                format!(
                    "Open this to sign in to your {account}. It works once, within 15 minutes:\n\n\
                     {link}\n\n\
                     If you didn't ask for it, ignore this, and don't pass the link on: it lets \
                     anyone in."
                ),
            ),
            For::Confirm if !user.activated => (
                email,
                format!("Activate your {account}"),
                format!(
                    "Welcome! Open this to activate your {account}. It works for a day:\n\n\
                     {link}\n\n\
                     If you didn't make one, ignore this, and it'll be gone in a week."
                ),
            ),
            For::Confirm => (
                email,
                format!("Confirm the new address of your {account}"),
                format!(
                    "Open this to use this e-mail address for your {account}. It works for a \
                     day:\n\n{link}\n\n\
                     If you didn't ask for it, ignore this."
                ),
            ),
            For::Agree => (
                old,
                format!("Change the address of your {account}?"),
                format!(
                    "Somebody signed in to your {account} wants to change its e-mail address to \
                     {email}.\n\nIf that's you, open this to agree. It works for a day:\n\n\
                     {link}\n\n\
                     If it isn't, don't: the address stays as it is. Sign in and remove what isn't \
                     yours there."
                ),
            ),
            For::Delete => (
                email,
                format!("Delete your {account}?"),
                format!(
                    "Open this to delete your {account}, for good. It works once, within 15 \
                     minutes:\n\n{link}\n\n\
                     If you didn't ask for it, ignore this, and the account stays."
                ),
            ),
        };
        self.write(to, subject, &text)
    }

    /// Send what a pending address still waits for.
    pub(super) fn send_pending(&self, user: &PlayerId) -> Result<(), Oops> {
        let (user, pending) = {
            let db = self.db();
            (db.user(user)?, db.pending_email(user)?)
        };
        let pending = pending.ok_or(bad("there's no address waiting to be confirmed"))?;
        if !pending.confirmed {
            self.send_link(&user, For::Confirm, &pending.email)?;
        }
        if !pending.agreed {
            self.send_link(&user, For::Agree, &pending.email)?;
        }
        Ok(())
    }

    /// Tell whoever `user`'s account belongs to, at the address `to`, of
    /// something done to it.
    pub(super) fn tell(&self, to: Option<&str>, user: &db::User, what: &str) {
        if let Some(to) = to
            && self.settings.mail.is_some()
        {
            let account = called(user);
            let text = format!(
                "{what} your {account}.\n\nIf that wasn't you, look at your account now:\n\n{}{ACCOUNT_PAGE}",
                self.settings.origin
            );
            // (It's done all the same if this can't be sent.)
            let _ = self.write(to, format!("Your {account}"), &text);
        }
    }

    pub(super) fn pending(&self, user: &PlayerId) -> Result<Option<Pending>, Oops> {
        Ok(self.db().pending_email(user)?.map(|p| Pending {
            email: p.email,
            agreed: p.agreed,
            confirmed: p.confirmed,
        }))
    }
}

/// Send a link to sign in with. The answer's the same whether there's an
/// account at that address or not.
pub(super) async fn login_mail(
    State(app): Shared,
    Json(Address { email }): Json<Address>,
) -> Answer<()> {
    if !mail::valid(&email) {
        return Err(bad(BAD_EMAIL));
    }
    app.mailer()?;
    let user = app.db().user_at(&email)?;
    match user {
        Some(user) if user.activated => app.send_link(&user, For::SignIn, &email)?,
        // Its mailbox is the way in to one that isn't activated, too.
        Some(user) => app.send_link(&user, For::Confirm, &email)?,
        None => {}
    }
    Ok(Json(()))
}

/// Change the address, which the old one is to agree to.
pub(super) async fn change(
    State(app): Shared,
    headers: HeaderMap,
    Json(Address { email }): Json<Address>,
) -> Answer<()> {
    let user = app.user(&headers)?;
    if !mail::valid(&email) {
        return Err(bad(BAD_EMAIL));
    }
    app.mailer()?;
    (app.db()).change_email(&user.id, &email, false, hub::now())?;
    app.send_pending(&user.id)?;
    Ok(Json(()))
}

/// Change it with a passkey, without the old one's leave.
pub(super) async fn change_start(
    State(app): Shared,
    headers: HeaderMap,
    Json(Address { email }): Json<Address>,
) -> Answer<Started<RequestChallengeResponse>> {
    let user = app.user(&headers)?;
    if !mail::valid(&email) {
        return Err(bad(BAD_EMAIL));
    }
    app.mailer()?;
    let (options, state) = app.ask_passkey(&user.id)?;
    let ceremony = app.start(Ceremony::Email {
        user: user.id,
        email,
        state,
    });
    Ok(Json(Started { ceremony, options }))
}

pub(super) async fn change_finish(
    State(app): Shared,
    headers: HeaderMap,
    Json(done): Json<Finished<PublicKeyCredential>>,
) -> Answer<()> {
    let who = app.user(&headers)?;
    let (email, state) = match app.finish(&done.ceremony)? {
        Ceremony::Email { user, email, state } if user == who.id => (email, state),
        _ => return Err(bad("that isn't what was started")),
    };
    app.passkey_used(&who.id, &done.credential, &state)?;
    (app.db()).change_email(&who.id, &email, true, hub::now())?;
    app.send_pending(&who.id)?;
    Ok(Json(()))
}

pub(super) async fn resend(State(app): Shared, headers: HeaderMap) -> Answer<()> {
    let user = app.user(&headers)?;
    app.send_pending(&user.id)?;
    Ok(Json(()))
}

pub(super) async fn keep(State(app): Shared, headers: HeaderMap) -> Answer<()> {
    let user = app.user(&headers)?;
    app.db().keep_email(&user.id)?;
    Ok(Json(()))
}

/// To delete an account without a passkey.
pub(super) async fn delete_mail(State(app): Shared, headers: HeaderMap) -> Answer<()> {
    let user = app.user(&headers)?;
    let email = (user.email.as_deref()).ok_or(bad("that takes one of your passkeys"))?;
    app.send_link(&user, For::Delete, email)?;
    Ok(Json(()))
}

pub(super) async fn link_shown(
    State(app): Shared,
    headers: HeaderMap,
    Json(Token { token }): Json<Token>,
) -> Answer<Shown> {
    let link = app.db().link(&token, hub::now())?;
    let here = app.user(&headers).is_ok_and(|u| u.id == link.user.id);
    Ok(Json(Shown {
        does: match link.kind {
            For::SignIn => "sign-in",
            For::Confirm if !link.user.activated => "activate",
            For::Confirm => "confirm",
            For::Agree => "agree",
            For::Delete => "delete",
        },
        name: link.user.name,
        email: link.email,
        here,
    }))
}

pub(super) async fn link_used(
    State(app): Shared,
    headers: HeaderMap,
    Json(Token { token }): Json<Token>,
) -> Result<Response, Oops> {
    let here = app.token(&headers);
    let (link, used) = app.db().use_link(&token, here, hub::now())?;
    let user = &link.user;
    let done = match &used {
        Used::SignIn => "signed-in",
        Used::Activated => {
            log::info!("an account was activated ({})", auth::uuid(&user.id));
            "activated"
        }
        Used::Changed(old) => {
            log::info!("an account has a new address ({})", auth::uuid(&user.id));
            let what = "Another e-mail address was set for";
            app.tell(old.as_deref(), user, what);
            "changed"
        }
        Used::Waiting => "waiting",
        Used::Deleted => {
            app.deleted(&user.id);
            "deleted"
        }
    };
    let answer = Json(Done { done });
    // Who reads the mail of a new account is who it belongs to.
    if matches!(used, Used::SignIn | Used::Activated) {
        let db = app.db();
        // (The new one takes its place in this browser.)
        if let Some(old) = here {
            db.end_session(old, hub::now())?;
        }
        let token = db.new_session(&user.id, hub::now())?;
        let cookie = app.cookie(&token, db::SESSION_SECS);
        return Ok(([(header::SET_COOKIE, cookie)], answer).into_response());
    }
    Ok(answer.into_response())
}
