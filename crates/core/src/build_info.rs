//! What was set when this copy was built. The two secrets come from the build's environment and are
//! never logged or printed.

use std::fmt;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, PartialEq, Eq)]
pub struct BuildInfo {
    pub version: &'static str,
    /// Where a service can reach us, sent in the User-Agent.
    pub ua_contact: Option<&'static str>,
    pub msa_client_id: Option<&'static str>,
    pub curseforge_key: Option<&'static str>,
}

impl BuildInfo {
    pub fn current() -> Self {
        // A build script that exports an empty variable means "not set".
        let set = |value: Option<&'static str>| value.filter(|value| !value.is_empty());
        Self {
            version: VERSION,
            ua_contact: set(option_env!("PRISM_RUST_UA_CONTACT")),
            msa_client_id: set(option_env!("PRISM_RUST_MSA_CLIENT_ID")),
            curseforge_key: set(option_env!("PRISM_RUST_CURSEFORGE_API_KEY")),
        }
    }
}

impl fmt::Debug for BuildInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hidden = |secret: Option<&str>| match secret {
            Some(_) => format_args!("set"),
            None => format_args!("unset"),
        };
        f.debug_struct("BuildInfo")
            .field("version", &self.version)
            .field("ua_contact", &self.ua_contact)
            .field("msa_client_id", &hidden(self.msa_client_id))
            .field("curseforge_key", &hidden(self.curseforge_key))
            .finish()
    }
}

/// The User-Agent every request carries. `contact` is [`BuildInfo::ua_contact`].
pub fn user_agent(contact: Option<&str>) -> String {
    match contact {
        Some(contact) => format!("PrismRust/{VERSION} (+{contact})"),
        None => format!("PrismRust/{VERSION}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_a_secret() {
        let info = BuildInfo {
            version: "9.8.7",
            ua_contact: Some("https://example.org/launcher"),
            msa_client_id: Some("made-up-client-id"),
            curseforge_key: None,
        };
        assert_eq!(
            format!("{info:?}"),
            "BuildInfo { version: \"9.8.7\", ua_contact: Some(\"https://example.org/launcher\"), \
             msa_client_id: set, curseforge_key: unset }"
        );
    }
}
