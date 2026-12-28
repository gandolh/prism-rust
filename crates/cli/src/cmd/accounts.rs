use prism_rust_core::auth::ChainConfig;
use prism_rust_core::auth::accounts::{
    Account, AccountKind, AccountList, OfflinePolicy, check_keyring,
};
use prism_rust_core::auth::secret_store::KeyringStore;
use prism_rust_core::build_info::BuildInfo;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::lock::DataLock;

use super::Context;

/// List, add, choose and remove accounts
#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Print each account's id, name and kind, with a star before the active one
    List,
    /// Add a profile that plays without an account
    AddOffline { name: String },
    /// Make an account the active one
    Use { id: String },
    /// Remove an account and its saved sign-in
    Remove { id: String },
    /// Try the system's password store with a made-up secret, which is deleted again
    KeyringCheck,
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    let _lock = DataLock::acquire(&context.paths)?;
    if matches!(args.action, Action::KeyringCheck) {
        println!("Keyring: works ({} parts)", check_keyring().await?);
        return Ok(());
    }
    let config = ChainConfig::new(BuildInfo::current().msa_client_id, Endpoints::live()?);
    let loaded =
        AccountList::load(&context.paths, config, OfflinePolicy::Always, KeyringStore).await?;
    for warning in loaded.warnings {
        eprintln!("{warning}");
    }
    let accounts = loaded.accounts;
    match args.action {
        Action::List => {
            let listed = accounts.list();
            if listed.is_empty() {
                println!("No accounts yet.");
            }
            let active = accounts.active().map(|account| account.id);
            for account in &listed {
                println!("{}", line(account, active.as_ref() == Some(&account.id)));
            }
        }
        Action::AddOffline { name } => {
            let added = accounts.add_offline(&name).await?;
            println!("Added {} ({}).", added.name, added.id);
        }
        Action::Use { id } => {
            accounts.set_active(&id).await?;
            println!("{id} is the active account.");
        }
        Action::Remove { id } => {
            let removed = accounts.remove(&id).await?;
            println!("Removed {id}.");
            if let Some(warning) = removed.warning {
                eprintln!("{warning}");
            }
        }
        Action::KeyringCheck => {}
    }
    Ok(())
}

fn line(account: &Account, is_active: bool) -> String {
    let mark = if is_active { '*' } else { ' ' };
    let kind = match &account.kind {
        AccountKind::Offline => "offline".to_owned(),
        AccountKind::Microsoft(microsoft) => {
            let owns = if microsoft.owns_game {
                "owns Minecraft"
            } else {
                "doesn't own Minecraft"
            };
            let sign_in = if microsoft.needs_sign_in {
                ", sign in again"
            } else {
                ""
            };
            format!("Microsoft, {owns}{sign_in}")
        }
    };
    format!("{mark} {}  {}: {kind}", account.id, account.name)
}
