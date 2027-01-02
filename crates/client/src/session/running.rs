//! What the server's told us of running it, and what we ask of that kind
//! (`protocol/running.rs`), for the menus to show and do.

use brickstead_common::hub::one_line;
use brickstead_common::protocol::running::{Admin, Listed, Look, People, Standing, WHY_MAX};
use brickstead_common::protocol::{ClientMsg, Present, ServerMsg};

use super::Session;
use crate::ui::who::Row;

/// Longest name shown. (They're other people's, and the server's word for
/// it.)
const NAME_MAX: usize = 48;
/// Most answers kept till they're shown.
const DONE: usize = 64;

#[derive(Default)]
pub struct Desk {
    /// What we may do here.
    pub standing: Option<Standing>,
    /// On a dedicated server: the rules its settings set at each start.
    pub held: Option<Vec<String>>,
    /// The people asked for, till they're taken.
    people: Option<People>,
    /// What came of what we asked, till it's taken.
    done: Vec<String>,
    /// Who's here, and which is us.
    here: (u32, Vec<Present>),
    /// The list the server knows we have open.
    look: Option<Look>,
}

impl Desk {
    /// Take in what the server says, if it's for here.
    pub(super) fn hear(&mut self, msg: ServerMsg) -> Option<ServerMsg> {
        match msg {
            ServerMsg::Standing(s) => self.standing = Some(s),
            ServerMsg::Dedicated(held) => self.held = Some(held),
            ServerMsg::People(mut people) => {
                for l in &mut people.some {
                    match l {
                        Listed::Player(p) => {
                            p.name = one_line(&p.name, NAME_MAX);
                            if let Some(ban) = &mut p.ban {
                                ban.why = one_line(&ban.why, WHY_MAX);
                                ban.by = one_line(&ban.by, NAME_MAX);
                            }
                        }
                        Listed::Address(ip) => *ip = one_line(ip, NAME_MAX),
                    }
                }
                self.people = Some(people);
            }
            // (Nobody's looking: the first say what went wrong.)
            ServerMsg::Done(_) if self.done.len() >= DONE => {}
            ServerMsg::Done(mut line) => {
                line.truncate(line.floor_char_boundary(super::room::LINE));
                self.done.push(line);
            }
            ServerMsg::Here { you, all } => self.here = (you, all),
            other => return Some(other),
        }
        None
    }

    pub fn take_people(&mut self) -> Option<People> {
        self.people.take()
    }

    pub fn take_done(&mut self) -> Vec<String> {
        std::mem::take(&mut self.done)
    }
}

impl Session {
    pub fn run(&self, ask: Admin) {
        self.send(ClientMsg::Admin(ask));
    }

    /// Have the list `look` open, or none: the server hears if that's new.
    pub fn look_at(&mut self, look: Option<Look>) {
        if self.desk.look != look {
            self.desk.look.clone_from(&look);
            self.run(Admin::Look(look));
        }
    }

    /// Everyone who's here: ourselves first, the others by name.
    pub fn here(&self) -> Vec<Row> {
        let (you, all) = &self.desk.here;
        let row = |p: &Present| {
            let you = p.id == *you;
            // (In a world of one's own the server knows no name.)
            let name = match you && p.host {
                true => crate::net::profile::with(|p| p.name().to_string()),
                false => one_line(&self.name(p.id), NAME_MAX),
            };
            Row {
                name,
                you,
                host: p.host,
                op: p.op,
                spectates: p.spectates,
                ping: p.ping,
            }
        };
        let mut rows: Vec<Row> = all.iter().map(row).collect();
        rows.sort_by_cached_key(|r| (!r.you, r.name.to_lowercase()));
        rows
    }

    /// Whether nobody else can be in this world.
    pub fn is_alone(&self) -> bool {
        self.is_own
    }
}
