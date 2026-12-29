//! Every server the launcher talks to, in one value, so that tests and overrides swap them all.

use reqwest::Url;

use crate::error::{Error, ErrorKind};

/// One line per host: its field and its real address. Paths, such as `v2/` on Modrinth's API, are
/// the caller's.
macro_rules! endpoints {
    ($($(#[$doc:meta])* $field:ident: $default:literal,)+) => {
        /// The base URL of each host, ending in `/`: `endpoints.piston_meta.join("mc/...")`.
        /// Absolute URLs on the real hosts, which Mojang's JSON is full of, follow the same bases
        /// through [`Endpoints::resolve`].
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct Endpoints {
            $($(#[$doc])* pub $field: Url,)+
            /// Set by [`Endpoints::mock`]: the only server allowed.
            only: Option<Url>,
        }

        impl Endpoints {
            /// The real servers.
            pub fn live() -> Result<Self, Error> {
                Ok(Self { $($field: parse($default)?,)+ only: None })
            }

            /// Maps every host to `<base>/<host>/` and turns on strict mode: a URL on any server but
            /// `base` is refused, so a test never reaches the network by accident.
            pub fn mock(base: &str) -> Result<Self, Error> {
                let base = base.trim_end_matches('/');
                let mocked = |real: &str| parse(&real.replacen("https:/", base, 1));
                Ok(Self { $($field: mocked($default)?,)+ only: Some(parse(base)?) })
            }

            fn base_for(&self, url: &Url) -> Option<&Url> {
                let host = url.host_str()?;
                if url.port().is_some() {
                    return None;
                }
                $(if $default.trim_start_matches("https://").trim_end_matches('/') == host {
                    return Some(&self.$field);
                })+
                None
            }
        }
    };
}

endpoints! {
    /// The version manifest, version JSONs, asset indexes and Java runtime manifests.
    piston_meta: "https://piston-meta.mojang.com/",
    /// Client and server jars, log configs and the files of the Java runtimes.
    piston_data: "https://piston-data.mojang.com/",
    /// The server jars of older versions, and the configs that close Log4Shell in servers.
    launcher: "https://launcher.mojang.com/",
    /// The Java runtime index.
    launcher_meta: "https://launchermeta.mojang.com/",
    /// Asset objects.
    resources: "https://resources.download.minecraft.net/",
    libraries: "https://libraries.minecraft.net/",
    microsoft_login: "https://login.microsoftonline.com/",
    xbox_user: "https://user.auth.xboxlive.com/",
    xsts: "https://xsts.auth.xboxlive.com/",
    minecraft_services: "https://api.minecraftservices.com/",
    fabric_meta: "https://meta.fabricmc.net/",
    fabric_maven: "https://maven.fabricmc.net/",
    quilt_meta: "https://meta.quiltmc.org/",
    quilt_maven: "https://maven.quiltmc.org/",
    forge_maven: "https://maven.minecraftforge.net/",
    neoforge_maven: "https://maven.neoforged.net/",
    /// Which Forge versions its authors recommend.
    forge_files: "https://files.minecraftforge.net/",
    modrinth_api: "https://api.modrinth.com/",
    modrinth_cdn: "https://cdn.modrinth.com/",
    curseforge_api: "https://api.curseforge.com/",
    curseforge_cdn: "https://edge.forgecdn.net/",
}

impl Endpoints {
    /// The URL to ask for: one on a real host moves to that host's base, any other stays as it is.
    /// In strict mode a URL that ends up on any other server is an error.
    pub fn resolve(&self, url: &Url) -> Result<Url, Error> {
        let resolved = match self.base_for(url) {
            Some(base) => {
                let mut moved = base.clone();
                moved.set_path(&format!(
                    "{}{}",
                    base.path().trim_end_matches('/'),
                    url.path()
                ));
                moved.set_query(url.query());
                moved
            }
            None => url.clone(),
        };
        if self.allows(&resolved) {
            Ok(resolved)
        } else {
            Err(Error::new(
                ErrorKind::Other,
                format!("{url} is on a server the endpoints don't list"),
            ))
        }
    }

    /// Whether a request, or a redirect, may go to this URL as it stands.
    pub(crate) fn allows(&self, url: &Url) -> bool {
        self.only
            .as_ref()
            .is_none_or(|only| only.origin() == url.origin())
    }

    pub(crate) fn is_strict(&self) -> bool {
        self.only.is_some()
    }
}

fn parse(url: &str) -> Result<Url, Error> {
    Url::parse(url).map_err(|err| Error::new(ErrorKind::Other, url).with_source(err))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(endpoints: &Endpoints, url: &str) -> Result<String, ErrorKind> {
        endpoints
            .resolve(&Url::parse(url).unwrap())
            .map(String::from)
            .map_err(|err| err.kind())
    }

    #[test]
    fn a_mock_takes_every_known_host_and_refuses_the_rest() {
        let mock = Endpoints::mock("http://127.0.0.1:4000").unwrap();
        for (asked, wanted) in [
            (
                "https://piston-data.mojang.com/v1/objects/ab12/client.jar",
                "http://127.0.0.1:4000/piston-data.mojang.com/v1/objects/ab12/client.jar",
            ),
            (
                "https://api.modrinth.com/v2/search?facets=%5B%5D&limit=20",
                "http://127.0.0.1:4000/api.modrinth.com/v2/search?facets=%5B%5D&limit=20",
            ),
            // Built from a base that is the mock already.
            (
                "http://127.0.0.1:4000/meta.fabricmc.net/v2/versions",
                "http://127.0.0.1:4000/meta.fabricmc.net/v2/versions",
            ),
        ] {
            assert_eq!(resolved(&mock, asked).as_deref(), Ok(wanted), "{asked}");
        }
        for refused in [
            "https://example.org/mod.jar",
            "http://127.0.0.1:4001/piston-data.mojang.com/",
            "https://piston-data.mojang.com:8443/v1/objects/ab12/client.jar",
        ] {
            assert_eq!(resolved(&mock, refused), Err(ErrorKind::Other), "{refused}");
        }
        assert_eq!(
            mock.xsts.as_str(),
            "http://127.0.0.1:4000/xsts.auth.xboxlive.com/"
        );
    }

    #[test]
    fn the_real_endpoints_leave_urls_alone_and_one_override_moves_one_host() {
        let mut endpoints = Endpoints::live().unwrap();
        let library = "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar";
        let elsewhere = "https://example.org/mod.jar?download=1";
        assert_eq!(resolved(&endpoints, library).as_deref(), Ok(library));
        assert_eq!(resolved(&endpoints, elsewhere).as_deref(), Ok(elsewhere));
        // Old profiles still say http.
        let plain = library.replace("https:", "http:");
        assert_eq!(resolved(&endpoints, &plain).as_deref(), Ok(library));

        endpoints.libraries = Url::parse("http://localhost:8080/mirror/").unwrap();
        assert_eq!(
            resolved(&endpoints, library).as_deref(),
            Ok("http://localhost:8080/mirror/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar")
        );
        assert_eq!(resolved(&endpoints, elsewhere).as_deref(), Ok(elsewhere));
    }
}
