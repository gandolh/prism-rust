//! A sign-in, as the dialog sees it: started, cancelled, and heard from. Core does the signing in.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use prism_rust_core::auth::chain::{SignedIn, Step, finish};
use prism_rust_core::auth::msa::{browser_sign_in, device_code_sign_in};
use prism_rust_core::auth::{self, ChainConfig, Kind, Secret};
use prism_rust_core::error::{Error, ErrorKind};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::messages;
use crate::panics::newest_log;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Browser,
    /// A code the player types on Microsoft's page, on any device.
    Code,
}

#[derive(Debug, Clone)]
pub enum News {
    Code {
        /// For the player's eyes only.
        code: Secret,
        page: String,
    },
    /// The system couldn't open one.
    NoBrowser,
    Step(Step),
    /// The last news of a sign-in.
    Ended(Result<Box<SignedIn>, Refusal>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub kind: Kind,
    /// The same in core's own terms, which tell a wrong clock from a missing network.
    pub general: ErrorKind,
    /// For the player to copy.
    pub details: String,
}

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// One sign-in at a time. Neither call waits.
pub trait SignInFlow {
    /// Ends the one that runs, if any, and starts another. `tell` hears how it goes.
    fn start(&self, way: Way, tell: Tell);
    fn cancel(&self);
}

pub struct CoreSignIn {
    config: ChainConfig,
    logs: PathBuf,
    runtime: Handle,
    running: RefCell<CancellationToken>,
}

impl CoreSignIn {
    pub fn new(config: ChainConfig, logs: PathBuf, runtime: Handle) -> Self {
        Self {
            config,
            logs,
            runtime,
            running: RefCell::default(),
        }
    }

    fn refusal(err: auth::Error, logs: PathBuf) -> Refusal {
        let kind = err.kind();
        if kind != Kind::Cancelled {
            tracing::warn!(error = &err as &dyn std::error::Error, "no sign-in");
        }
        let err = Error::from(err);
        Refusal {
            kind,
            general: err.kind(),
            details: messages::details(&err, &newest_log(&logs)),
        }
    }
}

impl SignInFlow for CoreSignIn {
    fn start(&self, way: Way, tell: Tell) {
        let cancel = CancellationToken::new();
        self.running.replace(cancel.clone()).cancel();
        let (config, logs) = (self.config.clone(), self.logs.clone());
        self.runtime.spawn(async move {
            let signed_in = sign_in(&config, way, &tell, &cancel).await;
            tell(News::Ended(
                signed_in
                    .map(Box::new)
                    .map_err(|err| Self::refusal(err, logs)),
            ));
        });
    }

    fn cancel(&self) {
        self.running.borrow().cancel();
    }
}

async fn sign_in(
    config: &ChainConfig,
    way: Way,
    tell: &Tell,
    cancel: &CancellationToken,
) -> Result<SignedIn, auth::Error> {
    let tokens = match way {
        Way::Browser => browser_sign_in(config, |page| open_browser(page, tell), cancel).await?,
        Way::Code => {
            let show = |code: &auth::msa::DeviceCode| {
                tell(News::Code {
                    code: Secret::new(&*code.user_code),
                    page: code.verification_uri.clone(),
                });
            };
            device_code_sign_in(config, show, cancel).await?
        }
    };
    finish(config, tokens, |step| tell(News::Step(step)), cancel).await
}

fn open_browser(page: &str, tell: &Tell) {
    let (page, tell) = (page.to_owned(), Arc::clone(tell));
    tokio::task::spawn_blocking(move || {
        if let Err(err) = crate::outside::open(page) {
            // The error's text can hold the address, and that the client ID.
            tracing::warn!("no browser could be opened: {}", err.kind());
            tell(News::NoBrowser);
        }
    });
}
