use prism_rust_core::auth::{ChainConfig, LoginApi, chain, msa};
use prism_rust_core::build_info::BuildInfo;
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::task::spawn_job;
use tokio::runtime::Handle;

use super::Context;

/// Sign in with a Microsoft account by typing a code on Microsoft's page. Nothing is saved
#[derive(clap::Args)]
pub struct Args {
    /// Which of Minecraft's two login services to ask
    #[arg(long, value_enum, default_value = "launcher")]
    login_api: Login,
    /// Ask this server instead of the real services
    #[cfg(debug_assertions)]
    #[arg(long, value_name = "URL")]
    services: Option<String>,
    /// Use this Microsoft client ID instead of the build's
    #[cfg(debug_assertions)]
    #[arg(long, value_name = "ID")]
    client_id: Option<String>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Login {
    /// Prism Launcher's
    Launcher,
    /// The one the Minecraft Wiki documents
    Xbox,
}

pub async fn run(args: Args, _context: &Context) -> anyhow::Result<()> {
    let config = config(&args)?;
    let job = spawn_job(&Handle::current(), |ctx| async move {
        let show = |code: &msa::DeviceCode| println!("{}", code.message);
        let tokens = msa::device_code_sign_in(&config, show, &ctx.cancel).await?;
        Ok(chain::finish(&config, tokens, |_| (), &ctx.cancel).await?)
    });
    let signed_in = job.wait().await?;
    println!(
        "Signed in as {}. Owns Minecraft: yes. Refresh token: {} characters.",
        signed_in.profile.name,
        signed_in.refresh_token.expose().chars().count()
    );
    Ok(())
}

fn config(args: &Args) -> anyhow::Result<ChainConfig> {
    let built_in = BuildInfo::current().msa_client_id;
    #[cfg(debug_assertions)]
    let (client_id, endpoints) = (
        args.client_id.as_deref().or(built_in),
        match &args.services {
            Some(url) => Endpoints::mock(url)?,
            None => Endpoints::live()?,
        },
    );
    #[cfg(not(debug_assertions))]
    let (client_id, endpoints) = (built_in, Endpoints::live()?);
    Ok(ChainConfig {
        login_api: match args.login_api {
            Login::Launcher => LoginApi::Launcher,
            Login::Xbox => LoginApi::Xbox,
        },
        ..ChainConfig::new(client_id, endpoints)
    })
}
