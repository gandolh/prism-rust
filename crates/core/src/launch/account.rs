//! Who plays: a profile, as the words the game is started with.

use super::args::Player;
use super::mask::Mask;
use super::{LaunchProfile, offline};
use crate::auth::Secret;
use crate::auth::accounts::{self, AccountList, Session};
use crate::auth::chain::Profile;
use crate::error::{Error, ErrorKind};
use crate::task::JobContext;

/// Signs a saved account in again if it has to. What the player should hear goes out as the job's
/// warnings.
pub(super) async fn player(
    profile: &LaunchProfile,
    accounts: Option<&AccountList>,
    job_ctx: &JobContext,
) -> Result<Player, Error> {
    let (id, accounts) = match (profile, accounts) {
        (LaunchProfile::Offline { name }, accounts) => {
            if let Some(accounts) = accounts {
                accounts.check_offline()?;
            }
            return offline::player(name);
        }
        (LaunchProfile::Account { .. }, None) => return Err(accounts::no_account()),
        (LaunchProfile::Account { id }, Some(accounts)) => (id, accounts),
    };
    let ready = tokio::select! {
        ready = accounts.sign_in(id) => ready?,
        () = job_ctx.cancel.cancelled() => {
            return Err(Error::new(ErrorKind::Cancelled, "signing in"));
        }
    };
    for warning in ready.warnings {
        job_ctx.warn(warning);
    }
    match ready.session {
        Session::Online { profile, token } => Ok(online(profile, &token)),
        Session::OfflineMode { profile } => Ok(offline_mode(profile)),
        Session::Offline { name } => offline::player(&name),
    }
}

fn online(Profile { uuid, name }: Profile, token: &Secret) -> Player {
    Player {
        name,
        uuid,
        access_token: token.expose().to_owned(),
        session: format!("token:{}:{}", token.expose(), uuid.simple()),
        user_type: "msa",
        mask: Mask::new(uuid, Some(token)),
    }
}

/// The account's own name and id, so its worlds know the player, and nothing a server would take.
fn offline_mode(Profile { uuid, name }: Profile) -> Player {
    Player {
        name,
        uuid,
        access_token: offline::NO_TOKEN.to_owned(),
        session: offline::NO_SESSION.to_owned(),
        user_type: "msa",
        mask: Mask::new(uuid, None),
    }
}
