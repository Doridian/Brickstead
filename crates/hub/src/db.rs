//! What the hub keeps, in SQLite: accounts, their passkeys, who's
//! signed in on the website, and the devices (keys) signed in to play.
//! Their e-mail addresses are in `db/emails.rs`.

use std::path::Path;

use brickstead_common::auth::{self, CERTIFICATE_SECS, Key};
use brickstead_common::hub::{Revoked, SignedOut};
use brickstead_common::protocol::PlayerId;
use rusqlite::{Connection, OptionalExtension, ToSql, Transaction, params};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use webauthn_rs::prelude::Passkey;

pub mod emails;

/// How long a sign-in on the website lasts, in seconds.
pub const SESSION_SECS: u64 = 30 * 24 * 60 * 60;
/// How long until a name can be changed again, and for how long after the
/// old one stays its owner's, so nobody poses as them. As long, nobody can
/// have the name of an account that was deleted.
pub const RENAME_SECS: u64 = 30 * 24 * 60 * 60;
/// How long an invite is good for.
pub const INVITE_SECS: u64 = 30 * 24 * 60 * 60;
/// Most devices and passkeys an account has.
pub const MAX_DEVICES: usize = 50;
pub const MAX_PASSKEYS: usize = 20;
/// Most sign-ins on the website an account has at once.
const MAX_SESSIONS: usize = 50;
/// How often it's noted that a device is in use, in seconds: only its day is
/// ever shown, and each time is a write to the disk.
const NOTED_EVERY: u64 = 60 * 60;
/// For how long after signing in a session may do what would let others in for
/// good, without another proof of whose it is: it could be a stolen one.
pub const FRESH_SECS: u64 = 10 * 60;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
    id BLOB PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created INTEGER NOT NULL,
    renamed INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE IF NOT EXISTS held_names (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    user BLOB NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    until INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS passkeys (
    id BLOB PRIMARY KEY,
    user BLOB NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    data TEXT NOT NULL,
    created INTEGER NOT NULL,
    used INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS sessions (
    token BLOB PRIMARY KEY,
    user BLOB NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS devices (
    key BLOB PRIMARY KEY,
    user BLOB NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    created INTEGER NOT NULL,
    used INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS invites (
    code BLOB PRIMARY KEY,
    expires INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS gone_names (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    until INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS revoked (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    key BLOB NOT NULL UNIQUE,
    until INTEGER NOT NULL
) STRICT;
";

/// What an account's row is read from, by [`user_of`].
const USER: &str = "u.id, u.name, u.renamed, u.email, u.activated";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub id: PlayerId,
    /// Empty until its owner has chosen one, which takes an address that was
    /// confirmed: so nobody keeps names from others with accounts they don't
    /// use.
    pub name: String,
    /// When the name was last changed (0 for never).
    pub renamed: u64,
    /// Its e-mail address, once confirmed.
    pub email: Option<String>,
    /// Whether its owner has confirmed an address. Those made before addresses
    /// were asked for count as if.
    pub activated: bool,
}

impl User {
    /// Whether it can be played with, and if not, what that takes.
    pub fn playable(&self) -> Result<()> {
        if !self.activated {
            Err(NOT_ACTIVATED)
        } else if self.name.is_empty() {
            Err(NO_NAME)
        } else {
            Ok(())
        }
    }
}

/// What an account without a name has in its place, as each has to have one
/// of its own there. (No name has a question mark.)
fn no_name(id: &PlayerId) -> String {
    format!("?{}", auth::uuid(id))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub key: Key,
    pub label: String,
    pub created: u64,
    pub used: u64,
}

pub struct StoredPasskey {
    pub id: Vec<u8>,
    pub created: u64,
    pub used: u64,
}

/// Why something couldn't be done: told to whoever asked, or our own
/// trouble.
#[derive(Debug)]
pub enum Error {
    Refused(&'static str),
    Broken(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Self::Broken(e.into())
    }
}

type Result<T> = std::result::Result<T, Error>;

/// The database, and the number of the last device signed out, for those who
/// wait for news of that.
pub struct Db(Connection, watch::Sender<u64>);

fn user_of(row: &rusqlite::Row) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        name: Some(row.get::<_, String>(1)?)
            .filter(|n| !n.starts_with('?'))
            .unwrap_or_default(),
        renamed: row.get(2)?,
        email: row.get(3)?,
        activated: row.get(4)?,
    })
}

/// Whether `user` (or someone new) can have `name`.
fn name_free(tx: &Transaction, name: &str, user: &PlayerId, now: u64) -> Result<bool> {
    let taken: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM users WHERE name = ?1 AND id != ?2)
             OR EXISTS (SELECT 1 FROM held_names WHERE name = ?1 AND user != ?2 AND until > ?3)
             OR EXISTS (SELECT 1 FROM gone_names WHERE name = ?1 AND until > ?3)",
        params![name, user, now],
        |r| r.get(0),
    )?;
    Ok(!taken)
}

/// The account `user` as it is by now: it may have changed, or been deleted,
/// since whatever goes on began.
fn user_now(db: &Connection, user: &PlayerId) -> Result<User> {
    let q = format!("SELECT {USER} FROM users u WHERE u.id = ?1");
    db.query_row(&q, [user], user_of).optional()?.ok_or(DELETED)
}

/// Whether there's (still) an account `user`: it may have been deleted since
/// whatever goes on began.
fn still_there(db: &Connection, user: &PlayerId) -> Result<()> {
    let there: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?1)",
        [user],
        |r| r.get(0),
    )?;
    if there { Ok(()) } else { Err(DELETED) }
}

fn add_passkey(tx: &Transaction, user: &PlayerId, passkey: &Passkey, now: u64) -> Result<()> {
    tx.execute(
        "INSERT INTO passkeys (id, user, data, created, used) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![
            passkey.cred_id().as_ref() as &[u8],
            user,
            serde_json::to_string(passkey)?,
            now
        ],
    )?;
    Ok(())
}

fn delete_user(tx: &Transaction, user: &PlayerId, now: u64) -> Result<()> {
    still_there(tx, user)?;
    tx.execute("DELETE FROM gone_names WHERE until <= ?1", [now])?;
    tx.execute(
        "INSERT OR REPLACE INTO gone_names (name, until)
             SELECT name, until FROM held_names WHERE user = ?1 AND until > ?2
             UNION ALL SELECT name, ?3 FROM users WHERE id = ?1 AND name NOT LIKE '?%'",
        params![user, now, now + RENAME_SECS],
    )?;
    end_sessions(tx, user, None, now)?;
    let keys = (tx.prepare("SELECT key FROM devices WHERE user = ?1")?)
        .query_map([user], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<Key>>>()?;
    for key in keys {
        revoke(tx, &key, now)?;
    }
    // (All else that's the account's goes with it: `ON DELETE CASCADE`.)
    tx.execute("DELETE FROM users WHERE id = ?1", [user])?;
    Ok(())
}

/// Give `table` the `column` it lacks where an older hub made it.
fn add_column(db: &Connection, table: &str, column: &str, kind: &str) -> anyhow::Result<()> {
    let there: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |r| r.get(0),
    )?;
    if !there {
        db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
    }
    Ok(())
}

/// Sign `user` out of the website everywhere, but for the session `but`.
fn end_sessions(db: &Connection, user: &PlayerId, but: Option<&str>, now: u64) -> Result<()> {
    let which = "user = ?1 AND token IS NOT ?2";
    drop_sessions(db, which, params![user, but.map(hashed)], now)
}

/// End the sessions that `which` says, and the games played in them, unless
/// those are the same account's in another that stays.
fn drop_sessions(db: &Connection, which: &str, with: &[&dyn ToSql], now: u64) -> Result<()> {
    let mut q = db.prepare(&format!(
        "SELECT DISTINCT user, game FROM sessions WHERE game IS NOT NULL AND {which}"
    ))?;
    let games = q
        .query_map(with, |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(PlayerId, Key)>>>()?;
    db.execute(&format!("DELETE FROM sessions WHERE {which}"), with)?;
    for (user, game) in games {
        let stays: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE user = ?1 AND game = ?2)",
            params![user, game],
            |r| r.get(0),
        )?;
        if !stays {
            revoke(db, &game, now)?;
        }
    }
    Ok(())
}

/// Until when certificates of `key` don't count, if it was signed out.
fn revoked_until(db: &Connection, key: &Key) -> Result<Option<u64>> {
    let q = "SELECT until FROM revoked WHERE key = ?1";
    Ok(db.query_row(q, [key], |r| r.get(0)).optional()?)
}

/// When a certificate made now for `key` is to run out: later than those that
/// don't count any more, even in the second they stopped to.
fn runs_out(db: &Connection, key: &Key, now: u64) -> Result<u64> {
    let after = revoked_until(db, key)?.map_or(0, |until| until + 1);
    Ok(after.max(now + CERTIFICATE_SECS))
}

/// The certificates there are of `key` count no more: servers are told.
fn revoke(db: &Connection, key: &Key, now: u64) -> Result<()> {
    let until = runs_out(db, key, now)?;
    // (Those that have all run out needn't be told of.)
    db.execute("DELETE FROM revoked WHERE until <= ?1", [now])?;
    db.execute(
        "INSERT OR REPLACE INTO revoked (key, until) VALUES (?1, ?2)",
        params![key, until],
    )?;
    Ok(())
}

/// The number of the last device signed out, whether it's still kept or not.
fn last_revoked(db: &Connection) -> Result<u64> {
    let q = "SELECT seq FROM sqlite_sequence WHERE name = 'revoked'";
    Ok(db.query_row(q, [], |r| r.get(0)).optional()?.unwrap_or(0))
}

/// Whether `token` is a session of `user`'s.
fn is_session_of(db: &Connection, token: &str, user: &PlayerId, now: u64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions WHERE token = ?1 AND user = ?2 AND expires > ?3)",
        params![hashed(token), user, now],
        |r| r.get(0),
    )?)
}

/// Tokens are kept hashed: reading the database signs nobody in.
fn hashed(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub const TAKEN: Error = Error::Refused("that name is taken");
const DELETED: Error = Error::Refused("that account was deleted");
const NO_NAME: Error = Error::Refused("choose a name for your account first");
const NOT_ACTIVATED: Error =
    Error::Refused("activate your account first, with the link in the e-mail we sent you");
pub const NOT_INVITED: Error =
    Error::Refused("new accounts need an invite, and that one is used up or too old");

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::set_up(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::set_up(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn set_up(db: Connection) -> anyhow::Result<Self> {
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        // What a deleted account had is written over, not only let go of.
        db.pragma_update(None, "secure_delete", true)?;
        db.execute_batch(SCHEMA)?;
        // (Those from hubs up to 0.4.4 count as proven long ago.)
        add_column(&db, "sessions", "proven", "INTEGER NOT NULL DEFAULT 0")?;
        // The key of the game played in that browser, once it was vouched for.
        add_column(&db, "sessions", "game", "BLOB")?;
        emails::set_up(&db)?;
        let last = last_revoked(&db).map_err(|err| anyhow::anyhow!("{err:?}"))?;
        Ok(Self(db, watch::Sender::new(last)))
    }

    pub fn user_named(&self, name: &str) -> Result<Option<User>> {
        if !auth::valid_name(name) {
            return Ok(None);
        }
        let q = format!("SELECT {USER} FROM users u WHERE u.name = ?1");
        let mut q = self.0.prepare_cached(&q)?;
        Ok(q.query_row([name], user_of).optional()?)
    }

    pub fn user(&self, id: &PlayerId) -> Result<User> {
        user_now(&self.0, id)
    }

    /// Whether someone new could take `name`.
    #[cfg(test)]
    pub fn name_free(&mut self, name: &str, now: u64) -> Result<bool> {
        let tx = self.0.transaction()?;
        name_free(&tx, name, &[0; 16], now)
    }

    /// A code that lets one person make an account while that's closed.
    pub fn new_invite(&self, now: u64) -> anyhow::Result<String> {
        self.0
            .execute("DELETE FROM invites WHERE expires <= ?1", [now])?;
        let code = auth::hex(&auth::random::<16>());
        self.0.execute(
            "INSERT INTO invites (code, expires) VALUES (?1, ?2)",
            params![hashed(&code), now + INVITE_SECS],
        )?;
        Ok(code)
    }

    /// Whether the invite `code` can still be used.
    #[cfg(test)]
    pub fn invited(&self, code: &str, now: u64) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM invites WHERE code = ?1 AND expires > ?2)",
            params![hashed(code), now],
            |r| r.get(0),
        )?)
    }

    /// A new account, without a name yet, to be activated at the address
    /// `email`. It uses up the `invite` if it takes one.
    pub fn register(
        &mut self,
        id: &PlayerId,
        email: &str,
        invite: Option<&str>,
        now: u64,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        emails::purge(&tx, now)?;
        if let Some(code) = invite {
            let used = tx.execute(
                "DELETE FROM invites WHERE code = ?1 AND expires > ?2",
                params![hashed(code), now],
            )?;
            if used == 0 {
                return Err(NOT_INVITED);
            }
        }
        tx.execute(
            "INSERT INTO users (id, name, created, activated) VALUES (?1, ?2, ?3, 0)",
            params![id, no_name(id), now],
        )?;
        emails::set_pending(&tx, id, email, true, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Call `user`'s account `name`: its first, or another.
    pub fn rename(&mut self, user: &User, name: &str, now: u64) -> Result<()> {
        let tx = self.0.transaction()?;
        // As it is by now, whatever was so when they asked: two requests at
        // once are still two changes.
        let user = user_now(&tx, &user.id)?;
        if !user.activated {
            return Err(NOT_ACTIVATED);
        }
        // Its letters' case can be changed any time.
        if !user.name.eq_ignore_ascii_case(name) {
            if user.renamed != 0 && now < user.renamed + RENAME_SECS {
                return Err(Error::Refused("a name can be changed once in 30 days"));
            }
            if !name_free(&tx, name, &user.id, now)? {
                return Err(TAKEN);
            }
            tx.execute("DELETE FROM held_names WHERE name = ?1", [name])?;
            tx.execute("DELETE FROM gone_names WHERE name = ?1", [name])?;
            if !user.name.is_empty() {
                tx.execute(
                    "INSERT OR REPLACE INTO held_names (name, user, until) VALUES (?1, ?2, ?3)",
                    params![user.name, user.id, now + RENAME_SECS],
                )?;
                tx.execute(
                    "UPDATE users SET renamed = ?2 WHERE id = ?1",
                    params![user.id, now],
                )?;
            }
        }
        tx.execute(
            "UPDATE users SET name = ?2 WHERE id = ?1",
            params![user.id, name],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Delete `user`'s account: its name, passkeys, devices and sign-ins, all
    /// or nothing. Its name, and one it gave up lately, stay nobody's for a
    /// while; whose they were isn't kept.
    pub fn delete_user(&mut self, user: &PlayerId, now: u64) -> Result<()> {
        let tx = self.0.transaction()?;
        delete_user(&tx, user, now)?;
        tx.commit()?;
        self.tell()
    }

    pub fn passkeys(&self, user: &PlayerId) -> Result<Vec<Passkey>> {
        let mut q = self
            .0
            .prepare_cached("SELECT data FROM passkeys WHERE user = ?1")?;
        let rows = q.query_map([user], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }

    pub fn list_passkeys(&self, user: &PlayerId) -> Result<Vec<StoredPasskey>> {
        let mut q = self.0.prepare_cached(
            "SELECT id, created, used FROM passkeys WHERE user = ?1 ORDER BY created",
        )?;
        let rows = q.query_map([user], |r| {
            Ok(StoredPasskey {
                id: r.get(0)?,
                created: r.get(1)?,
                used: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_passkey(&mut self, user: &PlayerId, key: &Passkey, now: u64) -> Result<()> {
        let tx = self.0.transaction()?;
        still_there(&tx, user)?;
        let n: usize = tx.query_row(
            "SELECT count(*) FROM passkeys WHERE user = ?1",
            [user],
            |r| r.get(0),
        )?;
        if n >= MAX_PASSKEYS {
            return Err(Error::Refused("that's enough passkeys"));
        }
        add_passkey(&tx, user, key, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Keep what changed about a passkey as it was used.
    pub fn passkey_used(&self, key: &Passkey, now: u64) -> Result<()> {
        self.0.execute(
            "UPDATE passkeys SET data = ?2, used = ?3 WHERE id = ?1",
            params![
                key.cred_id().as_ref() as &[u8],
                serde_json::to_string(key)?,
                now
            ],
        )?;
        Ok(())
    }

    /// Remove a passkey, but not the last of an account that has no e-mail
    /// address: there'd be no way back in.
    pub fn remove_passkey(&mut self, user: &PlayerId, id: &[u8], now: u64) -> Result<()> {
        let tx = self.0.transaction()?;
        let n: usize = tx.query_row(
            "SELECT count(*) FROM passkeys WHERE user = ?1",
            [user],
            |r| r.get(0),
        )?;
        let user_now = user_now(&tx, user)?;
        // (One that isn't activated has an address waiting to be confirmed.)
        if n <= 1 && user_now.email.is_none() && user_now.activated {
            return Err(Error::Refused(
                "the last passkey can't be removed while there's no e-mail address",
            ));
        }
        tx.execute(
            "DELETE FROM passkeys WHERE user = ?1 AND id = ?2",
            params![user, id],
        )?;
        // Whoever signed in with it is signed out.
        end_sessions(&tx, user, None, now)?;
        tx.commit()?;
        self.tell()
    }

    /// Sign `user` in on the website; the token to know them by.
    pub fn new_session(&self, user: &PlayerId, now: u64) -> Result<String> {
        still_there(&self.0, user)?;
        let tx = self.0.unchecked_transaction()?;
        drop_sessions(&tx, "expires <= ?1", params![now], now)?;
        let token = auth::hex(&auth::random::<32>());
        tx.execute(
            "INSERT INTO sessions (token, user, expires, proven) VALUES (?1, ?2, ?3, ?4)",
            params![hashed(&token), user, now + SESSION_SECS, now],
        )?;
        // The oldest are signed out.
        drop_sessions(
            &tx,
            "user = ?1 AND rowid NOT IN
                 (SELECT rowid FROM sessions WHERE user = ?1
                  ORDER BY expires DESC, rowid DESC LIMIT ?2)",
            params![user, MAX_SESSIONS],
            now,
        )?;
        tx.commit()?;
        self.tell()?;
        Ok(token)
    }

    pub fn session(&self, token: &str, now: u64) -> Result<Option<User>> {
        let q = format!(
            "SELECT {USER} FROM sessions s JOIN users u ON u.id = s.user
             WHERE s.token = ?1 AND s.expires > ?2"
        );
        let mut q = self.0.prepare_cached(&q)?;
        Ok(q.query_row(params![hashed(token), now], user_of)
            .optional()?)
    }

    pub fn end_session(&self, token: &str, now: u64) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        drop_sessions(&tx, "token = ?1", params![hashed(token)], now)?;
        tx.commit()?;
        self.tell()
    }

    /// The game with `key` is played in the session `token`, and by nobody else
    /// there any more: when its certificate is to run out.
    pub fn plays_in(&self, token: &str, key: &Key, now: u64) -> Result<u64> {
        let tx = self.0.unchecked_transaction()?;
        let q = "SELECT game FROM sessions WHERE token = ?1";
        let before: Option<Key> = tx
            .query_row(q, [hashed(token)], |r| r.get(0))
            .optional()?
            .flatten();
        if before != Some(*key) {
            // (One session vouches for one key, so that ending it is the end of
            // all it has vouched for.)
            if let Some(before) = before {
                revoke(&tx, &before, now)?;
            }
            tx.execute(
                "UPDATE sessions SET game = ?2 WHERE token = ?1",
                params![hashed(token), key],
            )?;
        }
        let expires = runs_out(&tx, key, now)?;
        tx.commit()?;
        self.tell()?;
        Ok(expires)
    }

    /// When a certificate for the device with `key` is to run out.
    pub fn runs_out(&self, key: &Key, now: u64) -> Result<u64> {
        runs_out(&self.0, key, now)
    }

    /// Tell those who wait of devices signed out, if there are more.
    fn tell(&self) -> Result<()> {
        let last = last_revoked(&self.0)?;
        self.1
            .send_if_modified(|told| std::mem::replace(told, last) != last);
        Ok(())
    }

    /// Have those who wait for a device to be signed out wait no more.
    pub fn stop_waiting(&self) {
        self.1.send_modify(|_| {});
    }

    /// Changes when a device is signed out.
    pub fn signed_out(&self) -> watch::Receiver<u64> {
        self.1.subscribe()
    }

    /// The devices signed out after the `after`th, whose certificates haven't
    /// run out: some of them, if they're many.
    pub fn revoked(&self, after: u64, now: u64) -> Result<Revoked> {
        const MOST: usize = 5000;
        let last = last_revoked(&self.0)?;
        // (Whoever knows of more than there are knows them from another hub, or
        // from before this one lost some.)
        let after = if after > last { 0 } else { after };
        let mut q = self.0.prepare_cached(
            "SELECT seq, key, until FROM revoked WHERE seq > ?1 AND until > ?2
             ORDER BY seq LIMIT ?3",
        )?;
        let found = q
            .query_map(params![after, now, MOST], |r| {
                let (key, until) = (r.get(1)?, r.get(2)?);
                Ok((r.get(0)?, SignedOut { key, until }))
            })?
            .collect::<rusqlite::Result<Vec<(u64, SignedOut)>>>()?;
        let upto = match found.last() {
            Some((seq, _)) if found.len() == MOST => *seq,
            _ => last,
        };
        let devices = found.into_iter().map(|(_, d)| d).collect();
        Ok(Revoked { upto, devices })
    }

    /// Sign `user` out of the website everywhere but in the session `token`.
    pub fn end_other_sessions(&self, user: &PlayerId, token: &str, now: u64) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        end_sessions(&tx, user, Some(token), now)?;
        tx.commit()?;
        self.tell()
    }

    /// How many sign-ins on the website `user` has besides `token`.
    pub fn other_sessions(&self, user: &PlayerId, token: &str, now: u64) -> Result<usize> {
        Ok(self.0.query_row(
            "SELECT count(*) FROM sessions WHERE user = ?1 AND token != ?2 AND expires > ?3",
            params![user, hashed(token), now],
            |r| r.get(0),
        )?)
    }

    /// Whether whoever has the session `token` showed lately whose it is.
    pub fn is_fresh(&self, token: &str, now: u64) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE token = ?1 AND proven > ?2)",
            params![hashed(token), now.saturating_sub(FRESH_SECS)],
            |r| r.get(0),
        )?)
    }

    /// They just did.
    pub fn proven(&self, token: &str, now: u64) -> Result<()> {
        self.0.execute(
            "UPDATE sessions SET proven = ?2 WHERE token = ?1",
            params![hashed(token), now],
        )?;
        Ok(())
    }

    /// Have everyone's sign-ins be from long ago.
    #[cfg(test)]
    pub fn let_sessions_age(&self) {
        self.0
            .execute("UPDATE sessions SET proven = 0", [])
            .unwrap();
    }

    /// Sign the device with `key` in to `user`'s account (and out of any
    /// other).
    pub fn add_device(&mut self, user: &PlayerId, key: &Key, label: &str, now: u64) -> Result<()> {
        let tx = self.0.transaction()?;
        user_now(&tx, user)?.playable()?;
        let anothers = tx.execute(
            "DELETE FROM devices WHERE key = ?1 AND user != ?2",
            params![key, user],
        )?;
        if anothers > 0 {
            revoke(&tx, key, now)?;
        }
        tx.execute("DELETE FROM devices WHERE key = ?1", [key])?;
        let n: usize = tx.query_row(
            "SELECT count(*) FROM devices WHERE user = ?1",
            [user],
            |r| r.get(0),
        )?;
        if n >= MAX_DEVICES {
            return Err(Error::Refused("too many devices: sign one out first"));
        }
        tx.execute(
            "INSERT INTO devices (key, user, label, created, used) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![key, user, label, now],
        )?;
        tx.commit()?;
        self.tell()
    }

    pub fn devices(&self, user: &PlayerId) -> Result<Vec<Device>> {
        let mut q = self.0.prepare_cached(
            "SELECT key, label, created, used FROM devices WHERE user = ?1 ORDER BY used DESC",
        )?;
        let rows = q.query_map([user], |r| {
            Ok(Device {
                key: r.get(0)?,
                label: r.get(1)?,
                created: r.get(2)?,
                used: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whose device `key` is, noting that it's in use.
    pub fn device_user(&self, key: &Key, now: u64) -> Result<Option<User>> {
        let q = format!(
            "SELECT {USER}, d.used FROM devices d JOIN users u ON u.id = d.user WHERE d.key = ?1"
        );
        let mut q = self.0.prepare_cached(&q)?;
        let found = q
            .query_row([key], |r| Ok((user_of(r)?, r.get::<_, u64>(5)?)))
            .optional()?;
        let Some((user, used)) = found else {
            return Ok(None);
        };
        // With no room on the disk they're still who they are.
        if used.abs_diff(now) >= NOTED_EVERY
            && let Err(err) = self.0.execute(
                "UPDATE devices SET used = ?2 WHERE key = ?1",
                params![key, now],
            )
        {
            log::error!("noting that a device is in use: {err}");
        }
        Ok(Some(user))
    }

    pub fn remove_device(&self, key: &Key, user: Option<&PlayerId>, now: u64) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        let gone = tx.execute(
            "DELETE FROM devices WHERE key = ?1 AND (?2 IS NULL OR user = ?2)",
            params![key, user],
        )?;
        if gone > 0 {
            revoke(&tx, key, now)?;
        }
        tx.commit()?;
        self.tell()
    }

    /// How many accounts, and things of theirs, there are.
    #[cfg(test)]
    pub fn left(&self) -> usize {
        let of = |table: &str| -> usize {
            let count = format!("SELECT count(*) FROM {table}");
            self.0.query_row(&count, [], |r| r.get(0)).unwrap()
        };
        let tables = ["users", "held_names", "passkeys", "sessions", "devices"];
        (tables.into_iter().chain(["pending_emails", "mail_links"]))
            .map(of)
            .collect::<Vec<_>>()
            .iter()
            .sum()
    }

    #[cfg(test)]
    pub fn add_user(&self, name: &str) -> User {
        let id = auth::new_account_id();
        self.0
            .execute(
                "INSERT INTO users (id, name, created) VALUES (?1, ?2, 0)",
                params![id, name],
            )
            .unwrap();
        self.user_named(name).unwrap().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_persons_and_held_after_a_change() {
        let mut db = Db::in_memory();
        let ann = db.add_user("Ann");
        let bob = db.add_user("Bob");
        assert_eq!(db.user_named("aNN").unwrap(), Some(ann.clone()));
        assert!(!db.name_free("ANN", 0).unwrap());
        assert!(matches!(
            db.rename(&bob, "ann", 100),
            Err(Error::Refused(_))
        ));
        db.rename(&ann, "Anna", 100).unwrap();
        // Hers for a while yet, then anyone's.
        assert!(!db.name_free("Ann", 200).unwrap());
        assert!(db.name_free("Ann", 101 + RENAME_SECS).unwrap());
        let anna = db.user_named("Anna").unwrap().unwrap();
        assert_eq!(anna.id, ann.id);
        assert!(matches!(
            db.rename(&anna, "Annie", 200),
            Err(Error::Refused(_))
        ));
        db.rename(&anna, "ANNA", 200).unwrap();
        db.rename(&ann, "Ann", 100 + RENAME_SECS).unwrap();
        assert!(!db.name_free("Ann", u64::MAX >> 1).unwrap());
    }

    #[test]
    fn two_requests_at_once_dont_change_a_name_twice() {
        let mut db = Db::in_memory();
        // Both saw her as she was.
        let ann = db.add_user("Ann");
        db.rename(&ann, "Anna", 100).unwrap();
        let second = db.rename(&ann, "Annie", 100);
        assert!(matches!(second, Err(Error::Refused(_))));
        assert!(db.name_free("Annie", 100).unwrap());
    }

    #[test]
    fn a_deleted_accounts_names_are_nobodys_for_a_while() {
        let mut db = Db::in_memory();
        let ann = db.add_user("Ann");
        let bob = db.add_user("Bob");
        db.rename(&ann, "Anna", 100).unwrap();
        db.rename(&bob, "Rob", 100).unwrap();
        db.delete_user(&ann.id, 1000).unwrap();
        assert_eq!(db.user_named("Anna").unwrap(), None);
        // The one she had as long as from any change, the one before as
        // long as it was hers; not even Bob's to change to.
        let later = 1000 + RENAME_SECS;
        assert!(!db.name_free("ANNA", later - 1).unwrap());
        assert!(db.name_free("Anna", later).unwrap());
        assert!(!db.name_free("Ann", 99 + RENAME_SECS).unwrap());
        assert!(db.name_free("Ann", 100 + RENAME_SECS).unwrap());
        let taken = db.rename(&bob, "anna", later - 1);
        assert!(matches!(taken, Err(Error::Refused(_))));
        db.rename(&bob, "anna", later).unwrap();
        // His own old name isn't let go of by it.
        assert!(!db.name_free("Rob", later + 1).unwrap());
        // Those that ran out are forgotten the next time one's deleted.
        db.delete_user(&bob.id, later + 1).unwrap();
        let kept: Vec<String> = (db.0.prepare("SELECT name FROM gone_names ORDER BY name"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kept, ["anna", "Rob"]);
    }

    #[test]
    fn nothing_is_left_of_a_deleted_account_nor_comes_after() {
        let mut db = Db::in_memory();
        let (ann, bob) = (db.add_user("Ann"), db.add_user("Bob"));
        for (user, key) in [(&ann, [5; 32]), (&bob, [6; 32])] {
            db.add_device(&user.id, &key, "desk", 1).unwrap();
        }
        let token = db.new_session(&ann.id, 1).unwrap();
        let bobs = db.new_session(&bob.id, 1).unwrap();
        db.delete_user(&ann.id, 2).unwrap();
        assert_eq!(db.session(&token, 3).unwrap(), None);
        assert_eq!(db.device_user(&[5; 32], 3).unwrap(), None);
        // What was under way as it went, seeing her as she was.
        let refused = [
            db.new_session(&ann.id, 3).map(|_| ()),
            db.add_device(&ann.id, &[7; 32], "late", 3),
            db.rename(&ann, "Annie", 3),
            db.delete_user(&ann.id, 3),
        ];
        for r in refused {
            assert!(matches!(r, Err(Error::Refused(_))), "{r:?}");
        }
        // One that Bob let in meanwhile stays his.
        assert_eq!(db.device_user(&[6; 32], 3).unwrap(), Some(bob.clone()));
        assert_eq!(db.session(&bobs, 3).unwrap(), Some(bob));
        for table in ["sessions", "devices", "users"] {
            let count = format!("SELECT count(*) FROM {table}");
            let n: usize = db.0.query_row(&count, [], |r| r.get(0)).unwrap();
            assert_eq!(n, 1, "{table}");
        }
    }

    /// The database as hubs up to 0.2.4 made it.
    #[test]
    fn an_older_hubs_accounts_can_be_deleted() {
        let old = Connection::open_in_memory().unwrap();
        let (before, _) = SCHEMA
            .split_once("CREATE TABLE IF NOT EXISTS gone_names")
            .unwrap();
        old.execute_batch(before).unwrap();
        old.execute(
            "INSERT INTO users (id, name, created) VALUES (?1, 'Ann', 5)",
            [[1u8; 16]],
        )
        .unwrap();
        let mut db = Db::set_up(old).unwrap();
        let ann = db.user_named("ann").unwrap().unwrap();
        db.delete_user(&ann.id, 100).unwrap();
        assert!(!db.name_free("Ann", 101).unwrap());
    }

    #[test]
    fn invites_run_out() {
        let db = Db::in_memory();
        let code = db.new_invite(100).unwrap();
        assert!(db.invited(&code, 99 + INVITE_SECS).unwrap());
        assert!(!db.invited(&code, 100 + INVITE_SECS).unwrap());
        assert!(!db.invited("junk", 100).unwrap());
    }

    #[test]
    fn signing_in_over_and_over_keeps_the_newest() {
        let db = Db::in_memory();
        let (ann, bob) = (db.add_user("Ann"), db.add_user("Bob"));
        let bobs = db.new_session(&bob.id, 0).unwrap();
        let first = db.new_session(&ann.id, 1).unwrap();
        for _ in 1..MAX_SESSIONS {
            db.new_session(&ann.id, 1).unwrap();
        }
        assert!(db.session(&first, 2).unwrap().is_some());
        let last = db.new_session(&ann.id, 1).unwrap();
        assert!(db.session(&first, 2).unwrap().is_none());
        assert!(db.session(&last, 2).unwrap().is_some());
        assert!(db.session(&bobs, 2).unwrap().is_some(), "others stay");
    }

    #[test]
    fn devices_are_known_with_no_room_on_the_disk() {
        let mut db = Db::in_memory();
        let ann = db.add_user("Ann");
        db.add_device(&ann.id, &[5; 32], "desk", 1).unwrap();
        db.0.pragma_update(None, "query_only", true).unwrap();
        let found = db.device_user(&[5; 32], 1 + NOTED_EVERY).unwrap();
        assert_eq!(found, Some(ann.clone()));
        db.0.pragma_update(None, "query_only", false).unwrap();
        db.device_user(&[5; 32], 1 + NOTED_EVERY).unwrap();
        assert_eq!(db.devices(&ann.id).unwrap()[0].used, 1 + NOTED_EVERY);
    }

    /// Whose certificates end by then, as servers are told.
    fn out(db: &Db, after: u64, now: u64) -> (u64, Vec<Key>) {
        let r = db.revoked(after, now).unwrap();
        (r.upto, r.devices.iter().map(|d| d.key).collect())
    }

    #[test]
    fn servers_are_told_of_devices_signed_out() {
        let mut db = Db::in_memory();
        let (ann, bob) = (db.add_user("Ann"), db.add_user("Bob"));
        let (desk, lap) = ([5; 32], [6; 32]);
        for key in [desk, lap] {
            db.add_device(&ann.id, &key, "", 1).unwrap();
        }
        let mut news = db.signed_out();
        db.remove_device(&desk, Some(&bob.id), 2).unwrap();
        assert!(!news.has_changed().unwrap(), "she's not out by his doing");
        let before = db.runs_out(&desk, 2).unwrap();
        db.remove_device(&desk, Some(&ann.id), 2).unwrap();
        assert!(news.has_changed().unwrap());
        news.mark_unchanged();
        let told = db.revoked(0, 2).unwrap();
        assert_eq!((told.upto, told.devices[0].key), (1, desk));
        assert!(before <= told.devices[0].until);
        assert_eq!(out(&db, 1, 2), (1, vec![]), "once");
        // In again within the same second, and out.
        db.add_device(&ann.id, &desk, "", 2).unwrap();
        let again = db.runs_out(&desk, 2).unwrap();
        assert!(again > told.devices[0].until);
        db.remove_device(&desk, None, 2).unwrap();
        let told = db.revoked(1, 2).unwrap();
        assert!(told.upto == 2 && told.devices[0].until >= again);
        // Another's from now on: what says it's hers doesn't count.
        db.add_device(&bob.id, &lap, "", 3).unwrap();
        assert_eq!(out(&db, 2, 3), (3, vec![lap]));
        db.delete_user(&bob.id, 4).unwrap();
        assert_eq!(out(&db, 3, 4), (4, vec![lap]));
        // Whoever knows of more than there are hears it all; what has run out
        // isn't told.
        assert_eq!(out(&db, 99, 4), (4, vec![desk, lap]));
        assert_eq!(out(&db, 0, 10 + CERTIFICATE_SECS), (4, vec![]));
    }

    #[test]
    fn a_game_on_the_website_is_out_when_its_session_is() {
        let db = Db::in_memory();
        let ann = db.add_user("Ann");
        let session = || db.new_session(&ann.id, 1).unwrap();
        let (here, there, old) = (session(), session(), session());
        let (mine, other) = ([5; 32], [6; 32]);
        db.plays_in(&here, &mine, 1).unwrap();
        // She signed in here before, too: that one's end isn't this one's.
        db.plays_in(&old, &mine, 1).unwrap();
        db.plays_in(&there, &other, 1).unwrap();
        assert_eq!(out(&db, 0, 1), (0, vec![]));
        db.end_other_sessions(&ann.id, &here, 2).unwrap();
        assert_eq!(out(&db, 0, 2), (1, vec![other]));
        // A session can't vouch for more keys than it takes back.
        db.plays_in(&here, &[7; 32], 2).unwrap();
        assert_eq!(out(&db, 1, 2), (2, vec![mine]));
        db.end_session(&here, 3).unwrap();
        assert_eq!(out(&db, 2, 3), (3, vec![[7; 32]]));
        // Nor does one that has run out.
        let last = session();
        db.plays_in(&last, &mine, 1).unwrap();
        db.new_session(&ann.id, 2 + SESSION_SECS).unwrap();
        assert_eq!(out(&db, 3, 2 + SESSION_SECS).1, [mine]);
    }

    #[test]
    fn sessions_end_and_devices_are_one_accounts() {
        let mut db = Db::in_memory();
        let (ann, bob) = (db.add_user("Ann"), db.add_user("Bob"));
        let token = db.new_session(&ann.id, 0).unwrap();
        assert_eq!(db.session(&token, 1).unwrap(), Some(ann.clone()));
        assert_eq!(db.session(&token, SESSION_SECS).unwrap(), None);
        assert_eq!(db.session("junk", 1).unwrap(), None);
        db.end_session(&token, 1).unwrap();
        assert_eq!(db.session(&token, 1).unwrap(), None);

        let key = [5; 32];
        db.add_device(&ann.id, &key, "desk", 1).unwrap();
        db.add_device(&bob.id, &key, "desk", 2).unwrap();
        assert_eq!(db.device_user(&key, 3).unwrap(), Some(bob.clone()));
        assert!(db.devices(&ann.id).unwrap().is_empty());
        db.remove_device(&key, Some(&ann.id), 3).unwrap();
        assert!(db.device_user(&key, 3).unwrap().is_some(), "not hers");
        db.remove_device(&key, Some(&bob.id), 3).unwrap();
        assert!(db.device_user(&key, 3).unwrap().is_none());
    }
}
