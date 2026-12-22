//! Puts a loader's version file on top of the version its `inheritsFrom` names.

use std::collections::HashSet;

use super::version::{Arguments, Downloads, Library, Logging, Version};

/// The child's libraries come first, then those of the parent's that the child has in no version.
/// Argument lists are the parent's, then the child's. Everything else is the child's where it says
/// something, `minecraft_arguments` as a whole. The result keeps the child's `inherits_from`: the
/// client jar and Java are still that version's.
pub fn merge(child: Version, parent: Version) -> Version {
    Version {
        id: child.id,
        main_class: child.main_class,
        libraries: merge_libraries(child.libraries, parent.libraries),
        kind: child.kind.or(parent.kind),
        inherits_from: child.inherits_from.or(parent.inherits_from),
        arguments: match (child.arguments, parent.arguments) {
            (Some(child), Some(parent)) => Some(append(parent, child)),
            (child, parent) => child.or(parent),
        },
        minecraft_arguments: child.minecraft_arguments.or(parent.minecraft_arguments),
        downloads: Downloads {
            client: child.downloads.client.or(parent.downloads.client),
            server: child.downloads.server.or(parent.downloads.server),
        },
        asset_index: child.asset_index.or(parent.asset_index),
        assets: child.assets.or(parent.assets),
        java_version: child.java_version.or(parent.java_version),
        // One level down, so that an empty `logging` doesn't drop the parent's: that file is Mojang's
        // Log4Shell fix.
        logging: Logging {
            client: child.logging.client.or(parent.logging.client),
        },
        release_time: child.release_time.or(parent.release_time),
    }
}

/// The parent may name a library twice, once more for its native code, so only the child's names
/// are looked at.
fn merge_libraries(child: Vec<Library>, parent: Vec<Library>) -> Vec<Library> {
    let replaced: HashSet<String> = child.iter().map(|library| key(&library.name)).collect();
    let mut libraries = child;
    libraries.extend(
        parent
            .into_iter()
            .filter(|library| !replaced.contains(&key(&library.name))),
    );
    libraries
}

/// `group:artifact:version:classifier@extension` without the version and the extension.
fn key(name: &str) -> String {
    let name = name.split_once('@').map_or(name, |(name, _)| name);
    let mut parts: Vec<&str> = name.split(':').collect();
    if parts.len() > 2 {
        parts.remove(2);
    }
    parts.join(":")
}

fn append(mut first: Arguments, last: Arguments) -> Arguments {
    first.game.extend(last.game);
    first.jvm.extend(last.jvm);
    first.default_user_jvm.extend(last.default_user_jvm);
    first
}

#[cfg(test)]
mod tests {
    use super::super::version::Arg;
    use super::*;

    fn version(text: &str) -> Version {
        serde_json::from_str(text).unwrap()
    }

    fn names(version: &Version) -> Vec<&str> {
        let names = version
            .libraries
            .iter()
            .map(|library| library.name.as_str());
        names.collect()
    }

    /// Shaped like Fabric's: no downloads, no assets, no Java, no game arguments of its own.
    const CHILD: &str = r#"{
        "id": "fabric-loader-0.20.1-1.20.1",
        "inheritsFrom": "1.20.1",
        "releaseTime": "2026-12-01T00:00:00+0000",
        "type": "release",
        "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
        "arguments": {"game": ["--child"], "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]},
        "logging": {},
        "libraries": [
            {"name": "org.ow2.asm:asm:9.9", "url": "https://maven.fabricmc.net/"},
            {"name": "org.lwjgl:lwjgl:3.3.4:natives-linux", "url": "https://maven.fabricmc.net/"},
            {"name": "net.fabricmc:tiny:1.0@zip", "url": "https://maven.fabricmc.net/"}
        ]
    }"#;

    const PARENT: &str = r#"{
        "id": "1.20.1",
        "releaseTime": "2023-06-12T13:25:51+00:00",
        "type": "snapshot",
        "mainClass": "net.minecraft.client.main.Main",
        "arguments": {"game": ["--username", "${auth_player_name}"], "jvm": ["-cp", "${classpath}"],
                      "default-user-jvm": [{"value": "-Xmx2G"}]},
        "assetIndex": {"id": "5", "size": 1, "totalSize": 2, "url": "https://piston-meta.mojang.com/5.json"},
        "assets": "5",
        "downloads": {"client": {"size": 7, "url": "https://piston-data.mojang.com/client.jar"}},
        "javaVersion": {"component": "java-runtime-gamma", "majorVersion": 17},
        "logging": {"client": {"argument": "-Dlog=${path}", "file": {"id": "client-1.12.xml"}, "type": "log4j2-xml"}},
        "libraries": [
            {"name": "org.ow2.asm:asm:9.3"},
            {"name": "org.ow2.asm:asm-tree:9.3"},
            {"name": "org.lwjgl:lwjgl:3.3.1"},
            {"name": "org.lwjgl:lwjgl:3.3.1"},
            {"name": "org.lwjgl:lwjgl:3.3.1:natives-linux"},
            {"name": "org.lwjgl:lwjgl:3.3.1:natives-windows"},
            {"name": "net.fabricmc:tiny:0.9"}
        ]
    }"#;

    #[test]
    fn a_childs_library_replaces_the_parents_whatever_its_version() {
        let merged = merge(version(CHILD), version(PARENT));
        assert_eq!(
            names(&merged),
            [
                "org.ow2.asm:asm:9.9",
                "org.lwjgl:lwjgl:3.3.4:natives-linux",
                "net.fabricmc:tiny:1.0@zip",
                "org.ow2.asm:asm-tree:9.3",
                // Twice in the parent, so twice here: one of them may be for its native code.
                "org.lwjgl:lwjgl:3.3.1",
                "org.lwjgl:lwjgl:3.3.1",
                "org.lwjgl:lwjgl:3.3.1:natives-windows",
            ]
        );
    }

    #[test]
    fn arguments_are_the_parents_then_the_childs() {
        let arguments = merge(version(CHILD), version(PARENT)).arguments.unwrap();
        let plain = |args: &[Arg]| -> Vec<String> {
            let texts = args.iter().map(|arg| match arg {
                Arg::Plain(text) => text.clone(),
                Arg::Ruled { .. } => "ruled".to_owned(),
            });
            texts.collect()
        };
        assert_eq!(
            plain(&arguments.game),
            ["--username", "${auth_player_name}", "--child"]
        );
        assert_eq!(
            plain(&arguments.jvm),
            [
                "-cp",
                "${classpath}",
                "-DFabricMcEmu= net.minecraft.client.main.Main "
            ]
        );
        assert_eq!(arguments.default_user_jvm.len(), 1);
    }

    #[test]
    fn everything_else_is_the_childs_where_it_says_something() {
        let parent = version(PARENT);
        let merged = merge(version(CHILD), parent.clone());
        assert_eq!(merged.id, "fabric-loader-0.20.1-1.20.1");
        assert_eq!(
            merged.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        assert_eq!(merged.inherits_from.as_deref(), Some("1.20.1"));
        assert_eq!(merged.kind.unwrap().as_str(), "release");
        assert_eq!(
            merged.release_time.as_deref(),
            Some("2026-12-01T00:00:00+0000")
        );
        assert_eq!(merged.asset_index, parent.asset_index);
        assert_eq!(merged.assets.as_deref(), Some("5"));
        assert_eq!(merged.downloads.client.unwrap().size, Some(7));
        assert_eq!(merged.java_version.unwrap().major_version, 17);
        assert_eq!(merged.logging.client.unwrap().file.id, "client-1.12.xml");
    }

    #[test]
    fn an_old_childs_argument_string_replaces_the_parents() {
        let old = |id: &str, arguments: &str| {
            version(&format!(
                r#"{{"id": "{id}", "mainClass": "Main", "libraries": [], "minecraftArguments": "{arguments}"}}"#
            ))
        };
        let merged = merge(
            old("1.12.2-forge", "--username x --tweakClass y"),
            old("1.12.2", "--username x"),
        );
        assert_eq!(
            merged.minecraft_arguments.as_deref(),
            Some("--username x --tweakClass y")
        );
        assert!(!merged.is_modern());
    }
}
