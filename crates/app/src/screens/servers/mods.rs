//! The mods of one server, and the part of the Servers screen that is about them.

use std::collections::HashMap;
use std::path::PathBuf;

use prism_rust_core::mods::{Allow, Fit, Question};
use prism_rust_core::server::mods::{Notes, ServerMod, ServerSide};

use super::{Asking, Effect, ServersScreen, Status, View};
use crate::messages::{self, Failure};
use crate::picker::Picked;

#[derive(Debug, Clone)]
pub enum Event {
    // From the panel. A mod goes by its file.
    Add,
    Switch {
        file: String,
        on: bool,
    },
    AskRemove(String),
    Picked(Picked),
    /// What is in the folder. `round` says which question this answers.
    Listed {
        round: u32,
        /// Modrinth was asked too. Otherwise the mods alone say where they run.
        by_modrinth: bool,
        mods: Result<Vec<ServerMod>, Failure>,
    },
    /// How a change of this server's folder ended, or what to ask first.
    Changed {
        server: String,
        change: Change,
        ended: Result<Option<Question>, Failure>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Switch { file: String, on: bool },
    Remove(String),
    Add { source: PathBuf, allow: Allow },
}

pub struct ModsPanel {
    /// The server's.
    pub id: String,
    /// `None` until they are read.
    mods: Option<Vec<ServerMod>>,
    round: u32,
    /// What Modrinth said last, by the jar's name. It stays while Modrinth is asked again.
    sides: HashMap<String, ServerSide>,
    /// A change is on its way.
    busy: bool,
}

/// A line of the list: a mod, or a sentence alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub sentence: String,
    pub file: String,
    pub name: String,
    pub version: String,
    pub about: String,
    /// It won't work as it is.
    pub is_misfit: bool,
    pub on: bool,
}

impl ModsPanel {
    fn new(id: String) -> Self {
        Self {
            id,
            mods: None,
            round: 0,
            sides: HashMap::new(),
            busy: false,
        }
    }

    fn read(&mut self) -> Effect {
        self.round += 1;
        Effect::ReadMods(self.id.clone(), self.round)
    }

    fn list(&mut self, mut mods: Vec<ServerMod>, by_modrinth: bool) {
        for one in &mut mods {
            let jar = jar_name(&one.info.file_name).to_owned();
            if by_modrinth {
                self.sides.insert(jar, one.side);
            } else if let Some(side) = self.sides.get(&jar) {
                one.side = *side;
            }
        }
        self.mods = Some(mods);
    }
}

fn jar_name(file: &str) -> &str {
    file.trim_end_matches(".disabled")
}

impl ServersScreen {
    pub(super) fn open_mods(&mut self, id: String) -> Vec<Effect> {
        self.problem
            .take_if(|problem| problem.id.as_ref() != Some(&id));
        let mut panel = ModsPanel::new(id);
        let read = panel.read();
        self.view = View::Mods(Box::new(panel));
        vec![read]
    }

    pub(super) fn change_mods(&mut self, event: Event) -> Vec<Effect> {
        if let Event::Changed {
            server,
            ended: Err(failure),
            ..
        } = &event
        {
            // Also when the player has left the panel since.
            self.fail(Some(server.clone()), failure.clone());
        }
        let can_change = self.can_change_mods();
        let View::Mods(panel) = &mut self.view else {
            return Vec::new();
        };
        let id = panel.id.clone();
        match event {
            Event::Add if can_change => {
                self.problem = None;
                return vec![Effect::AskForMod];
            }
            Event::Switch { file, on } if can_change => {
                return self.start_change(Change::Switch { file, on });
            }
            Event::AskRemove(file) if can_change => {
                let mods = panel.mods.iter().flatten();
                let mut names = mods.map(|one| &one.info);
                let info = names.find(|info| info.file_name == file);
                let name = info.map_or_else(|| file.clone(), |info| info.name.clone());
                self.problem = None;
                self.asking = Some(Asking::RemoveMod { file, name });
            }
            Event::Picked(Picked::File(source)) if can_change => {
                let allow = Allow::default();
                return self.start_change(Change::Add { source, allow });
            }
            Event::Picked(Picked::NotOpened) => {
                self.fail(Some(id), Failure::plain(messages::NO_SERVER_MOD_PICKER));
            }
            Event::Listed {
                round,
                by_modrinth,
                mods,
            } if round == panel.round => match mods {
                Ok(mods) => panel.list(mods, by_modrinth),
                Err(failure) => self.fail(Some(id), failure),
            },
            Event::Changed {
                server,
                change,
                ended,
            } if server == id => {
                panel.busy = false;
                match (ended, change) {
                    (Ok(Some(question)), Change::Add { source, allow }) => {
                        self.asking = Some(Asking::AddMod {
                            source,
                            allow,
                            question,
                        });
                    }
                    _ => return vec![panel.read()],
                }
            }
            // Asked for by a control that was on its way out.
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn start_change(&mut self, change: Change) -> Vec<Effect> {
        if !self.can_change_mods() {
            return Vec::new();
        }
        self.problem = None;
        let View::Mods(panel) = &mut self.view else {
            return Vec::new();
        };
        panel.busy = true;
        vec![Effect::ChangeMods(panel.id.clone(), change)]
    }

    pub fn mods(&self) -> Option<&ModsPanel> {
        match &self.view {
            View::Mods(panel) => Some(panel),
            _ => None,
        }
    }

    /// Whether the server of the open panel is stopped and no change of its mods is on its way.
    pub fn can_change_mods(&self) -> bool {
        self.mods()
            .is_some_and(|panel| !panel.busy && self.status(&panel.id) == Status::Stopped)
    }

    /// Why no mod can be changed now, or empty.
    pub fn locks_mods(&self) -> &'static str {
        match self.mods() {
            Some(panel) if self.status(&panel.id) != Status::Stopped => messages::STOP_BEFORE_MODS,
            _ => "",
        }
    }

    /// What wasn't put on this server when it was made and what is there on trial, then its mods.
    pub fn mod_lines(&self) -> Vec<Line> {
        let Some(panel) = self.mods() else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        if let Some(notes) = self.notes.get(&panel.id) {
            let left_out = notes.left_out.iter();
            let left_out = left_out.map(|one| messages::left_out(&one.file, &one.why.text()));
            let unsure = notes
                .unsure
                .iter()
                .map(|file| Notes::unsure_text(file) + ".");
            lines.extend(left_out.chain(unsure).map(|sentence| Line {
                sentence,
                ..Line::default()
            }));
        }
        lines.extend(panel.mods.iter().flatten().map(|one| {
            let info = &one.info;
            let fits = info.fit != Fit::No;
            Line {
                sentence: String::new(),
                file: info.file_name.clone(),
                name: info.name.clone(),
                version: info.version_text().to_owned(),
                about: if fits {
                    one.side.text().to_owned()
                } else {
                    info.fit_text()
                },
                is_misfit: !fits || one.side == ServerSide::No,
                on: info.enabled,
            }
        }));
        lines
    }

    /// Where the mods would be, or empty.
    pub fn in_the_mods_place(&self) -> &'static str {
        match self.mods().map(|panel| &panel.mods) {
            Some(Some(mods)) if mods.is_empty() => messages::NO_MODS,
            Some(None) if self.problem.is_none() => messages::LOADING,
            _ => "",
        }
    }
}
