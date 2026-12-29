//! The loader of a new server and its version, as the form of an installation has them, from the
//! loaders that this build makes servers with.

use std::collections::HashMap;

use prism_rust_core::loader::{LoaderKind, LoaderVersion, default_version, no_version};

use super::super::Choice;
use crate::messages::{self, Failure};

/// What a loader's server says it has for one version of the game.
enum List {
    Loading,
    Failed(Failure),
    /// Newest first. Empty when it has none for that game.
    Ready(Vec<LoaderVersion>),
}

#[derive(Default)]
pub struct LoaderPicker {
    /// The version of the game, and the loaders there are for a server of it.
    game: String,
    offered: Vec<LoaderKind>,
    kind: Option<LoaderKind>,
    /// Empty until there is a list to take the recommended one from.
    version: String,
    /// What was asked for since the form opened.
    lists: HashMap<(LoaderKind, String), List>,
}

impl LoaderPicker {
    /// Another version of the game starts over with the loader's version.
    pub fn play_on(&mut self, game: &str, offered: Vec<LoaderKind>) {
        if self.game != game {
            game.clone_into(&mut self.game);
            self.version.clear();
        }
        self.offered = offered;
    }

    /// By its uid, or nothing for none.
    pub fn pick(&mut self, uid: &str) {
        let kind = LoaderKind::from_uid(uid);
        if self.kind != kind && !kind.is_some_and(|kind| self.has_none(kind)) {
            self.kind = kind;
            self.version.clear();
        }
    }

    pub fn pick_version(&mut self, version: String) {
        self.version = version;
    }

    /// Takes the recommended version once there is one, and says whose list has to be asked for.
    pub fn fit(&mut self) -> Vec<LoaderKind> {
        if self.version.is_empty()
            && let Some(List::Ready(versions)) = self.list()
            && let Some(version) = default_version(versions)
        {
            self.version = version.version.clone();
        }
        self.ask_for(self.kind)
    }

    /// For the picker's rows, which say who has no version for this game. Those that failed are asked
    /// for again.
    pub fn open(&mut self) -> Vec<LoaderKind> {
        self.forget_the_failed();
        self.ask_for(self.offered.clone())
    }

    pub fn retry(&mut self) {
        self.forget_the_failed();
    }

    fn forget_the_failed(&mut self) {
        self.lists
            .retain(|_, list| !matches!(list, List::Failed(_)));
    }

    fn ask_for(&mut self, kinds: impl IntoIterator<Item = LoaderKind>) -> Vec<LoaderKind> {
        let mut missing = Vec::new();
        for kind in kinds {
            let key = (kind, self.game.clone());
            if self.offered.contains(&kind) && !self.lists.contains_key(&key) {
                self.lists.insert(key, List::Loading);
                missing.push(kind);
            }
        }
        missing
    }

    pub fn set_versions(
        &mut self,
        kind: LoaderKind,
        game: String,
        listed: Result<Vec<LoaderVersion>, Failure>,
    ) {
        let list = listed.map_or_else(List::Failed, List::Ready);
        self.lists.insert((kind, game), list);
    }

    fn list(&self) -> Option<&List> {
        self.lists.get(&(self.kind?, self.game.clone()))
    }

    /// Whether the loader is known to have no version for this game.
    fn has_none(&self, kind: LoaderKind) -> bool {
        let list = self.lists.get(&(kind, self.game.clone()));
        !self.offered.contains(&kind)
            || matches!(list, Some(List::Ready(versions)) if versions.is_empty())
    }

    /// The loader and its version. `Err` while there is a loader and no version of it.
    pub fn picked(&self) -> Result<Option<(LoaderKind, String)>, ()> {
        match self.kind {
            None => Ok(None),
            Some(kind) if self.has_none(kind) || self.version.is_empty() => Err(()),
            Some(kind) => Ok(Some((kind, self.version.clone()))),
        }
    }

    pub fn kinds(&self) -> Vec<Choice> {
        let mut rows = vec![Choice::new("", messages::NO_LOADER, "")];
        rows.extend(self.offered.iter().map(|kind| {
            let blocked = self.has_none(*kind);
            let note = match self.lists.get(&(*kind, self.game.clone())) {
                _ if blocked => messages::NOT_FOR_THIS_VERSION,
                Some(List::Loading) => messages::LOADING,
                _ => "",
            };
            Choice {
                blocked,
                ..Choice::new(kind.uid(), kind.name(), note)
            }
        }));
        rows
    }

    /// The uid of the picked one, or empty.
    pub fn kind(&self) -> &'static str {
        self.kind.map_or("", LoaderKind::uid)
    }

    pub fn kind_text(&self) -> &'static str {
        self.kind.map_or(messages::NO_LOADER, LoaderKind::name)
    }

    /// Newest first.
    pub fn versions(&self) -> Vec<Choice> {
        let Some(List::Ready(versions)) = self.list() else {
            return Vec::new();
        };
        let recommended = default_version(versions);
        let rows = versions.iter().map(|version| {
            let note = messages::about_loader_version(version, Some(version) == recommended);
            Choice::new(&*version.version, &*version.version, note)
        });
        rows.collect()
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn version_text(&self) -> &str {
        match (self.list(), &*self.version) {
            (Some(List::Loading), "") => messages::LOADING_VERSIONS,
            (_, "") => messages::NO_VERSIONS,
            (_, version) => version,
        }
    }

    /// Why there is no version to pick, or empty.
    pub fn problem(&self) -> String {
        match (self.kind, self.list()) {
            (_, Some(List::Failed(failure))) => failure.words.clone(),
            (Some(kind), _) if self.has_none(kind) => {
                no_version(kind, &self.game).sentence().to_owned()
            }
            _ => String::new(),
        }
    }

    pub fn can_retry(&self) -> bool {
        matches!(self.list(), Some(List::Failed(_)))
    }
}
