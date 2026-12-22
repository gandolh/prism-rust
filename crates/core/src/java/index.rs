//! Mojang's index of Java runtimes, and which of them a computer gets.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, ErrorKind};
use crate::meta::cache::CachedJson;
use crate::net::Url;
use crate::net::client::Client;
use crate::net::download::Hash;
use crate::paths::DataPaths;
use crate::platform::{Arch, Os, Platform};

const INDEX_PATH: &str =
    "v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
/// The official launcher's Windows wrapper, listed beside the runtimes.
const NOT_A_RUNTIME: &str = "minecraft-java-exe";

/// From a platform key to what it offers. Each platform is read only when asked for, so a new one
/// with another shape, as `gamecore` might get, breaks nothing.
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct RuntimeIndex(BTreeMap<String, Value>);

#[derive(Debug, Deserialize)]
struct Entry {
    manifest: ListedManifest,
    version: ListedVersion,
}

#[derive(Debug, Deserialize)]
struct ListedManifest {
    sha1: String,
    size: u64,
    url: String,
}

#[derive(Debug, Deserialize)]
struct ListedVersion {
    name: String,
}

/// A runtime's file list on Mojang's server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestRef {
    pub url: Url,
    pub sha1: Hash,
    pub size: u64,
}

/// The runtime a computer gets for a component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeChoice {
    pub component: String,
    /// Mojang's name for the platform the runtime was built for.
    pub platform_key: &'static str,
    /// What the runtime runs as, which the game's native libraries have to match.
    pub runtime_platform: Platform,
    pub manifest: ManifestRef,
    /// Such as `25.0.5.1-1`.
    pub version_name: String,
}

/// Mojang's index as it is now, or the saved one when the server can't be asked.
pub async fn load(client: &Client, paths: &DataPaths) -> Result<RuntimeIndex, Error> {
    let url = client.endpoints().launcher_meta.join(INDEX_PATH);
    let url = url.map_err(|err| Error::new(ErrorKind::Other, INDEX_PATH).with_source(err))?;
    let file = paths.meta().join("java-runtime-index.json");
    CachedJson::new(file, url).load(client).await
}

/// Mojang's key for a computer. Linux on ARM has none.
pub fn platform_key(host: Platform) -> Option<&'static str> {
    match (host.os, host.arch) {
        (Os::Windows, Arch::X86_64) => Some("windows-x64"),
        (Os::Windows, Arch::Aarch64) => Some("windows-arm64"),
        (Os::Windows, Arch::X86) => Some("windows-x86"),
        (Os::MacOs, Arch::X86_64) => Some("mac-os"),
        (Os::MacOs, Arch::Aarch64) => Some("mac-os-arm64"),
        (Os::Linux, Arch::X86_64) => Some("linux"),
        (Os::Linux, Arch::X86) => Some("linux-i386"),
        (Os::Linux, Arch::Aarch64) | (Os::MacOs, Arch::X86) => None,
    }
}

/// The first entry listed for the component. ARM Macs and ARM Windows fall back to the x86_64
/// runtime, which they can run. `None` when Mojang has nothing this computer can run.
pub fn choose(
    index: &RuntimeIndex,
    component: &str,
    host: Platform,
) -> Result<Option<RuntimeChoice>, Error> {
    if component == NOT_A_RUNTIME {
        return Ok(None);
    }
    let Some(key) = platform_key(host) else {
        return Ok(None);
    };
    let emulated = Platform {
        arch: Arch::X86_64,
        ..host
    };
    let fallback = match key {
        "mac-os-arm64" => Some(("mac-os", emulated)),
        "windows-arm64" => Some(("windows-x64", emulated)),
        _ => None,
    };
    for (platform_key, runtime_platform) in [(key, host)].into_iter().chain(fallback) {
        if let Some(entry) = first_entry(index, platform_key, component)? {
            let manifest = entry.manifest;
            let damaged = || {
                Error::new(
                    ErrorKind::Other,
                    format!("Mojang's Java index has a bad entry for {component}"),
                )
            };
            let sha1 = match Hash::from_hex(&manifest.sha1) {
                Some(hash @ Hash::Sha1(_)) => hash,
                _ => return Err(damaged()),
            };
            let url = Url::parse(&manifest.url).map_err(|err| damaged().with_source(err))?;
            return Ok(Some(RuntimeChoice {
                component: component.to_owned(),
                platform_key,
                runtime_platform,
                manifest: ManifestRef {
                    url,
                    sha1,
                    size: manifest.size,
                },
                version_name: entry.version.name,
            }));
        }
    }
    Ok(None)
}

fn first_entry(
    index: &RuntimeIndex,
    platform_key: &str,
    component: &str,
) -> Result<Option<Entry>, Error> {
    let listed = index.0.get(platform_key).and_then(|it| it.get(component));
    let Some(first) = listed.and_then(|list| list.get(0)) else {
        return Ok(None);
    };
    Entry::deserialize(first).map(Some).map_err(|err| {
        let what = format!("Mojang's Java index has a bad entry for {component}");
        Error::new(ErrorKind::Other, what).with_source(err)
    })
}
