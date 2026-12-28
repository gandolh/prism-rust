//! Which jars a version needs on one computer, and which of them are unpacked. This is the only
//! place the library rules are evaluated.

use std::collections::HashSet;

use super::relative;
use crate::endpoints::Endpoints;
use crate::error::{Error, ErrorKind};
use crate::meta::rules::RuleContext;
use crate::meta::version::{Library, RemoteFile, Version};
use crate::net::Url;
use crate::net::download::{DownloadItem, Hash};
use crate::paths::DataPaths;
use crate::platform::Arch;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryFile {
    /// Its place in the libraries folder, with `/`.
    pub path: String,
    /// `None` for a jar that a loader's installer makes.
    pub url: Option<Url>,
    pub sha1: Option<Hash>,
    pub size: Option<u64>,
}

/// A jar of the old style: unpacked before each start and never on the classpath.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeJar {
    pub file: LibraryFile,
    /// Entries starting with one of these stay in the jar.
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedLibraries {
    /// In the version's order, each path once. The client jar is not here.
    pub classpath: Vec<LibraryFile>,
    pub natives: Vec<NativeJar>,
}

/// The libraries `rule_ctx`'s computer needs. A library with a `natives` map is the old style: the
/// jar that map names is unpacked. One named `...:natives-<platform>` is the new style: an ordinary
/// classpath jar, skipped when it is built for another architecture.
pub fn resolve(version: &Version, rule_ctx: &RuleContext) -> Result<ResolvedLibraries, Error> {
    let mut resolved = ResolvedLibraries::default();
    let mut on_classpath = HashSet::new();
    let mut unpacked = HashSet::new();
    let libraries = version.libraries.iter();
    for library in libraries.filter(|library| library.applies(rule_ctx)) {
        if is_for_another_arch(&library.name, rule_ctx.platform.arch) {
            continue;
        }
        if let Some(file) = artifact(library)?
            && on_classpath.insert(file.path.clone())
        {
            resolved.classpath.push(file);
        }
        if let Some(file) = native(library, rule_ctx)?
            && unpacked.insert(file.path.clone())
        {
            resolved.natives.push(NativeJar {
                file,
                exclude: library.extract.exclude.clone(),
            });
        }
    }
    Ok(resolved)
}

/// The jar that goes on the classpath. An old-style entry may have none.
fn artifact(library: &Library) -> Result<Option<LibraryFile>, Error> {
    match &library.downloads {
        Some(downloads) => match &downloads.artifact {
            Some(file) => from_listing(library, file, None).map(Some),
            None => Ok(None),
        },
        // An old-style entry without listed files is only native code.
        None if !library.natives.is_empty() => Ok(None),
        None => from_name(library, None).map(Some),
    }
}

/// The jar to unpack, in an old-style entry that has one for this system.
fn native(library: &Library, rule_ctx: &RuleContext) -> Result<Option<LibraryFile>, Error> {
    let Some(key) = library.natives.get(rule_ctx.platform.os.rule_name()) else {
        return Ok(None);
    };
    let bits = match rule_ctx.platform.arch {
        Arch::X86 => "32",
        Arch::X86_64 | Arch::Aarch64 => "64",
    };
    let key = key.replace("${arch}", bits);
    let Some(downloads) = &library.downloads else {
        return from_name(library, Some(&key)).map(Some);
    };
    match downloads.classifiers.get(&key) {
        Some(file) => from_listing(library, file, Some(&key)).map(Some),
        None => {
            tracing::warn!("{} lists no file for its natives {key}", library.name);
            Ok(None)
        }
    }
}

fn from_listing(
    library: &Library,
    file: &RemoteFile,
    classifier: Option<&str>,
) -> Result<LibraryFile, Error> {
    let path = match &file.path {
        Some(path) => path.clone(),
        None => maven_path(&library.name, classifier)?,
    };
    relative(&path)?;
    Ok(LibraryFile {
        path,
        url: file.url.clone(),
        sha1: file.sha1,
        size: file.size,
    })
}

/// The downloads of a loader's own libraries, whatever the computer.
pub(crate) fn items_of(profile: &Version, paths: &DataPaths) -> Result<Vec<DownloadItem>, Error> {
    let folder = paths.libraries();
    let mut items = Vec::with_capacity(profile.libraries.len());
    for library in &profile.libraries {
        if let Some(file) = artifact(library)?
            && let Some(url) = file.url
        {
            let item = DownloadItem::new(vec![url], folder.join(relative(&file.path)?));
            items.push(item.size(file.size).hash(file.sha1));
        }
    }
    Ok(items)
}

/// A file a loader's profile names by its Maven coordinates alone.
pub(crate) fn from_name(library: &Library, classifier: Option<&str>) -> Result<LibraryFile, Error> {
    let path = maven_path(&library.name, classifier)?;
    relative(&path)?;
    let mut base = match &library.url {
        Some(url) => url.clone(),
        None => Endpoints::live()?.libraries,
    };
    if !base.path().ends_with('/') {
        base.set_path(&format!("{}/", base.path()));
    }
    let url = base
        .join(&path)
        .map_err(|err| Error::new(ErrorKind::Corrupted, path.clone()).with_source(err))?;
    Ok(LibraryFile {
        path,
        url: Some(url),
        // Of the plain jar.
        sha1: library.sha1.filter(|_| classifier.is_none()),
        size: library.size.filter(|_| classifier.is_none()),
    })
}

/// `group:artifact:version[:classifier][@extension]` as the Maven repository lays it out.
/// `classifier` stands in for a name that has none.
fn maven_path(name: &str, classifier: Option<&str>) -> Result<String, Error> {
    let (coordinates, extension) = name.split_once('@').unwrap_or((name, "jar"));
    let parts: Vec<&str> = coordinates.split(':').collect();
    let (&[group, artifact, version] | &[group, artifact, version, _]) = parts.as_slice() else {
        return Err(Error::new(
            ErrorKind::Corrupted,
            format!("{name:?} isn't a library's name"),
        ));
    };
    let suffix = classifier
        .or_else(|| parts.get(3).copied())
        .map(|classifier| format!("-{classifier}"))
        .unwrap_or_default();
    let group = group.replace('.', "/");
    Ok(format!(
        "{group}/{artifact}/{version}/{artifact}-{version}{suffix}.{extension}"
    ))
}

/// A new-style natives jar for another architecture than this one. The plain `natives-<os>` jar is
/// x86_64, and LWJGL picks what fits inside it, so it is always kept.
fn is_for_another_arch(name: &str, arch: Arch) -> bool {
    let coordinates = name
        .split_once('@')
        .map_or(name, |(coordinates, _)| coordinates);
    let Some(classifier) = coordinates.split(':').nth(3) else {
        return false;
    };
    if !classifier.starts_with("natives-") {
        return false;
    }
    (classifier.ends_with("-x86") && arch != Arch::X86)
        || (classifier.ends_with("-arm64") && arch != Arch::Aarch64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_names_become_repository_paths() {
        for (name, path) in [
            (
                "com.mojang:brigadier:1.0.18",
                "com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
            ),
            (
                "org.lwjgl:lwjgl:3.3.3:natives-linux",
                "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar",
            ),
            (
                "de.oceanlabs.mcp:mcp_config:1.20.1@zip",
                "de/oceanlabs/mcp/mcp_config/1.20.1/mcp_config-1.20.1.zip",
            ),
        ] {
            assert_eq!(maven_path(name, None).unwrap(), path, "{name}");
        }
        assert_eq!(
            maven_path("net.java:jinput:2.0.5", Some("natives-linux")).unwrap(),
            "net/java/jinput/2.0.5/jinput-2.0.5-natives-linux.jar"
        );
        for bad in ["jinput", "a:b", "a:b:c:d:e"] {
            assert_eq!(
                maven_path(bad, None).unwrap_err().kind(),
                ErrorKind::Corrupted,
                "{bad}"
            );
        }
    }

    #[test]
    fn a_library_listed_by_name_alone_comes_from_its_repository() {
        let library = |json: &str| serde_json::from_str::<Library>(json).unwrap();
        let fabric = artifact(&library(
            r#"{"name": "net.fabricmc:intermediary:1.20.1", "url": "https://maven.fabricmc.net"}"#,
        ))
        .unwrap()
        .unwrap();
        assert_eq!(
            fabric.url.unwrap().as_str(),
            "https://maven.fabricmc.net/net/fabricmc/intermediary/1.20.1/intermediary-1.20.1.jar"
        );
        let plain = artifact(&library(r#"{"name": "a.b:c:1"}"#))
            .unwrap()
            .unwrap();
        assert_eq!(
            plain.url.unwrap().as_str(),
            "https://libraries.minecraft.net/a/b/c/1/c-1.jar"
        );
        assert_eq!(plain.path, "a/b/c/1/c-1.jar");
    }

    #[test]
    fn a_path_that_leaves_the_libraries_folder_is_refused() {
        let version: Version = serde_json::from_str(
            r#"{"id": "26.9", "mainClass": "Main", "libraries": [{"name": "a:b:1", "downloads":
                {"artifact": {"path": "../../b.jar", "url": "https://libraries.minecraft.net/b.jar"}}}]}"#,
        )
        .unwrap();
        let context = RuleContext {
            platform: crate::platform::Platform {
                os: crate::platform::Os::Linux,
                arch: Arch::X86_64,
            },
            os_version: String::new(),
            features: Default::default(),
        };
        let err = resolve(&version, &context).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Corrupted);
    }

    #[test]
    fn only_natives_for_another_architecture_are_skipped() {
        let skipped = |arch| {
            [
                "a:b:1:natives-windows",
                "a:b:1:natives-windows-x86",
                "a:b:1:natives-windows-arm64",
                "a:b:1:natives-linux-x86_64",
                "io.netty:netty:1:linux-x86_64",
                "a:b:1",
            ]
            .into_iter()
            .filter(|name| is_for_another_arch(name, arch))
            .collect::<Vec<_>>()
        };
        assert_eq!(
            skipped(Arch::X86_64),
            ["a:b:1:natives-windows-x86", "a:b:1:natives-windows-arm64"]
        );
        assert_eq!(skipped(Arch::X86), ["a:b:1:natives-windows-arm64"]);
        assert_eq!(skipped(Arch::Aarch64), ["a:b:1:natives-windows-x86"]);
    }
}
