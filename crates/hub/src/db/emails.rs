//! Accounts' e-mail addresses: the confirmed one, one that's to take its
//! place, and the links sent out to confirm them, sign in, or delete the
//! account.
//!
//! An address becomes an account's in one step, once whoever has it
//! confirmed it and the change was agreed to: from the old address, or with
//! a passkey. Until then the old one stays, so an account that was activated
//! always is.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{
    Db, Error, Result, USER, User, add_column, delete_user, end_sessions, hashed, is_session_of,
    user_now, user_of,
};
use brickstead_common::auth;
use brickstead_common::protocol::PlayerId;

/// How long links to sign in or delete the account are good for, and those
/// to confirm something.
const QUICK_SECS: u64 = 15 * 60;
const CONFIRM_SECS: u64 = 24 * 60 * 60;
/// How long an account may wait to be activated before it's gone, and a change of address before it's off.
pub const PENDING_SECS: u64 = 7 * 24 * 60 * 60;

const SCHEMA: &str = "
CREATE UNIQUE INDEX IF NOT EXISTS users_email ON users (email);
CREATE TABLE IF NOT EXISTS pending_emails (
    user BLOB PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    email TEXT NOT NULL COLLATE NOCASE,
    agreed INTEGER NOT NULL,
    confirmed INTEGER NOT NULL DEFAULT 0,
    created INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS pending_emails_email ON pending_emails (email);
CREATE TABLE IF NOT EXISTS mail_links (
    token BLOB PRIMARY KEY,
    user BLOB NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    email TEXT NOT NULL COLLATE NOCASE,
    expires INTEGER NOT NULL
) STRICT;
";

/// The tables, and what `users` lacks where a hub up to 0.4.2 made it: whoever
/// has an account from then can go on playing.
pub(super) fn set_up(db: &Connection) -> anyhow::Result<()> {
    for (column, kind) in [
        ("email", "TEXT COLLATE NOCASE"),
        ("activated", "INTEGER NOT NULL DEFAULT 1"),
    ] {
        add_column(db, "users", column, kind)?;
    }
    db.execute_batch(SCHEMA)?;
    Ok(())
}

/// What a link is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    SignIn,
    /// The account's new address is the reader's.
    Confirm,
    /// The reader, at the old address, agrees to the new one.
    Agree,
    Delete,
}

impl Kind {
    const ALL: [Self; 4] = [Self::SignIn, Self::Confirm, Self::Agree, Self::Delete];

    fn secs(self) -> u64 {
        match self {
            Self::SignIn | Self::Delete => QUICK_SECS,
            Self::Confirm | Self::Agree => CONFIRM_SECS,
        }
    }
}

/// An address that's to be an account's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub email: String,
    /// From the old address, or with a passkey, if there's an old one.
    pub agreed: bool,
    pub confirmed: bool,
}

/// A link that can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub user: User,
    pub kind: Kind,
    /// The new address, for those about one; else the account's.
    pub email: String,
}

/// What using a link did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Used {
    SignIn,
    /// The account has its first address, and can get a name.
    Activated,
    /// The address was changed, from the one there was.
    Changed(Option<String>),
    /// The other address is still to be heard from.
    Waiting,
    Deleted,
}

const NO_LINK: Error = Error::Refused("that link was used already, or is too old: ask for another");
const IN_USE: Error = Error::Refused("that address belongs to another account");
const NO_CHANGE: Error = Error::Refused("there's no address waiting to be confirmed");

/// Drop what has waited too long. (Accounts made by hub 0.4.3 have a name
/// without being activated; it's free at once, as nobody met them.)
pub(super) fn purge(db: &Connection, now: u64) -> Result<()> {
    let before = now.saturating_sub(PENDING_SECS);
    db.execute("DELETE FROM mail_links WHERE expires <= ?1", [now])?;
    db.execute(
        "DELETE FROM users WHERE activated = 0 AND created < ?1",
        [before],
    )?;
    db.execute(
        "DELETE FROM pending_emails WHERE created < ?1
             AND user IN (SELECT id FROM users WHERE activated = 1)",
        [before],
    )?;
    Ok(())
}

fn pending_of(row: &Row) -> rusqlite::Result<Pending> {
    Ok(Pending {
        email: row.get(0)?,
        agreed: row.get(1)?,
        confirmed: row.get(2)?,
    })
}

fn pending(db: &Connection, user: &PlayerId) -> Result<Option<Pending>> {
    let mut q =
        db.prepare_cached("SELECT email, agreed, confirmed FROM pending_emails WHERE user = ?1")?;
    Ok(q.query_row([user], pending_of).optional()?)
}

/// Links about a change of address lead nowhere once that's another.
fn drop_change(db: &Connection, user: &PlayerId) -> Result<()> {
    db.execute("DELETE FROM pending_emails WHERE user = ?1", [user])?;
    db.execute(
        "DELETE FROM mail_links WHERE user = ?1 AND kind IN (?2, ?3)",
        params![user, Kind::Confirm as u8, Kind::Agree as u8],
    )?;
    Ok(())
}

pub(super) fn set_pending(
    db: &Connection,
    user: &PlayerId,
    email: &str,
    agreed: bool,
    now: u64,
) -> Result<()> {
    drop_change(db, user)?;
    db.execute(
        "INSERT INTO pending_emails (user, email, agreed, created) VALUES (?1, ?2, ?3, ?4)",
        params![user, email, agreed, now],
    )?;
    Ok(())
}

fn taken(db: &Connection, email: &str, user: &PlayerId) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM users WHERE email = ?1 AND id != ?2)",
        params![email, user],
        |r| r.get(0),
    )?)
}

/// Make the pending address `user`'s, if all have said yes. From then on only
/// the session `here`, where the link was opened, is still signed in.
fn settle(db: &Connection, user: &User, here: Option<&str>, now: u64) -> Result<Used> {
    let new = pending(db, &user.id)?.ok_or(NO_CHANGE)?;
    if !(new.agreed && new.confirmed) {
        return Ok(Used::Waiting);
    }
    if taken(db, &new.email, &user.id)? {
        return Err(IN_USE);
    }
    db.execute(
        "UPDATE users SET email = ?2, activated = 1 WHERE id = ?1",
        params![user.id, new.email],
    )?;
    drop_change(db, &user.id)?;
    // Links that went to the old address open nothing any more.
    db.execute("DELETE FROM mail_links WHERE user = ?1", [user.id])?;
    end_sessions(db, &user.id, here, now)?;
    if user.activated {
        return Ok(Used::Changed(user.email.clone()));
    }
    // Anyone can make an account with somebody else's address and wait for
    // them to activate it. Unless it's activated where it was made, what whoever
    // made it could get back in with goes.
    let made_here = match here {
        Some(token) => is_session_of(db, token, &user.id, now)?,
        None => false,
    };
    if !made_here {
        db.execute("DELETE FROM passkeys WHERE user = ?1", [user.id])?;
    }
    Ok(Used::Activated)
}

fn link(db: &Connection, token: &str, now: u64) -> Result<Link> {
    let q = format!(
        "SELECT {USER}, l.kind, l.email FROM mail_links l JOIN users u ON u.id = l.user
         WHERE l.token = ?1 AND l.expires > ?2"
    );
    let found = db
        .query_row(&q, params![hashed(token), now], |r| {
            Ok((user_of(r)?, r.get::<_, u8>(5)?, r.get(6)?))
        })
        .optional()?;
    let (user, kind, email) = found.ok_or(NO_LINK)?;
    let kind = (Kind::ALL.into_iter())
        .find(|k| *k as u8 == kind)
        .ok_or(NO_LINK)?;
    Ok(Link { user, kind, email })
}

impl Db {
    /// Drop what has waited too long, though nobody asks for anything.
    pub fn tidy(&self, now: u64) -> Result<()> {
        purge(&self.0, now)
    }

    /// Whose confirmed address `email` is, or else the newest account waiting
    /// to be activated there.
    pub fn user_at(&self, email: &str) -> Result<Option<User>> {
        let confirmed = format!("SELECT {USER} FROM users u WHERE u.email = ?1");
        let waiting = format!(
            "SELECT {USER} FROM pending_emails p JOIN users u ON u.id = p.user
             WHERE p.email = ?1 AND u.activated = 0 ORDER BY u.created DESC, u.rowid DESC LIMIT 1"
        );
        for q in [confirmed, waiting] {
            let found = self.0.query_row(&q, [email], user_of).optional()?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Whether `email` is the confirmed address of an account other than
    /// `user`.
    pub fn email_taken(&self, email: &str, user: &PlayerId) -> Result<bool> {
        taken(&self.0, email, user)
    }

    pub fn pending_email(&self, user: &PlayerId) -> Result<Option<Pending>> {
        pending(&self.0, user)
    }

    /// Begin to change `user`'s address to `email`, instead of any other
    /// change under way; `agreed` if a passkey was used for it. One that was
    /// never confirmed has no say.
    pub fn change_email(
        &mut self,
        user: &PlayerId,
        email: &str,
        agreed: bool,
        now: u64,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        purge(&tx, now)?;
        let user = user_now(&tx, user)?;
        if (user.email.as_deref()).is_some_and(|old| old.eq_ignore_ascii_case(email)) {
            return Err(Error::Refused("that's your address already"));
        }
        if user.activated && user.email.is_none() && !agreed {
            return Err(Error::Refused("that takes one of your passkeys"));
        }
        set_pending(&tx, &user.id, email, agreed || !user.activated, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Leave `user`'s address as it is.
    pub fn keep_email(&mut self, user: &PlayerId) -> Result<()> {
        let tx = self.0.transaction()?;
        if !user_now(&tx, user)?.activated {
            return Err(Error::Refused("an account needs an address"));
        }
        drop_change(&tx, user)?;
        tx.commit()?;
        Ok(())
    }

    /// The token of a new link for `user`, about the address `email`.
    pub fn new_link(&self, user: &PlayerId, kind: Kind, email: &str, now: u64) -> Result<String> {
        purge(&self.0, now)?;
        super::still_there(&self.0, user)?;
        let token = auth::hex(&auth::random::<32>());
        self.0.execute(
            "INSERT INTO mail_links (token, user, kind, email, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![hashed(&token), user, kind as u8, email, now + kind.secs()],
        )?;
        Ok(token)
    }

    /// What the link with `token` is for. (Looking uses nothing up.)
    pub fn link(&self, token: &str, now: u64) -> Result<Link> {
        link(&self.0, token, now)
    }

    /// Do what the link with `token` is for, once. `here` is the session it's
    /// opened in, if there's one.
    pub fn use_link(&mut self, token: &str, here: Option<&str>, now: u64) -> Result<(Link, Used)> {
        let tx = self.0.transaction()?;
        purge(&tx, now)?;
        let link = link(&tx, token, now)?;
        tx.execute("DELETE FROM mail_links WHERE token = ?1", [hashed(token)])?;
        let user = &link.user;
        let used = match link.kind {
            Kind::SignIn | Kind::Delete
                if !(user.email.as_ref()).is_some_and(|e| e.eq_ignore_ascii_case(&link.email)) =>
            {
                return Err(NO_LINK);
            }
            Kind::SignIn => Used::SignIn,
            Kind::Delete => {
                delete_user(&tx, &user.id, now)?;
                Used::Deleted
            }
            Kind::Confirm | Kind::Agree => {
                let said = match link.kind {
                    Kind::Confirm => "confirmed",
                    _ => "agreed",
                };
                let n = tx.execute(
                    &format!("UPDATE pending_emails SET {said} = 1 WHERE user = ?1 AND email = ?2"),
                    params![user.id, link.email],
                )?;
                if n == 0 {
                    return Err(NO_CHANGE);
                }
                settle(&tx, user, here, now)?
            }
        };
        tx.commit()?;
        self.tell()?;
        Ok((link, used))
    }

    /// Have `name`'s account be as one from before there were addresses.
    #[cfg(test)]
    pub fn forget_email(&self, name: &str) {
        self.0
            .execute("UPDATE users SET email = NULL WHERE name = ?1", [name])
            .unwrap();
    }

    /// Have `user`'s account activated, with the address `email`.
    #[cfg(test)]
    pub fn activate(&mut self, user: &PlayerId, email: &str) {
        self.change_email(user, email, true, 1).unwrap();
        let token = self.new_link(user, Kind::Confirm, email, 1).unwrap();
        self.use_link(&token, None, 1).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn newcomer(db: &mut Db, email: &str, now: u64) -> User {
        let id = auth::new_account_id();
        db.register(&id, email, None, now).unwrap();
        db.user(&id).unwrap()
    }

    fn refused<T: std::fmt::Debug>(r: Result<T>) -> &'static str {
        match r {
            Err(Error::Refused(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_account_is_activated_by_the_link_sent_to_it() {
        let mut db = Db::in_memory();
        let ann = newcomer(&mut db, "ann@example.com", 10);
        assert!(!ann.activated && ann.email.is_none() && ann.name.is_empty());
        let no_game = db.add_device(&ann.id, &[1; 32], "desk", 10);
        assert!(refused(no_game).contains("activate"));
        let old = db
            .new_link(&ann.id, Kind::Confirm, "ann@example.com", 10)
            .unwrap();
        // She mistyped it: the link that went there is worth nothing.
        db.change_email(&ann.id, "anna@example.com", false, 11)
            .unwrap();
        refused(db.use_link(&old, None, 12));
        let token = db
            .new_link(&ann.id, Kind::Confirm, "anna@example.com", 11)
            .unwrap();
        assert_eq!(db.use_link(&token, None, 12).unwrap().1, Used::Activated);
        refused(db.use_link(&token, None, 12));
        let ann = db.user_at("ANNA@example.com").unwrap().unwrap();
        assert!(ann.activated);
        let nameless = db.add_device(&ann.id, &[1; 32], "desk", 13);
        assert!(refused(nameless).contains("choose a name"));
        db.rename(&ann, "Ann", 13).unwrap();
        // That was no change: there was none before.
        let ann = db.user_named("Ann").unwrap().unwrap();
        assert_eq!(ann.renamed, 0);
        db.add_device(&ann.id, &[1; 32], "desk", 13).unwrap();
    }

    /// In whichever order they're heard from, and activated all along.
    #[test]
    fn an_address_changes_once_both_have_said_yes() {
        for order in [[Kind::Confirm, Kind::Agree], [Kind::Agree, Kind::Confirm]] {
            let mut db = Db::in_memory();
            let ann = db.add_user("Ann");
            db.activate(&ann.id, "old@example.com");
            db.change_email(&ann.id, "new@example.com", false, 5)
                .unwrap();
            let sign_in = db
                .new_link(&ann.id, Kind::SignIn, "old@example.com", 5)
                .unwrap();
            let [first, second] =
                order.map(|k| db.new_link(&ann.id, k, "new@example.com", 5).unwrap());
            assert_eq!(db.use_link(&first, None, 6).unwrap().1, Used::Waiting);
            let now = db.user_named("Ann").unwrap().unwrap();
            assert_eq!(now.email.as_deref(), Some("old@example.com"));
            assert!(now.activated && db.user_at("new@example.com").unwrap().is_none());
            let (_, used) = db.use_link(&second, None, 6).unwrap();
            assert_eq!(used, Used::Changed(Some("old@example.com".into())));
            let now = db.user_at("new@example.com").unwrap().unwrap();
            assert!(now.activated && now.id == ann.id);
            assert!(db.user_at("old@example.com").unwrap().is_none());
            refused(db.use_link(&sign_in, None, 6));
        }
    }

    #[test]
    fn an_address_is_one_accounts() {
        let mut db = Db::in_memory();
        let ann = db.add_user("Ann");
        db.activate(&ann.id, "a@example.com");
        // Anyone can claim it's theirs, but not show it: she's who signs in.
        let bob = newcomer(&mut db, "A@example.com", 5);
        assert_eq!(db.user_at("a@example.com").unwrap().unwrap().id, ann.id);
        assert!(db.email_taken("a@EXAMPLE.com", &bob.id).unwrap());
        let token = db
            .new_link(&bob.id, Kind::Confirm, "A@example.com", 5)
            .unwrap();
        assert!(refused(db.use_link(&token, None, 6)).contains("another account"));
        assert!(!db.user(&bob.id).unwrap().activated);
    }

    #[test]
    fn nobody_has_a_name_before_an_address() {
        let mut db = Db::in_memory();
        let ann = newcomer(&mut db, "a@example.com", 10);
        assert!(refused(db.rename(&ann, "Ann", 10)).contains("activate"));
        assert!(db.name_free("Ann", 10).unwrap());
        // What stands there instead is nobody's name, and isn't kept either.
        assert!(
            db.user_named(&crate::db::no_name(&ann.id))
                .unwrap()
                .is_none()
        );
        db.delete_user(&ann.id, 10).unwrap();
        let q = "SELECT count(*) FROM gone_names";
        assert_eq!(db.0.query_row(q, [], |r| r.get::<_, u8>(0)).unwrap(), 0);
    }

    #[test]
    fn accounts_never_activated_go_after_a_week() {
        let mut db = Db::in_memory();
        let ann = newcomer(&mut db, "a@example.com", 10);
        let old = db.add_user("Old");
        db.change_email(&old.id, "o@example.com", true, 10).unwrap();
        db.tidy(10 + PENDING_SECS).unwrap();
        assert!(db.user(&ann.id).is_ok());
        db.tidy(11 + PENDING_SECS).unwrap();
        refused(db.user(&ann.id));
        assert!(db.user_named("Old").unwrap().unwrap().activated);
        assert_eq!(db.pending_email(&old.id).unwrap(), None);
    }

    #[test]
    fn an_account_without_an_address_takes_a_passkey_to_get_one() {
        let mut db = Db::in_memory();
        let ann = db.add_user("Ann");
        assert!(ann.activated && ann.email.is_none());
        let without = db.change_email(&ann.id, "a@example.com", false, 5);
        assert!(refused(without).contains("passkey"));
        db.change_email(&ann.id, "a@example.com", true, 5).unwrap();
        assert!(db.user_named("Ann").unwrap().unwrap().activated);
        db.keep_email(&ann.id).unwrap();
        assert_eq!(db.pending_email(&ann.id).unwrap(), None);
    }

    #[test]
    fn links_run_out() {
        let mut db = Db::in_memory();
        let ann = db.add_user("Ann");
        db.activate(&ann.id, "a@example.com");
        let link = |db: &Db| db.new_link(&ann.id, Kind::SignIn, "a@example.com", 100);
        let (late, token) = (link(&db).unwrap(), link(&db).unwrap());
        refused(db.use_link(&late, None, 100 + QUICK_SECS));
        refused(db.link(&token, 100 + QUICK_SECS));
        assert!(refused(db.use_link("junk", None, 100)).contains("link"));
    }
}
