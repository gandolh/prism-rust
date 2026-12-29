//! Who may join a server, who may use its commands and who is banned. A running server is told
//! through its console, and none of its files is written. A stopped one has its files edited, which it
//! reads at its next start.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tempfile::NamedTempFile;
use tokio::time::timeout;

use super::model::check_player_name;
use super::process::{RunningServer, State, is_running, running};
use super::profiles::{Profile, Profiles};
use super::properties::{ONLINE_MODE, Properties, WHITELIST};
use super::store::{ServerStore, read_properties};
use crate::error::{Error, ErrorKind};
use crate::fs::rename_retry;
use crate::net::client::Client;

pub const WAIT_FOR_START: &str = "Wait for the server to finish starting.";
pub const WAIT_FOR_STOP: &str = "Wait for the server to stop.";
pub const NO_CONFIRMATION: &str = "The server didn't confirm. Check the console.";
const NOBODY_THERE: &str = "The server isn't running, so nobody is on it.";
const BAD_REASON: &str = "A reason is one line of at most 200 characters.";
const LONGEST_REASON: usize = 200;
/// How long a running server has to say what came of a command.
const PATIENCE: Duration = Duration::from_secs(3);
/// What `op` gives.
const EVERYTHING: u64 = 4;
/// The server's own words for a ban without a reason.
const NO_REASON: &str = "Banned by an operator.";

/// How the lines begin that say that a command changed nothing.
const REFUSALS: [&str; 7] = [
    "Nothing changed.",
    "Player is already whitelisted",
    "Player is not whitelisted",
    "That player does not exist",
    "No player was found",
    "Whitelist is already turned on",
    "Whitelist is already turned off",
];

/// Something to do about a server's players. A name is one as [`check_player_name`] wants it, and a
/// reason may be empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    AddToWhitelist(String),
    RemoveFromWhitelist(String),
    MakeOperator(String),
    RemoveOperator(String),
    Ban {
        name: String,
        reason: String,
    },
    Pardon(String),
    /// Of a running server only.
    Kick {
        name: String,
        reason: String,
    },
    /// Whether only listed players and the operators can join.
    OnlyListed(bool),
    /// Of a running server only.
    WhoIsOnline,
}

/// What is different now. A name is as the server or the file has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Whitelisted(String),
    Unwhitelisted(String),
    Opped(String),
    Deopped(String),
    Banned { name: String, reason: String },
    Pardoned(String),
    Kicked(String),
    OnlyListed(bool),
}

/// What came of an [`Order`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Changed(Change),
    Online(Online),
    /// All is as it was, for this reason. A running server's own words.
    Unchanged(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Online {
    pub count: u32,
    pub most: u32,
    pub names: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerLists {
    /// Only those on the whitelist and the operators can join.
    pub only_listed: bool,
    pub whitelist: Vec<String>,
    pub operators: Vec<Operator>,
    pub banned: Vec<Banned>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operator {
    pub name: String,
    /// 1 to 4. 4 may use every command.
    pub level: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banned {
    pub name: String,
    pub reason: String,
}

impl PlayerLists {
    /// From a server's folder. A missing file is an empty list: the server writes them at its first
    /// start. An entry without a name is left out here, and stays in its file.
    pub fn load(folder: &Path) -> Result<Self, Error> {
        let properties = read_properties(folder)?;
        let whitelist = read_entries(folder, List::Whitelist)?;
        let operators = read_entries(folder, List::Operators)?;
        let banned = read_entries(folder, List::Banned)?;
        let names = |entries: &[Value]| -> Vec<String> {
            let names = entries.iter().filter_map(name_of);
            names.map(str::to_owned).collect()
        };
        let operator = |entry: &Value| {
            Some(Operator {
                name: name_of(entry)?.to_owned(),
                level: entry["level"].as_u64().unwrap_or(EVERYTHING),
            })
        };
        let ban = |entry: &Value| {
            Some(Banned {
                name: name_of(entry)?.to_owned(),
                reason: entry["reason"].as_str().unwrap_or_default().to_owned(),
            })
        };
        Ok(Self {
            only_listed: is_on(&properties, WHITELIST),
            whitelist: names(&whitelist),
            operators: operators.iter().filter_map(operator).collect(),
            banned: banned.iter().filter_map(ban).collect(),
        })
    }

    /// A ban beats both the whitelist and an operator's rights.
    pub fn is_banned(&self, name: &str) -> bool {
        self.banned.iter().any(|one| is_same(&one.name, name))
    }

    /// What a change of the server means for the lists.
    pub fn apply(&mut self, change: &Change) {
        match change {
            Change::Whitelisted(name) => {
                if !self.whitelist.iter().any(|one| is_same(one, name)) {
                    self.whitelist.push(name.clone());
                }
            }
            Change::Unwhitelisted(name) => self.whitelist.retain(|one| !is_same(one, name)),
            Change::Opped(name) => {
                if !self.operators.iter().any(|one| is_same(&one.name, name)) {
                    self.operators.push(Operator {
                        name: name.clone(),
                        level: EVERYTHING,
                    });
                }
            }
            Change::Deopped(name) => self.operators.retain(|one| !is_same(&one.name, name)),
            Change::Banned { name, reason } => {
                self.banned.retain(|one| !is_same(&one.name, name));
                self.banned.push(Banned {
                    name: name.clone(),
                    reason: reason.clone(),
                });
            }
            Change::Pardoned(name) => self.banned.retain(|one| !is_same(&one.name, name)),
            Change::OnlyListed(on) => self.only_listed = *on,
            Change::Kicked(_) => {}
        }
    }
}

impl ServerStore {
    pub async fn players(&self, id: &str) -> Result<PlayerLists, Error> {
        self.in_folder(id, PlayerLists::load).await
    }
}

/// What an order means for the files of a stopped server.
enum Edit<'a> {
    Add(List, &'a str, &'a str),
    Remove(List, &'a str),
    OnlyListed(bool),
}

impl Order {
    /// Whether it may be sent or written. A line break in a name or a reason would end the command,
    /// and what follows it would be one of its own.
    pub fn check(&self) -> Result<(), Error> {
        let (name, reason) = match self {
            Self::AddToWhitelist(name)
            | Self::RemoveFromWhitelist(name)
            | Self::MakeOperator(name)
            | Self::RemoveOperator(name)
            | Self::Pardon(name) => (name, ""),
            Self::Ban { name, reason } | Self::Kick { name, reason } => (name, &**reason),
            Self::OnlyListed(_) | Self::WhoIsOnline => return Ok(()),
        };
        check_player_name(name)?;
        if reason.contains(['\n', '\r']) || reason.chars().count() > LONGEST_REASON {
            return Err(Error::new(ErrorKind::Invalid, BAD_REASON));
        }
        Ok(())
    }

    /// For the console of a running server.
    fn command(&self) -> String {
        let command = match self {
            Self::AddToWhitelist(name) => format!("whitelist add {name}"),
            Self::RemoveFromWhitelist(name) => format!("whitelist remove {name}"),
            Self::MakeOperator(name) => format!("op {name}"),
            Self::RemoveOperator(name) => format!("deop {name}"),
            Self::Ban { name, reason } => format!("ban {name} {reason}"),
            Self::Pardon(name) => format!("pardon {name}"),
            Self::Kick { name, reason } => format!("kick {name} {reason}"),
            Self::OnlyListed(on) => format!("whitelist {}", if *on { "on" } else { "off" }),
            Self::WhoIsOnline => "list".to_owned(),
        };
        command.trim_end().to_owned()
    }

    fn edit(&self) -> Result<Edit<'_>, Error> {
        Ok(match self {
            Self::AddToWhitelist(name) => Edit::Add(List::Whitelist, name, ""),
            Self::RemoveFromWhitelist(name) => Edit::Remove(List::Whitelist, name),
            Self::MakeOperator(name) => Edit::Add(List::Operators, name, ""),
            Self::RemoveOperator(name) => Edit::Remove(List::Operators, name),
            Self::Ban { name, reason } => Edit::Add(List::Banned, name, reason),
            Self::Pardon(name) => Edit::Remove(List::Banned, name),
            Self::OnlyListed(on) => Edit::OnlyListed(*on),
            Self::Kick { .. } | Self::WhoIsOnline => {
                return Err(Error::new(ErrorKind::Invalid, NOBODY_THERE));
            }
        })
    }

    /// Whether the server says this to it, and not to something else.
    fn is_answered_by(&self, response: &Response) -> bool {
        let change = match (self, response) {
            (Self::WhoIsOnline, response) => return matches!(response, Response::Online(_)),
            (_, Response::Online(_)) => return false,
            // It names nobody.
            (_, Response::Unchanged(_)) => return true,
            (_, Response::Changed(change)) => change,
        };
        match (self, change) {
            (Self::AddToWhitelist(asked), Change::Whitelisted(name))
            | (Self::RemoveFromWhitelist(asked), Change::Unwhitelisted(name))
            | (Self::MakeOperator(asked), Change::Opped(name))
            | (Self::RemoveOperator(asked), Change::Deopped(name))
            | (Self::Ban { name: asked, .. }, Change::Banned { name, .. })
            | (Self::Pardon(asked), Change::Pardoned(name))
            | (Self::Kick { name: asked, .. }, Change::Kicked(name)) => is_same(asked, name),
            (Self::OnlyListed(asked), Change::OnlyListed(on)) => asked == on,
            _ => false,
        }
    }
}

/// Carries out an order on this server, the way that fits what it is doing.
pub async fn carry_out(
    id: &str,
    order: Order,
    store: &ServerStore,
    profiles: &Profiles,
    client: &Client,
) -> Result<Response, Error> {
    order.check()?;
    if let Some(server) = running(id) {
        return tell(&server, &order).await;
    }
    let (list, name, reason) = match order.edit()? {
        Edit::Add(list, name, reason) => (list, name, reason),
        Edit::Remove(list, name) => {
            let name = name.to_owned();
            return in_stopped(id, store, move |folder| remove(folder, list, &name)).await;
        }
        Edit::OnlyListed(on) => {
            let write = move |properties: &mut Properties| {
                properties.set(WHITELIST, if on { "true" } else { "false" });
                Ok(())
            };
            store.edit_properties(id, write).await?;
            return Ok(Response::Changed(Change::OnlyListed(on)));
        }
    };
    let asked = name.to_owned();
    let look = move |folder: &Path| {
        let entries = read_entries(folder, list)?;
        let mut names = entries.iter().filter_map(name_of);
        let listed = names.find(|one| is_same(one, &asked));
        let properties = read_properties(folder)?;
        // The server's own default.
        let mode = properties.get(ONLINE_MODE).map(str::trim);
        let has_accounts = mode.is_none_or(|mode| !mode.eq_ignore_ascii_case("false"));
        Ok((listed.map(str::to_owned), has_accounts))
    };
    let (listed, has_accounts) = store.in_folder(id, look).await?;
    if let Some(listed) = listed {
        // Nobody has to be asked who that is.
        return Ok(Response::Unchanged(list.has_already(&listed)));
    }
    let player = if has_accounts {
        profiles.lookup(name, client).await?
    } else {
        Profile::offline(name)
    };
    let reason = if reason.is_empty() { NO_REASON } else { reason };
    let reason = reason.to_owned();
    in_stopped(id, store, move |folder| {
        add(folder, list, player, reason, SystemTime::now())
    })
    .await
}

/// Types the order into the console and waits for what comes of it.
async fn tell(server: &RunningServer, order: &Order) -> Result<Response, Error> {
    let state = server.state().borrow().clone();
    let wait = match state {
        State::Running => "",
        State::Starting => WAIT_FOR_START,
        State::Stopping | State::Stopped(_) => WAIT_FOR_STOP,
    };
    if !wait.is_empty() {
        return Err(Error::new(ErrorKind::Invalid, wait));
    }
    let console = server.console();
    let mut seen = console.since(u64::MAX).1;
    server.send(&order.command())?;
    let answer = async {
        loop {
            let (lines, count) = console.since(seen);
            let mut said = lines.iter().filter_map(|line| parse_response(line));
            if let Some(answer) = said.find(|response| order.is_answered_by(response)) {
                return answer;
            }
            seen = count;
            console.more_than(seen).await;
        }
    };
    let answer = timeout(PATIENCE, answer).await;
    answer.map_err(|_| Error::new(ErrorKind::Invalid, NO_CONFIRMATION))
}

/// Edits the lists in a server's folder. A server that runs would write over them.
async fn in_stopped(
    id: &str,
    store: &ServerStore,
    edit: impl FnOnce(&Path) -> Result<Response, Error> + Send + 'static,
) -> Result<Response, Error> {
    let own = id.to_owned();
    let edit = move |folder: &Path| {
        if is_running(&own) {
            return Err(Error::new(ErrorKind::Invalid, WAIT_FOR_START));
        }
        edit(folder)
    };
    store.in_folder(id, edit).await
}

/// One of the server's own files.
#[derive(Debug, Clone, Copy)]
enum List {
    Whitelist,
    Operators,
    Banned,
}

impl List {
    fn file(self) -> &'static str {
        match self {
            Self::Whitelist => "whitelist.json",
            Self::Operators => "ops.json",
            Self::Banned => "banned-players.json",
        }
    }

    fn has_already(self, name: &str) -> String {
        match self {
            Self::Whitelist => format!("{name} is already on the whitelist."),
            Self::Operators => format!("{name} is already an operator."),
            Self::Banned => format!("{name} is already banned."),
        }
    }

    fn hasnt(self, name: &str) -> String {
        match self {
            Self::Whitelist => format!("{name} isn't on the whitelist."),
            Self::Operators => format!("{name} isn't an operator."),
            Self::Banned => format!("{name} isn't banned."),
        }
    }
}

fn add(
    folder: &Path,
    list: List,
    player: Profile,
    reason: String,
    now: SystemTime,
) -> Result<Response, Error> {
    let Profile { uuid, name } = player;
    let mut entries = read_entries(folder, list)?;
    let uuid = uuid.to_string();
    // Also under a name the player had before.
    let is_there = |entry: &Value| {
        let known = entry["uuid"].as_str();
        known.is_some_and(|known| known.eq_ignore_ascii_case(&uuid))
            || name_of(entry).is_some_and(|known| is_same(known, &name))
    };
    if entries.iter().any(is_there) {
        return Ok(Response::Unchanged(list.has_already(&name)));
    }
    entries.push(match list {
        List::Whitelist => json!({"uuid": uuid, "name": name}),
        List::Operators => json!({
            "uuid": uuid, "name": name, "level": EVERYTHING, "bypassesPlayerLimit": false,
        }),
        List::Banned => json!({
            "uuid": uuid, "name": name, "created": server_time(now), "source": "Server",
            "expires": "forever", "reason": reason,
        }),
    });
    write_entries(folder, list, &entries)?;
    Ok(Response::Changed(match list {
        List::Whitelist => Change::Whitelisted(name),
        List::Operators => Change::Opped(name),
        List::Banned => Change::Banned { name, reason },
    }))
}

fn remove(folder: &Path, list: List, name: &str) -> Result<Response, Error> {
    let mut entries = read_entries(folder, list)?;
    let mut removed = None;
    entries.retain(|entry| {
        let listed = name_of(entry).filter(|listed| is_same(listed, name));
        if let Some(listed) = listed {
            removed = Some(listed.to_owned());
        }
        listed.is_none()
    });
    let Some(name) = removed else {
        return Ok(Response::Unchanged(list.hasnt(name)));
    };
    write_entries(folder, list, &entries)?;
    Ok(Response::Changed(match list {
        List::Whitelist => Change::Unwhitelisted(name),
        List::Operators => Change::Deopped(name),
        List::Banned => Change::Pardoned(name),
    }))
}

fn name_of(entry: &Value) -> Option<&str> {
    entry["name"].as_str()
}

fn is_same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

fn is_on(properties: &Properties, key: &str) -> bool {
    let value = properties.get(key).unwrap_or_default();
    value.trim().eq_ignore_ascii_case("true")
}

/// Each entry with all its keys, also those we don't know.
fn read_entries(folder: &Path, list: List) -> Result<Vec<Value>, Error> {
    let path = folder.join(list.file());
    let bytes = match fs::read(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.map_err(|err| Error::io(&path, err))?,
    };
    serde_json::from_slice(&bytes).map_err(|err| {
        let file = list.file();
        let words =
            format!("This server's {file} is damaged. Repair or delete it in the server's folder.");
        Error::new(ErrorKind::Invalid, words).with_source(err)
    })
}

/// Never leaves half a file, and no copy of the old one: the server writes it again itself.
fn write_entries(folder: &Path, list: List, entries: &[Value]) -> Result<(), Error> {
    let path = folder.join(list.file());
    let fail = |err| Error::io(&path, err);
    let bytes = serde_json::to_vec_pretty(entries).map_err(|err| fail(err.into()))?;
    let mut temp = NamedTempFile::new_in(folder).map_err(fail)?;
    temp.write_all(&bytes).map_err(fail)?;
    temp.as_file().sync_all().map_err(fail)?;
    let temp = temp
        .into_temp_path()
        .keep()
        .map_err(|err| fail(err.error))?;
    let renamed = rename_retry(&temp, &path);
    if renamed.is_err() {
        // The first failure is the one to tell.
        let _ = fs::remove_file(&temp);
    }
    renamed
}

/// `2026-12-21 12:00:00 +0000`, which the server reads back.
fn server_time(time: SystemTime) -> String {
    let since = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (days, second) = (since / 86_400, since % 86_400);
    // Years that begin in March, so that a leap day is the last one, counted from the year 0.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + year + u64::from(month <= 2);
    let (hour, minute) = (second / 3_600, second / 60 % 60);
    let second = second % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} +0000")
}

/// What a line of the console says about the players. `None` for one that says nothing of them, or
/// answers a command the launcher doesn't send.
pub fn parse_response(line: &str) -> Option<Response> {
    // What a player writes in the chat begins with that player's name.
    let text = line.split_once("]: ").map_or(line, |(_, text)| text);
    let is_refusal = REFUSALS.iter().any(|start| text.starts_with(start));
    if is_refusal {
        return Some(Response::Unchanged(text.to_owned()));
    }
    online(text)
        .map(Response::Online)
        .or_else(|| change(text).map(Response::Changed))
}

fn change(text: &str) -> Option<Change> {
    let between = |start: &str, end: &str| {
        let name = text.strip_prefix(start)?.strip_suffix(end)?;
        // Of any other sentence, what is there is no name.
        check_player_name(name).is_ok().then(|| name.to_owned())
    };
    match text {
        "Whitelist is now turned on" | "Turned on the whitelist" => {
            return Some(Change::OnlyListed(true));
        }
        "Whitelist is now turned off" | "Turned off the whitelist" => {
            return Some(Change::OnlyListed(false));
        }
        _ => {}
    }
    between("Added ", " to the whitelist")
        .map(Change::Whitelisted)
        .or_else(|| between("Removed ", " from the whitelist").map(Change::Unwhitelisted))
        .or_else(|| between("Made ", " no longer a server operator").map(Change::Deopped))
        .or_else(|| between("Made ", " a server operator").map(Change::Opped))
        .or_else(|| between("Opped ", "").map(Change::Opped))
        .or_else(|| between("De-opped ", "").map(Change::Deopped))
        .or_else(|| between("Unbanned player ", "").map(Change::Pardoned))
        .or_else(|| between("Unbanned ", "").map(Change::Pardoned))
        .or_else(|| {
            let (name, reason) = with_reason(text.strip_prefix("Banned ")?)?;
            Some(Change::Banned { name, reason })
        })
        .or_else(|| {
            let (name, _) = with_reason(text.strip_prefix("Kicked ")?)?;
            Some(Change::Kicked(name))
        })
}

/// `Steve: Lunch`, and before 1.13 `player Steve` or `Steve from the game`.
fn with_reason(text: &str) -> Option<(String, String)> {
    let text = text.strip_prefix("player ").unwrap_or(text);
    let (name, rest) = text.split_at(text.find([':', ' ']).unwrap_or(text.len()));
    check_player_name(name).ok()?;
    let reason = rest.strip_prefix(": ").unwrap_or_default();
    Some((name.to_owned(), reason.to_owned()))
}

/// `There are 2 of a max of 20 players online: Steve, Alex`.
fn online(text: &str) -> Option<Online> {
    let (counts, names) = text
        .strip_prefix("There are ")?
        .split_once(" players online:")?;
    let numbers = counts.split(|letter: char| !letter.is_ascii_digit());
    let mut numbers = numbers.filter_map(|number| number.parse().ok());
    let names = names.trim().split(", ").filter(|name| !name.is_empty());
    Some(Online {
        count: numbers.next()?,
        most: numbers.next()?,
        names: names.map(str::to_owned).collect(),
    })
}

#[cfg(test)]
mod tests;
