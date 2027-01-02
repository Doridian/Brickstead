//! What commands there are and how they're written: what `/help` says, and
//! what's said of one that was typed wrong.

/// A command, as it's told of.
struct Told {
    name: &'static str,
    /// What may follow it.
    args: &'static str,
    what: &'static str,
    /// Only ops can use it.
    ops: bool,
}

const fn told(name: &'static str, args: &'static str, what: &'static str) -> Told {
    Told {
        name,
        args,
        what,
        ops: false,
    }
}

const fn for_ops(name: &'static str, args: &'static str, what: &'static str) -> Told {
    Told {
        name,
        args,
        what,
        ops: true,
    }
}

const ALL: &[Told] = &[
    told(
        "find",
        "[WHAT]",
        "where the nearest is, as /find desert; alone, what there is to look for",
    ),
    told(
        "gamemode",
        "MODE [NAME]",
        "creative, survival, spectator, or world for as the world is; ops can set another's",
    ),
    told(
        "pet",
        "[name NAME|come|stay|free]",
        "your animals; come calls them all, the others are for the nearest",
    ),
    told("report", "WHAT'S WRONG", "tell those who make the game"),
    told(
        "rules",
        "[NAME [VALUE]]",
        "the world's rules, or one of them; ops can change it",
    ),
    told(
        "season",
        "[spring|summer|autumn|winter]",
        "which it is; ops can change it",
    ),
    told(
        "time",
        "[noon|midnight|dawn|dusk|0-1]",
        "what time it is; ops can change it",
    ),
    told("tp", "X Y Z", "go there (metres)"),
    told(
        "weather",
        "[clear|cloudy|rain|storm|snowstorm|sandstorm|firestorm|tornado|hurricane|eruption]",
        "what it's like; ops can change it",
    ),
    told("who", "", "who's playing"),
    for_ops(
        "allowlist",
        "[on|off|add NAME|remove NAME]",
        "who's on the list; while it's on nobody else gets in",
    ),
    for_ops("animal", "WHAT", "call one up, as /animal duck"),
    for_ops(
        "bans",
        "[add NAME or IP [WHY]|add-ip NAME|remove NAME or IP]",
        "who's kept out; add-ip bans the address somebody here plays from",
    ),
    for_ops("forget", "NAME", "free the name for somebody else"),
    for_ops(
        "give",
        "WHAT [HOW MANY] [NAME]",
        "in survival, as /give metal 48",
    ),
    for_ops("kick", "NAME [WHY]", "send somebody off, who can come back"),
    for_ops(
        "mods",
        "[NAME|allow NAME [always]|stop NAME|restart NAME]",
        "the packs' code that runs here, and what it may do",
    ),
    for_ops(
        "ops",
        "[add NAME|remove NAME]",
        "who can use these commands",
    ),
    for_ops(
        "packs",
        "[reload]",
        "what the world's packs add, and what's wrong with any; reload reads them again",
    ),
];

/// What people may try, from other games or with a list's name in mind, and
/// what it is here.
const TRIED: &[(&[&str], &str)] = &[
    (&["op"], "/ops add NAME"),
    (&["deop"], "/ops remove NAME"),
    (&["ban"], "/bans add NAME [WHY]"),
    (&["ban-ip"], "/bans add IP, or /bans add-ip NAME"),
    (&["pardon", "unban", "pardon-ip"], "/bans remove NAME or IP"),
    (&["allow"], "/allowlist add NAME"),
    (&["disallow"], "/allowlist remove NAME"),
    (&["whitelist"], "/allowlist"),
];

/// The commands by name: everybody's, and with `ops` theirs too.
pub(crate) fn list(ops: bool) -> String {
    let names = |ops| {
        let of: Vec<String> = (ALL.iter().filter(|t| t.ops == ops))
            .map(|t| format!("/{}", t.name))
            .collect();
        of.join(", ")
    };
    let theirs = match ops {
        true => format!("; for ops: {}", names(true)),
        false => String::new(),
    };
    format!(
        "commands: {}{theirs}. /help find says more about /find, and so on",
        names(false)
    )
}

/// How command `name` is written and what it does, if there is one that
/// whoever asks may know of.
pub(crate) fn about(name: &str, ops: bool) -> Option<String> {
    let name = name.trim_start_matches('/');
    let t = ALL.iter().find(|t| t.name == name && (ops || !t.ops))?;
    let gap = if t.args.is_empty() { "" } else { " " };
    Some(format!("/{}{gap}{}: {}", t.name, t.args, t.what))
}

/// Whether `name` is a command of the game's.
pub(crate) fn is_ours(name: &str) -> bool {
    ALL.iter().any(|t| t.name == name)
}

/// Whether a mod called `name` would be taken for the game, or for who runs the
/// server, or its command for one of those people try.
pub(crate) fn is_taken(name: &str) -> bool {
    const NAMES: [&str; 22] = [
        "admin",
        "administrator",
        "auth",
        "brickstead",
        "chat",
        "commands",
        "console",
        "game",
        "hub",
        "info",
        "login",
        "mod",
        "moderator",
        "operator",
        "owner",
        "password",
        "register",
        "server",
        "staff",
        "system",
        "verify",
        "world",
    ];
    let tried = TRIED.iter().any(|(names, _)| names.contains(&name));
    is_ours(name) || tried || NAMES.contains(&name)
}

/// What's said of `name` typed wrong.
pub(crate) fn usage(name: &str) -> String {
    let how = about(name, true).unwrap_or_else(|| format!("/{name}"));
    format!("usage: {how}")
}

/// What's said of `name`, which is no command.
pub(crate) fn unknown(name: &str, ops: bool) -> String {
    let meant = TRIED.iter().find(|(names, _)| names.contains(&name));
    match meant.filter(|_| ops) {
        Some((_, here)) => format!("here that's {here}"),
        None => format!("unknown command /{name}; try /help"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ops_are_told_of_ops_commands() {
        assert!(list(true).contains("/allowlist") && !list(false).contains("/allowlist"));
        assert!(about("bans", true).is_some() && about("bans", false).is_none());
        assert_eq!(about("/who", false).unwrap(), "/who: who's playing");
        assert!(unknown("ban", true).contains("/bans add"));
        assert_eq!(unknown("ban", false), "unknown command /ban; try /help");
    }
}
