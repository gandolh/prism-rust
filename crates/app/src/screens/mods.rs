//! The Mods screen: the mods of the installation picked on Play, and the question before one is
//! removed, replaced or added where it won't load. [`ModsScreen::handle`] takes what happened and
//! says what to do.

pub mod find;

use std::path::PathBuf;

use prism_rust_core::installation::Installation;
use prism_rust_core::mods::{Allow, Fit, ModInfo, Question, doubles};

use crate::messages::{self, Failure};
use crate::picker::Picked;
use find::FindScreen;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    // From the page.
    /// It is shown now.
    Open,
    Refresh,
    AddFromFile,
    OpenFolder,
    /// A mod, by its file.
    Switch {
        file: String,
        on: bool,
    },
    AskRemove(String),
    // From the question.
    Yes,
    No,
    // From the workers.
    Picked(Picked),
    /// What is in the folder of the installation with this id.
    Listed {
        installation: String,
        mods: Result<Vec<ModInfo>, Failure>,
    },
    /// The change is done, or needs a yes first. The new list came before this.
    Changed {
        installation: String,
        change: Change,
        ended: Result<Option<Question>, Failure>,
    },
    FolderNotOpened(Failure),
}

/// What the caller has to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Read the folder.
    Read(Installation),
    Change(Installation, Change),
    PickFile,
    OpenFolder(Installation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Switch {
        file: String,
        on: bool,
    },
    Remove(String),
    Add {
        source: PathBuf,
        allow: Allow,
        /// The first of the files it replaces.
        old: Option<String>,
    },
}

impl Change {
    /// The file that another program would hold.
    pub fn file(&self) -> String {
        match self {
            Self::Switch { file, .. } | Self::Remove(file) => file.clone(),
            Self::Add { old: Some(old), .. } => old.clone(),
            Self::Add { source, .. } => {
                let name = source.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
        }
    }
}

enum Asking {
    Remove(ModInfo),
    Add {
        source: PathBuf,
        allow: Allow,
        question: Question,
    },
}

/// A question as the page shows it.
pub struct Asked {
    pub text: String,
    pub yes: &'static str,
    pub no: &'static str,
    /// The yes only deletes.
    pub deletes: bool,
}

/// A line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub file: String,
    pub name: String,
    pub version: String,
    pub fit: String,
    /// It is made for another loader.
    pub is_misfit: bool,
    pub on: bool,
}

#[derive(Default)]
pub struct ModsScreen {
    installation: Option<Installation>,
    /// `None` until they are read.
    mods: Option<Vec<ModInfo>>,
    asking: Option<Asking>,
    /// The id of the installation the file dialog was opened for.
    picking_for: Option<String>,
    on_their_way: Vec<Change>,
    /// The Play screen is starting a game.
    game_starts: bool,
    problem: Option<Failure>,
    find: FindScreen,
}

impl ModsScreen {
    /// Says whether it is another one, or another version of it. Then its mods aren't read yet.
    pub fn set_installation(&mut self, installation: Option<&Installation>) -> bool {
        if self.installation.as_ref() == installation {
            return false;
        }
        self.installation = installation.cloned();
        self.mods = None;
        self.asking = None;
        self.problem = None;
        self.find.leave();
        true
    }

    /// The view that finds mods, over the list.
    pub fn find(&self) -> &FindScreen {
        &self.find
    }

    pub fn handle_find(&mut self, event: find::Event) -> Vec<find::Effect> {
        // Its row says so while that view is open.
        if let find::Event::Ended(Err(failure)) = &event
            && !self.find.is_open()
        {
            self.problem = Some(failure.clone());
        }
        let can_install = self.can_install();
        self.find
            .handle(event, self.installation.as_ref(), can_install)
    }

    /// Whether the folder can take new mods: no game starts, and no other change is on its way.
    pub fn can_install(&self) -> bool {
        !self.game_starts && self.on_their_way.is_empty()
    }

    /// Says whether that is news.
    pub fn set_game_starts(&mut self, starts: bool) -> bool {
        std::mem::replace(&mut self.game_starts, starts) != starts
    }

    pub fn handle(&mut self, event: Event) -> Option<Effect> {
        match event {
            Event::Open | Event::Refresh => {
                self.problem = None;
                return self.installation.clone().map(Effect::Read);
            }
            Event::OpenFolder => {
                self.problem = None;
                return self.installation.clone().map(Effect::OpenFolder);
            }
            Event::AddFromFile if self.can_add() => {
                self.problem = None;
                self.picking_for = self.id().map(str::to_owned);
                return Some(Effect::PickFile);
            }
            Event::Switch { file, on } if self.can_change() => {
                return self.start(Change::Switch { file, on });
            }
            Event::AskRemove(file) if self.can_change() => {
                self.problem = None;
                let found = self.mods.iter().flatten().find(|one| one.file_name == file);
                self.asking = Some(Asking::Remove(found?.clone()));
            }
            Event::Yes if !self.game_starts => return self.agree(),
            Event::No => self.asking = None,
            Event::Picked(picked) => return self.take(picked),
            Event::Listed { installation, mods } if self.id() == Some(&installation) => {
                match mods {
                    Ok(mods) => self.mods = Some(mods),
                    Err(failure) => self.problem = Some(failure),
                }
            }
            Event::Changed {
                installation,
                change,
                ended,
            } => {
                self.on_their_way.retain(|other| *other != change);
                match (ended, change) {
                    (Err(failure), _) => self.problem = Some(failure),
                    (Ok(Some(question)), Change::Add { source, allow, .. })
                        if self.id() == Some(&installation) =>
                    {
                        self.asking = Some(Asking::Add {
                            source,
                            allow,
                            question,
                        });
                    }
                    _ => {}
                }
            }
            Event::FolderNotOpened(failure) => self.problem = Some(failure),
            // For an installation that was picked before, or by a control that was on its way out.
            Event::Listed { .. }
            | Event::AddFromFile
            | Event::Switch { .. }
            | Event::AskRemove(_)
            | Event::Yes => {}
        }
        None
    }

    fn id(&self) -> Option<&str> {
        Some(&self.installation.as_ref()?.id)
    }

    /// Core makes one change at a time, so others may be waiting. A second click on the same file
    /// asks for nothing new.
    fn start(&mut self, change: Change) -> Option<Effect> {
        self.problem = None;
        let file = change.file();
        if self.on_their_way.iter().any(|other| other.file() == file) {
            return None;
        }
        let installation = self.installation.clone()?;
        self.on_their_way.push(change.clone());
        Some(Effect::Change(installation, change))
    }

    fn agree(&mut self) -> Option<Effect> {
        let change = match self.asking.take()? {
            Asking::Remove(one) => Change::Remove(one.file_name),
            Asking::Add {
                source,
                mut allow,
                question,
            } => {
                let old = match question {
                    Question::Misfit { .. } => {
                        allow.misfit = true;
                        None
                    }
                    Question::Replace { old, .. } => {
                        allow.replace = true;
                        old.into_iter().next()
                    }
                };
                Change::Add { source, allow, old }
            }
        };
        self.start(change)
    }

    fn take(&mut self, picked: Picked) -> Option<Effect> {
        // Another installation may have been picked behind the dialog: the file wasn't for that one.
        let is_for_this = self.picking_for.take().as_deref() == self.id();
        match picked {
            Picked::File(_) if self.game_starts => {
                self.problem = Some(Failure::plain(messages::CLOSE_MINECRAFT));
            }
            Picked::File(source) if is_for_this => {
                self.asking = None;
                return self.start(Change::Add {
                    source,
                    allow: Allow::default(),
                    old: None,
                });
            }
            Picked::NotOpened => self.problem = Some(Failure::plain(messages::NO_PICKER)),
            Picked::File(_) | Picked::Nothing => {}
        }
        None
    }

    /// The installation's name and what it plays.
    pub fn heading(&self) -> String {
        let installation = self.installation.as_ref();
        installation.map_or_else(String::new, |one| {
            format!("{}, {}", one.name, messages::what_it_plays(one))
        })
    }

    /// Why no mod loads. Empty when they do.
    pub fn no_loader(&self) -> &'static str {
        match &self.installation {
            Some(installation) if installation.loader().is_none() => messages::MODS_NEED_A_LOADER,
            _ => "",
        }
    }

    pub fn has_installation(&self) -> bool {
        self.installation.is_some()
    }

    pub fn can_change(&self) -> bool {
        self.mods.is_some() && self.asking.is_none() && !self.game_starts && !self.find.is_busy()
    }

    pub fn can_add(&self) -> bool {
        self.can_change() && self.picking_for.is_none()
    }

    /// Whether a change is on its way. A game that starts now could miss it.
    pub fn is_busy(&self) -> bool {
        !self.on_their_way.is_empty() || self.find.is_busy()
    }

    /// For each mod that several files hold.
    pub fn warnings(&self) -> Vec<String> {
        self.mods.as_deref().map(doubles).unwrap_or_default()
    }

    pub fn rows(&self) -> Vec<Row> {
        let mods = self.mods.iter().flatten();
        mods.map(|one| Row {
            file: one.file_name.clone(),
            name: one.name.clone(),
            version: one.version_text().to_owned(),
            fit: one.fit_text(),
            is_misfit: one.fit == Fit::No,
            on: one.enabled,
        })
        .collect()
    }

    /// Where the rows would be. Empty when there are some.
    pub fn in_their_place(&self) -> &'static str {
        match &self.mods {
            _ if self.installation.is_none() => messages::NO_INSTALLATIONS,
            Some(mods) if mods.is_empty() => messages::NO_MODS,
            None if self.problem.is_none() => messages::LOADING,
            _ => "",
        }
    }

    pub fn question(&self) -> Option<Asked> {
        Some(match self.asking.as_ref()? {
            Asking::Remove(one) => Asked {
                text: messages::remove_mod_question(&one.name, &one.file_name),
                yes: "Remove",
                no: "Keep",
                deletes: true,
            },
            Asking::Add { question, .. } => Asked {
                text: question.sentence(),
                yes: match question {
                    Question::Misfit { .. } => "Add anyway",
                    Question::Replace { .. } => "Replace",
                },
                no: "Cancel",
                deletes: false,
            },
        })
    }

    pub fn problem(&self) -> Option<&Failure> {
        self.problem.as_ref()
    }
}

#[cfg(test)]
mod tests;
