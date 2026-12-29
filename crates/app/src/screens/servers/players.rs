//! The Players panel of one server: who can join, who may use its commands, who is banned and who is
//! on it. Core changes the files of a stopped server and tells a running one.

use prism_rust_core::server::players::{
    Change, NO_CONFIRMATION, Online, Order, PlayerLists, Response, WAIT_FOR_START, WAIT_FOR_STOP,
};

use super::{Effect, Status};
use crate::messages::{self, Failure};

/// The level of an operator that isn't worth a note.
const EVERY_COMMAND: u64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Whitelist,
    Operators,
    Banned,
    Online,
}

impl Tab {
    /// In the order of the page.
    pub const ALL: [Self; 4] = [Self::Whitelist, Self::Operators, Self::Banned, Self::Online];

    /// On the button beside what is typed.
    pub fn add_label(self) -> &'static str {
        match self {
            Self::Whitelist => "Add",
            Self::Operators => "Make operator",
            Self::Banned => "Ban",
            Self::Online => "Refresh",
        }
    }

    /// On the button of each player.
    pub fn row_label(self) -> &'static str {
        match self {
            Self::Whitelist => "Remove",
            Self::Operators => "Remove operator",
            Self::Banned => "Pardon",
            Self::Online => "Kick",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    Pick(Tab),
    /// The button beside what is typed.
    Add {
        name: String,
        reason: String,
    },
    /// The button of this player. The reason is what is typed.
    Act {
        name: String,
        reason: String,
    },
    OnlyListed(bool),
    // From the workers. A server goes by its id.
    Read {
        id: String,
        lists: Result<PlayerLists, Failure>,
    },
    Answered {
        id: String,
        order: Order,
        answer: Result<Response, Failure>,
    },
    /// Lines of the console, whoever caused them. They come again when the window does.
    Told {
        id: String,
        changes: Vec<Change>,
    },
}

impl Event {
    /// Whether what is typed has done its work.
    pub fn uses_up_what_is_typed(&self) -> bool {
        matches!(
            self,
            Self::Answered {
                order: Order::AddToWhitelist(_)
                    | Order::MakeOperator(_)
                    | Order::Ban { .. }
                    | Order::Kick { .. },
                answer: Ok(Response::Changed(_)),
                ..
            }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerRow {
    pub name: String,
    pub note: String,
}

pub struct PlayersPanel {
    pub id: String,
    tab: Tab,
    /// `None` until they are read.
    lists: Option<PlayerLists>,
    /// What the server said until then.
    early: Vec<Change>,
    /// `None` until the server says.
    online: Option<Online>,
    /// An order is on its way.
    busy: bool,
    /// Why nothing changed.
    note: String,
}

impl PlayersPanel {
    pub fn new(id: String) -> Self {
        Self {
            id,
            tab: Tab::Whitelist,
            lists: None,
            early: Vec::new(),
            online: None,
            busy: false,
            note: String::new(),
        }
    }

    /// The failure is one with details, for the page to show.
    pub(super) fn handle(&mut self, event: Event, status: Status) -> Result<Vec<Effect>, Failure> {
        match event {
            Event::Pick(tab) => {
                self.tab = tab;
                self.note.clear();
                return Ok(self.ask_who_is_online(status));
            }
            Event::Add { .. } if self.tab == Tab::Online => {
                self.note.clear();
                return Ok(self.ask_who_is_online(status));
            }
            Event::Add { name, reason } if self.can_change(status) => {
                let (name, reason) = (typed(&name), typed(&reason));
                return Ok(self.order(match self.tab {
                    Tab::Operators => Order::MakeOperator(name),
                    Tab::Banned => Order::Ban { name, reason },
                    Tab::Whitelist | Tab::Online => Order::AddToWhitelist(name),
                }));
            }
            Event::Act { name, reason } if self.can_change(status) => {
                return Ok(self.order(match self.tab {
                    Tab::Whitelist => Order::RemoveFromWhitelist(name),
                    Tab::Operators => Order::RemoveOperator(name),
                    Tab::Banned => Order::Pardon(name),
                    Tab::Online => Order::Kick {
                        name,
                        reason: typed(&reason),
                    },
                }));
            }
            Event::OnlyListed(on) if self.can_change(status) => {
                return Ok(self.order(Order::OnlyListed(on)));
            }
            Event::Read { id, lists } if id == self.id => {
                let mut lists = lists?;
                self.early.drain(..).for_each(|change| lists.apply(&change));
                self.lists = Some(lists);
            }
            Event::Answered { id, order, answer } if id == self.id => {
                self.take_answer(&order, answer)?;
            }
            // A server that has ended said this before its files were read.
            Event::Told { id, changes } if id == self.id && status != Status::Stopped => {
                changes.iter().for_each(|change| self.apply(change));
                if self.note == NO_CONFIRMATION {
                    self.note.clear();
                }
            }
            // Asked for by a control that was on its way out, or of another server.
            _ => {}
        }
        Ok(Vec::new())
    }

    fn order(&mut self, order: Order) -> Vec<Effect> {
        if let Err(err) = order.check() {
            self.note = err.sentence().to_owned();
            return Vec::new();
        }
        self.note.clear();
        self.busy = true;
        vec![Effect::Order(self.id.clone(), order)]
    }

    fn ask_who_is_online(&self, status: Status) -> Vec<Effect> {
        if self.tab == Tab::Online && status == Status::Running {
            vec![Effect::Order(self.id.clone(), Order::WhoIsOnline)]
        } else {
            Vec::new()
        }
    }

    fn take_answer(
        &mut self,
        order: &Order,
        answer: Result<Response, Failure>,
    ) -> Result<(), Failure> {
        let was_a_look = *order == Order::WhoIsOnline;
        self.busy &= was_a_look;
        match answer {
            Ok(Response::Changed(change)) => {
                self.apply(&change);
                if let Change::Kicked(name) | Change::Banned { name, .. } = &change {
                    self.take_off_line(name);
                }
            }
            Ok(Response::Online(online)) => self.online = Some(online),
            // The player looks at something else by now.
            _ if was_a_look && self.tab != Tab::Online => {}
            Ok(Response::Unchanged(why)) => self.note = why,
            Err(failure) if failure.details.is_empty() => self.note = failure.words,
            Err(failure) => return Err(failure),
        }
        Ok(())
    }

    fn apply(&mut self, change: &Change) {
        match &mut self.lists {
            Some(lists) => lists.apply(change),
            None => self.early.push(change.clone()),
        }
    }

    fn take_off_line(&mut self, name: &str) {
        if let Some(online) = &mut self.online
            && let Some(place) = online
                .names
                .iter()
                .position(|one| one.eq_ignore_ascii_case(name))
        {
            online.names.remove(place);
            online.count = online.count.saturating_sub(1);
        }
    }

    /// The server does something else now.
    pub(super) fn server_is(&mut self, status: Status) -> Vec<Effect> {
        if status != Status::Running {
            self.online = None;
        }
        if status == Status::Stopped {
            // It may know better than its console said.
            return vec![Effect::ReadPlayers(self.id.clone())];
        }
        self.ask_who_is_online(status)
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn only_listed(&self) -> bool {
        self.lists.as_ref().is_some_and(|lists| lists.only_listed)
    }

    pub fn rows(&self) -> Vec<PlayerRow> {
        let Some(lists) = &self.lists else {
            return Vec::new();
        };
        let row = |name: &str, notes: &[&str]| PlayerRow {
            name: name.to_owned(),
            note: notes.join(". "),
        };
        let banned = |name: &str| lists.is_banned(name).then_some(messages::BANNED_TOO);
        match self.tab {
            Tab::Whitelist => {
                let names = lists.whitelist.iter();
                names
                    .map(|name| row(name, banned(name).as_slice()))
                    .collect()
            }
            Tab::Operators => {
                let operators = lists.operators.iter();
                let rows = operators.map(|one| {
                    let level = messages::operator_level(one.level);
                    let level = (one.level != EVERY_COMMAND).then_some(&*level);
                    let notes: Vec<&str> = level.into_iter().chain(banned(&one.name)).collect();
                    row(&one.name, &notes)
                });
                rows.collect()
            }
            Tab::Banned => {
                let banned = lists.banned.iter();
                banned.map(|one| row(&one.name, &[&one.reason])).collect()
            }
            Tab::Online => {
                let online = self.online.iter().flat_map(|online| &online.names);
                online.map(|name| row(name, &[])).collect()
            }
        }
    }

    /// "2 of 20 players online.", or empty.
    pub fn counted(&self) -> String {
        match &self.online {
            Some(online) if self.tab == Tab::Online => {
                messages::players_online(online.count, online.most)
            }
            _ => String::new(),
        }
    }

    /// Where the rows would be. Empty when there are some.
    pub fn in_their_place(&self, status: Status) -> &'static str {
        let is_empty = self.rows().is_empty();
        match (self.tab, &self.lists) {
            _ if !is_empty => "",
            (Tab::Online, _) if status == Status::Stopped => messages::START_TO_SEE,
            // The page says what it waits for.
            (Tab::Online, _) if status != Status::Running => "",
            (Tab::Online, _) => match &self.online {
                None => messages::LOADING,
                Some(online) if online.count == 0 => messages::NOBODY_ONLINE,
                // The count is all there is.
                Some(_) => "",
            },
            (_, None) => messages::LOADING,
            (Tab::Whitelist, _) => messages::NOBODY_LISTED,
            (Tab::Operators, _) => messages::NO_OPERATORS,
            (Tab::Banned, _) => messages::NOBODY_BANNED,
        }
    }

    /// Whether the buttons and the switch work.
    pub fn can_change(&self, status: Status) -> bool {
        let can_be_told = match status {
            Status::Running => true,
            Status::Stopped => self.tab != Tab::Online,
            Status::Starting | Status::Stopping => false,
        };
        can_be_told && !self.busy && self.lists.is_some()
    }
}

/// Without the blanks around it. Anything else that isn't allowed is for core to refuse.
fn typed(text: &str) -> String {
    text.trim_matches(' ').to_owned()
}

/// Why nothing can be changed while the server does this, or empty.
pub fn locks_players(status: Status) -> &'static str {
    match status {
        Status::Starting => WAIT_FOR_START,
        Status::Stopping => WAIT_FOR_STOP,
        Status::Stopped | Status::Running => "",
    }
}

#[cfg(test)]
mod tests;
