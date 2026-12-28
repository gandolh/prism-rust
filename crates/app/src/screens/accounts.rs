//! The Accounts screen: the list, the sign-in dialog, the form for an offline profile and the question
//! before an account goes. [`AccountsScreen::handle`] takes what happened and says what to do.

pub mod sign_in;

use prism_rust_core::auth::ChainConfig;
use prism_rust_core::auth::accounts::{
    Account, AccountKind, AccountList, LoadedAccounts, OfflinePolicy,
};
use prism_rust_core::auth::chain::{SignedIn, Step};
use prism_rust_core::auth::secret_store::SecretStore;
use prism_rust_core::auth::{Kind, Secret};
use prism_rust_core::error::Error;
use prism_rust_core::paths::DataPaths;

use self::sign_in::{News, Way};
use crate::messages::{self, Failure};

#[derive(Debug, Clone)]
pub enum Event {
    // From the list.
    AddMicrosoft,
    AddOffline,
    /// An account, by its id.
    Use(String),
    AskRemove(String),
    Retry,
    // From the question.
    Remove,
    Keep,
    // From the form.
    Rename(String),
    Save,
    Leave,
    // From the sign-in dialog.
    UseCode,
    OpenPage,
    Cancel,
    // From the workers.
    /// What core has to say about the list it read.
    Loaded(Result<Vec<&'static str>, Failure>),
    /// The number is the [`Effect::SignIn`]'s.
    SignIn(u32, News),
    /// How a change ended, with core's warning.
    Changed(Result<Option<&'static str>, Failure>),
}

/// What the caller has to do.
#[derive(Debug)]
pub enum Effect {
    Load,
    /// In place of the one that runs.
    SignIn(Way, u32),
    CancelSignIn,
    OpenLink(String),
    Change(Change),
}

#[derive(Debug)]
pub enum Change {
    AddMicrosoft(Box<SignedIn>),
    AddOffline(String),
    Use(String),
    Remove(String),
}

impl Change {
    /// Answers with what the player should hear, as it stands.
    pub async fn apply(self, accounts: &AccountList) -> Result<Option<&'static str>, Error> {
        Ok(match self {
            Self::AddMicrosoft(signed_in) => accounts.add_microsoft(*signed_in).await?.warning,
            Self::AddOffline(name) => {
                accounts.add_offline(&name).await?;
                None
            }
            Self::Use(id) => {
                accounts.set_active(&id).await?;
                None
            }
            Self::Remove(id) => accounts.remove(&id).await?.warning,
        })
    }
}

/// Reads the accounts. Where anybody may play offline, the first start makes a profile of
/// `offline_name`, so that Play works at once. One the player removed doesn't come back.
pub async fn load(
    paths: &DataPaths,
    config: ChainConfig,
    policy: OfflinePolicy,
    passwords: impl SecretStore + 'static,
    offline_name: &str,
) -> Result<LoadedAccounts, Error> {
    let is_first_start = !paths.root.join("accounts.toml").exists();
    let loaded = AccountList::load(paths, config, policy, passwords).await?;
    let accounts = &loaded.accounts;
    if policy == OfflinePolicy::Always
        && is_first_start
        && accounts.list().is_empty()
        && let Err(err) = accounts.add_offline(offline_name).await
    {
        tracing::warn!(
            error = &err as &dyn std::error::Error,
            "no offline profile for the first start"
        );
    }
    Ok(loaded)
}

/// A line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    /// Empty for an offline profile.
    pub state: &'static str,
    /// The player has to do something about its state.
    pub needs_care: bool,
    pub is_active: bool,
}

impl Row {
    fn new(account: &Account, is_active: bool) -> Self {
        let (kind, state, needs_care) = match &account.kind {
            AccountKind::Offline => (messages::OFFLINE, "", false),
            AccountKind::Microsoft(microsoft) => {
                let (state, needs_care) = if microsoft.needs_sign_in {
                    (messages::SIGN_IN_AGAIN, true)
                } else if microsoft.owns_game {
                    (messages::OWNS_GAME, false)
                } else {
                    (messages::OWNS_NO_GAME, true)
                };
                (messages::MICROSOFT, state, needs_care)
            }
        };
        Self {
            id: account.id.clone(),
            name: account.name.clone(),
            kind,
            state,
            needs_care,
            is_active,
        }
    }
}

/// The accounts as they are now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    pub rows: Vec<Row>,
    pub can_add_offline: bool,
}

impl From<&AccountList> for Listed {
    fn from(accounts: &AccountList) -> Self {
        let active = accounts.active().map(|active| active.id);
        let rows = accounts
            .list()
            .iter()
            .map(|account| Row::new(account, active.as_ref() == Some(&account.id)))
            .collect();
        Self {
            rows,
            can_add_offline: accounts.can_use_offline(),
        }
    }
}

enum Dialog {
    SignIn(View),
    Offline {
        name: String,
        problem: Option<Failure>,
    },
    /// Whether to remove the account with this id.
    Remove(String),
}

#[derive(PartialEq)]
enum View {
    Browser,
    /// `None` until Microsoft has sent one.
    Code(Option<(Secret, String)>),
    Step(Step),
}

#[derive(Default)]
pub struct AccountsScreen {
    /// `None` until they are read.
    listed: Option<Listed>,
    dialog: Option<Dialog>,
    /// Counts the sign-ins, so that what an older one still says is nobody's.
    attempt: u32,
    /// A change of the list is on its way.
    busy: bool,
    /// The Play screen is starting a game.
    game_starts: bool,
    /// What core said when the list was read. It holds until the app closes.
    notices: Vec<&'static str>,
    /// What core said about the last change.
    warning: Option<&'static str>,
    status: &'static str,
    problem: Option<Failure>,
}

impl AccountsScreen {
    pub fn handle(&mut self, event: Event) -> Option<Effect> {
        match event {
            Event::AddMicrosoft if self.can_change() => return Some(self.sign_in(Way::Browser)),
            Event::AddOffline if self.can_change() && self.can_add_offline() => {
                self.forget_the_last_change();
                self.dialog = Some(Dialog::Offline {
                    name: String::new(),
                    problem: None,
                });
            }
            Event::Use(id) if self.can_change() => return Some(self.change(Change::Use(id))),
            Event::AskRemove(id) if self.can_change() => {
                self.forget_the_last_change();
                self.dialog = Some(Dialog::Remove(id));
            }
            Event::Retry if self.can_retry() => {
                self.problem = None;
                return Some(Effect::Load);
            }
            Event::Remove if !self.busy && !self.game_starts => {
                if let Some(Dialog::Remove(id)) = self.dialog.take_if(is_question) {
                    return Some(self.change(Change::Remove(id)));
                }
            }
            Event::Keep => {
                self.dialog.take_if(is_question);
            }
            Event::Rename(typed) => {
                if let Some(Dialog::Offline { name, problem }) = &mut self.dialog {
                    *name = typed;
                    *problem = None;
                }
            }
            Event::Save if self.can_save() => {
                if let Some(Dialog::Offline { name, .. }) = &self.dialog {
                    let name = name.trim().to_owned();
                    return Some(self.change(Change::AddOffline(name)));
                }
            }
            Event::Leave if !self.busy => {
                self.dialog
                    .take_if(|dialog| matches!(dialog, Dialog::Offline { .. }));
            }
            Event::UseCode if self.view() == Some(&View::Browser) => {
                return Some(self.sign_in(Way::Code));
            }
            Event::OpenPage => {
                if let Some(View::Code(Some((_, page)))) = self.view() {
                    return Some(Effect::OpenLink(page.clone()));
                }
            }
            Event::Cancel if self.can_cancel() => return Some(self.stop_the_sign_in()),
            Event::Loaded(Ok(warnings)) => {
                if self.listed.is_none() {
                    self.problem = None;
                }
                self.notices = warnings;
            }
            Event::Loaded(Err(failure)) => self.problem = Some(failure),
            Event::SignIn(attempt, news) if attempt == self.attempt && self.can_cancel() => {
                return self.hear(news);
            }
            Event::Changed(changed) => self.end_the_change(changed),
            // Asked for by a control that was on its way out, or said by a sign-in that nobody waits
            // for any more.
            _ => {}
        }
        None
    }

    fn hear(&mut self, news: News) -> Option<Effect> {
        let in_browser = self.view() == Some(&View::Browser);
        let view = match news {
            News::Code { code, page } => View::Code(Some((code, page))),
            News::Step(step) => View::Step(step),
            News::NoBrowser if in_browser => return Some(self.sign_in(Way::Code)),
            News::NoBrowser => return None,
            News::Ended(Ok(signed_in)) => {
                self.busy = true;
                return Some(Effect::Change(Change::AddMicrosoft(signed_in)));
            }
            News::Ended(Err(refusal)) if refusal.kind == Kind::NoListener && in_browser => {
                return Some(self.sign_in(Way::Code));
            }
            News::Ended(Err(refusal)) => {
                self.dialog = None;
                self.problem = Some(Failure {
                    words: messages::no_sign_in(refusal.kind, refusal.general),
                    details: refusal.details,
                });
                return None;
            }
        };
        self.dialog = Some(Dialog::SignIn(view));
        None
    }

    fn sign_in(&mut self, way: Way) -> Effect {
        self.forget_the_last_change();
        self.attempt += 1;
        self.dialog = Some(Dialog::SignIn(match way {
            Way::Browser => View::Browser,
            Way::Code => View::Code(None),
        }));
        Effect::SignIn(way, self.attempt)
    }

    fn stop_the_sign_in(&mut self) -> Effect {
        self.dialog = None;
        self.status = messages::SIGN_IN_CANCELLED;
        Effect::CancelSignIn
    }

    fn change(&mut self, change: Change) -> Effect {
        self.forget_the_last_change();
        self.busy = true;
        Effect::Change(change)
    }

    fn end_the_change(&mut self, changed: Result<Option<&'static str>, Failure>) {
        self.busy = false;
        match (changed, &mut self.dialog) {
            // The player can mend the name.
            (Err(failure), Some(Dialog::Offline { problem, .. })) => *problem = Some(failure),
            (changed, dialog) => {
                *dialog = None;
                match changed {
                    Ok(warning) => self.warning = warning,
                    Err(failure) => self.problem = Some(failure),
                }
            }
        }
    }

    fn forget_the_last_change(&mut self) {
        self.warning = None;
        self.status = "";
        self.problem = None;
    }

    /// The list was read, or changed.
    pub fn set_listed(&mut self, listed: Listed) {
        self.listed = Some(listed);
    }

    /// While a game is being started, nothing may change under it, so a sign-in ends there.
    pub fn set_game_starts(&mut self, starts: bool) -> Option<Effect> {
        self.game_starts = starts;
        (starts && self.can_cancel()).then(|| self.stop_the_sign_in())
    }

    fn view(&self) -> Option<&View> {
        match &self.dialog {
            Some(Dialog::SignIn(view)) => Some(view),
            _ => None,
        }
    }

    fn can_cancel(&self) -> bool {
        self.view().is_some() && !self.busy
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Whether the list's buttons work.
    pub fn can_change(&self) -> bool {
        self.listed.is_some() && self.dialog.is_none() && !self.busy && !self.game_starts
    }

    pub fn can_add_offline(&self) -> bool {
        self.listed
            .as_ref()
            .is_some_and(|listed| listed.can_add_offline)
    }

    /// Whether reading the list once more may help.
    pub fn can_retry(&self) -> bool {
        self.listed.is_none() && self.problem.is_some()
    }

    fn can_save(&self) -> bool {
        !self.busy && !self.game_starts
    }

    pub fn rows(&self) -> &[Row] {
        self.listed.as_ref().map_or(&[], |listed| &listed.rows)
    }

    /// Where the rows would be. Empty when there are some.
    pub fn in_their_place(&self) -> &'static str {
        match &self.listed {
            Some(listed) if listed.rows.is_empty() => messages::NO_ACCOUNTS,
            None if self.problem.is_none() => messages::LOADING,
            _ => "",
        }
    }

    /// The active account's name and kind, for the sidebar. The kind is empty without one.
    pub fn chip(&self) -> (&str, &'static str) {
        match self.rows().iter().find(|row| row.is_active) {
            Some(active) => (&active.name, active.kind),
            None if self.listed.is_none() && self.problem.is_none() => (messages::LOADING, ""),
            None => (messages::NOT_SIGNED_IN, ""),
        }
    }

    /// Core's words, as they stand.
    pub fn notices(&self) -> impl Iterator<Item = &'static str> {
        self.notices.iter().copied().chain(self.warning)
    }

    /// Empty when there is nothing to say.
    pub fn status(&self) -> &'static str {
        self.status
    }

    pub fn problem(&self) -> Option<&Failure> {
        self.problem.as_ref()
    }

    /// Empty when nothing is asked.
    pub fn question(&self) -> String {
        let Some(Dialog::Remove(id)) = &self.dialog else {
            return String::new();
        };
        let name = self.rows().iter().find(|row| row.id == *id);
        messages::remove_question(name.map_or(id, |row| &row.name))
    }

    pub fn sign_in_dialog(&self) -> Option<SignInDialog<'_>> {
        let view = self.view()?;
        let code = match view {
            View::Code(Some((code, _))) => code.expose(),
            _ => "",
        };
        Some(SignInDialog {
            text: match view {
                View::Browser => messages::IN_YOUR_BROWSER.to_owned(),
                View::Code(None) => messages::NO_CODE_YET.to_owned(),
                View::Code(Some((_, page))) => messages::enter_the_code(page),
                View::Step(step) => messages::signing_in(*step).to_owned(),
            },
            code,
            can_use_code: *view == View::Browser,
            can_cancel: self.can_cancel(),
        })
    }

    pub fn form(&self) -> Option<OfflineForm<'_>> {
        match &self.dialog {
            Some(Dialog::Offline { name, problem }) => Some(OfflineForm {
                name,
                problem: problem.as_ref(),
                can_save: self.can_save(),
            }),
            _ => None,
        }
    }
}

fn is_question(dialog: &mut Dialog) -> bool {
    matches!(dialog, Dialog::Remove(_))
}

/// What the open sign-in dialog shows.
pub struct SignInDialog<'a> {
    pub text: String,
    /// Empty when there is none to type.
    pub code: &'a str,
    pub can_use_code: bool,
    pub can_cancel: bool,
}

/// What the open form for an offline profile shows.
pub struct OfflineForm<'a> {
    pub name: &'a str,
    pub problem: Option<&'a Failure>,
    pub can_save: bool,
}

#[cfg(test)]
pub mod tests;
