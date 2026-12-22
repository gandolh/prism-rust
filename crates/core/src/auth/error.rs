//! Why a sign-in failed.

use crate::error::{Error as CoreError, ErrorKind};
use crate::net::client::kind_of;

type Source = Box<dyn std::error::Error + Send + Sync>;

/// What stopped a sign-in. The words for a player are the caller's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// This build has no client ID.
    NotAvailable,
    /// Microsoft doesn't know this build's client ID.
    AppNotRegistered,
    /// Mojang hasn't approved this build's client ID.
    AppNotApproved,
    /// The player, or the caller's cancel token.
    Cancelled,
    /// The player refused the device code on Microsoft's page.
    Declined,
    /// Nobody finished signing in while the device code, or the wait for the browser, lasted.
    CodeExpired,
    /// Nothing can listen for the browser here. The device code flow still works.
    NoListener,
    /// `code` is Xbox's own `XErr`.
    Xbox {
        refusal: XboxRefusal,
        code: u64,
    },
    NotOwned,
    /// The account owns the game and has never picked a player name.
    NoProfileName,
    RateLimited,
    /// The saved sign-in is no longer good. Trying again won't help; signing in will.
    SignInAgain,
    /// A server error or a timeout. The saved sign-in is still good.
    ServiceDown,
    /// The saved sign-in is still good.
    Offline,
    /// An answer that makes no sense here, or that belongs to another sign-in.
    Protocol,
}

/// Why XSTS refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XboxRefusal {
    Banned,
    /// A parent's settings block online play.
    ParentalControls,
    NoXboxProfile,
    TermsNotAccepted,
    CountryNotSupported,
    ProofOfAge,
    /// The wiki reads this as an age check too, Prism as a limit on playing time.
    ProofOfAgeOrPlaytime,
    /// A child's account that is in no Microsoft family.
    ChildWithoutFamily,
    InvalidRequest,
    Other,
}

impl XboxRefusal {
    pub fn from_code(code: u64) -> Self {
        match code {
            2148916227 => Self::Banned,
            2148916229 => Self::ParentalControls,
            2148916233 => Self::NoXboxProfile,
            2148916234 => Self::TermsNotAccepted,
            2148916235 => Self::CountryNotSupported,
            2148916236 => Self::ProofOfAge,
            2148916237 => Self::ProofOfAgeOrPlaytime,
            2148916238 => Self::ChildWithoutFamily,
            2148916262 => Self::InvalidRequest,
            _ => Self::Other,
        }
    }
}

/// Displays as what happened, for the details a player copies. It never holds a token, a code or
/// the client ID: whoever makes one says which call failed and how, not what was sent.
#[derive(Debug, thiserror::Error)]
#[error("{detail}")]
pub struct Error {
    kind: Kind,
    detail: String,
    source: Option<Source>,
}

impl Error {
    pub(super) fn new(kind: Kind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            source: None,
        }
    }

    #[must_use]
    pub(super) fn with_source(mut self, source: impl Into<Source>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// A request, or its answer, that broke on the way.
    pub(super) fn network(call: &str, err: reqwest::Error) -> Self {
        let kind = if err.is_timeout() {
            Kind::ServiceDown
        } else {
            match kind_of(&err) {
                ErrorKind::Offline | ErrorKind::ClockWrong => Kind::Offline,
                _ => Kind::Protocol,
            }
        };
        Self::new(kind, format!("{call}: no answer")).with_source(err.without_url())
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }
}

impl From<Error> for CoreError {
    fn from(err: Error) -> Self {
        let kind = match err.kind {
            Kind::NotAvailable | Kind::AppNotRegistered | Kind::AppNotApproved => {
                let sentence = "Sign-in isn't available in this build.";
                return Self::new(ErrorKind::Unsupported, sentence).with_source(err);
            }
            Kind::Cancelled | Kind::Declined => ErrorKind::Cancelled,
            Kind::ServiceDown | Kind::RateLimited => ErrorKind::ServerDown,
            Kind::Offline if kind_of(&err) == ErrorKind::ClockWrong => ErrorKind::ClockWrong,
            Kind::Offline => ErrorKind::Offline,
            Kind::CodeExpired
            | Kind::NoListener
            | Kind::Xbox { .. }
            | Kind::NotOwned
            | Kind::NoProfileName
            | Kind::SignInAgain
            | Kind::Protocol => ErrorKind::Other,
        };
        Self::new(kind, "sign-in failed").with_source(err)
    }
}

#[cfg(test)]
mod tests {
    use rustls::CertificateError;

    use super::*;

    #[test]
    fn a_wrong_clock_keeps_its_own_words() {
        let expired = rustls::Error::InvalidCertificate(CertificateError::Expired);
        let core = |source: Source| {
            let err = Error::new(Kind::Offline, "the Microsoft token: no answer");
            CoreError::from(err.with_source(source)).kind()
        };
        assert_eq!(core(expired.into()), ErrorKind::ClockWrong);
        assert_eq!(core("no route".into()), ErrorKind::Offline);
    }
}
