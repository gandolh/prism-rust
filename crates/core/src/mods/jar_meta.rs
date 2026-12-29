//! What a mod's jar says about itself, from the few files in it that loaders read. A jar is never
//! extracted. People write these files by hand, so a part that can't be read is only missing.

use std::fs::File;
use std::io::{self, BufReader, Read as _};
use std::path::Path;

use serde_json::Value;
use zip::ZipArchive;
use zip::result::ZipError;

const FABRIC: &str = "fabric";
const QUILT: &str = "quilt";
const FORGE: &str = "forge";
const NEOFORGE: &str = "neoforge";

type Parse = fn(&str) -> About;

/// The files, the first ones first when the installation's loader has none of its own in the jar.
const FILES: [(&str, Parse); 5] = [
    ("fabric.mod.json", fabric),
    ("quilt.mod.json", quilt),
    ("META-INF/mods.toml", mods_toml),
    ("META-INF/neoforge.mods.toml", neoforge_mods_toml),
    ("mcmod.info", mcmod_info),
];
const MANIFEST: &str = "META-INF/MANIFEST.MF";
/// Forge puts the manifest's `Implementation-Version` in its place.
const JAR_VERSION: &str = "${file.jarVersion}";
/// Real ones are a few kB. A longer one is cut off, so it says nothing.
const MOST_BYTES: u64 = 1024 * 1024;

/// What one of the files says.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct About {
    /// Modrinth's name of the loader.
    made_for: &'static str,
    pub id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
}

/// What a jar says, whichever loader asks. Empty for one that says nothing, or that is no jar.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct JarMeta(Vec<About>);

impl JarMeta {
    /// Blocks. `Err` only when the file itself can't be read.
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut jar = match ZipArchive::new(BufReader::new(File::open(path)?)) {
            Ok(jar) => jar,
            Err(ZipError::Io(err)) => return Err(err),
            Err(err) => {
                tracing::debug!("{} is no jar: {err}", path.display());
                return Ok(Self::default());
            }
        };
        let mut said = Vec::new();
        for (file, parse) in FILES {
            let Some(text) = text_of(&mut jar, file) else {
                continue;
            };
            let mut about = parse(&text);
            if let Some(version) = &mut about.version
                && version.contains(JAR_VERSION)
                && let Some(own) = text_of(&mut jar, MANIFEST).and_then(|text| jar_version(&text))
            {
                *version = version.replace(JAR_VERSION, &own);
            }
            // The build that makes the jar fills these in. One that is left says nothing.
            for text in [&mut about.id, &mut about.name, &mut about.version] {
                text.take_if(|text| {
                    text.contains("${") || (text.starts_with('@') && text.ends_with('@'))
                });
            }
            said.push(about);
        }
        Ok(Self(said))
    }

    /// Each loader once.
    pub fn made_for(&self) -> Vec<&'static str> {
        let mut loaders = Vec::new();
        for about in &self.0 {
            if !loaders.contains(&about.made_for) {
                loaders.push(about.made_for);
            }
        }
        loaders
    }

    /// The words for the first of these loaders that the jar has any for, or else its first ones.
    pub fn about(&self, accepted: &[&str]) -> Option<&About> {
        let own = |loader: &&str| self.0.iter().find(|about| about.made_for == *loader);
        accepted.iter().find_map(own).or(self.0.first())
    }
}

/// `None` when the jar doesn't have the file.
fn text_of(jar: &mut ZipArchive<BufReader<File>>, name: &str) -> Option<String> {
    let mut file = match jar.by_name(name) {
        Ok(file) => file.take(MOST_BYTES),
        Err(ZipError::FileNotFound) => return None,
        Err(err) => {
            tracing::debug!("{name} in a jar can't be read: {err}");
            return Some(String::new());
        }
    };
    let mut bytes = Vec::new();
    if let Err(err) = file.read_to_end(&mut bytes) {
        tracing::debug!("{name} in a jar is damaged: {err}");
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(text.trim_start_matches('\u{feff}').to_owned())
}

fn fabric(text: &str) -> About {
    let json = lenient_json(text);
    About {
        made_for: FABRIC,
        id: line(json["id"].as_str()),
        name: line(json["name"].as_str()),
        version: line(json["version"].as_str()),
    }
}

fn quilt(text: &str) -> About {
    let json = lenient_json(text);
    let loader = &json["quilt_loader"];
    About {
        made_for: QUILT,
        id: line(loader["id"].as_str()),
        name: line(loader["metadata"]["name"].as_str()),
        version: line(loader["version"].as_str()),
    }
}

/// Forge's, and NeoForge's up to 20.4, whose mods depend on `neoforge`.
fn mods_toml(text: &str) -> About {
    let table = table_of(text);
    let dependencies = table.get("dependencies").and_then(toml::Value::as_table);
    let mut dependencies = dependencies
        .into_iter()
        .flat_map(|by_mod| by_mod.values())
        .filter_map(toml::Value::as_array)
        .flatten();
    let is_neoforge =
        |on: &toml::Value| on.get("modId").and_then(toml::Value::as_str) == Some(NEOFORGE);
    let made_for = if dependencies.any(is_neoforge) {
        NEOFORGE
    } else {
        FORGE
    };
    first_mod(&table, made_for)
}

fn neoforge_mods_toml(text: &str) -> About {
    first_mod(&table_of(text), NEOFORGE)
}

fn first_mod(table: &toml::Table, made_for: &'static str) -> About {
    let mods = table.get("mods").and_then(toml::Value::as_array);
    let first = mods.and_then(|mods| mods.first());
    let read = |key| line(first.and_then(|first| first.get(key)?.as_str()));
    About {
        made_for,
        id: read("modId"),
        name: read("displayName"),
        version: read("version"),
    }
}

/// Empty when it can't be parsed.
fn table_of(text: &str) -> toml::Table {
    text.parse().unwrap_or_else(|err| {
        tracing::debug!("a mod's TOML can't be read: {err}");
        toml::Table::new()
    })
}

/// A list of mods, or an object with one in it.
fn mcmod_info(text: &str) -> About {
    let json = lenient_json(text);
    let mods = json.get("modList").unwrap_or(&json);
    About {
        made_for: FORGE,
        id: line(mods[0]["modid"].as_str()),
        name: line(mods[0]["name"].as_str()),
        version: line(mods[0]["version"].as_str()),
    }
}

/// `Null` when the text can't be read even with the usual slips mended.
fn lenient_json(text: &str) -> Value {
    let read = serde_json::from_str(text).or_else(|_| serde_json::from_str(&mended(text)));
    read.unwrap_or_else(|err| {
        tracing::debug!("a mod's JSON can't be read: {err}");
        Value::Null
    })
}

/// JSON without its trailing commas, and with the line breaks inside its strings escaped.
fn mended(text: &str) -> String {
    let mut whole = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for (place, sign) in text.char_indices() {
        if in_string {
            if sign < ' ' {
                whole += &format!("\\u{:04x}", u32::from(sign));
                escaped = false;
                continue;
            }
            in_string = sign != '"' || escaped;
            escaped = sign == '\\' && !escaped;
        } else if sign == '"' {
            in_string = true;
        } else if sign == ',' && text[place + 1..].trim_start().starts_with([']', '}']) {
            continue;
        }
        whole.push(sign);
    }
    whole
}

/// The manifest's `Implementation-Version`. A line that starts with a space goes on with the one
/// before, and the jar's own part ends at the first empty line.
fn jar_version(manifest: &str) -> Option<String> {
    const KEY: &str = "Implementation-Version:";
    let mut lines = manifest.lines().take_while(|line| !line.is_empty());
    let mut version = lines.find_map(|line| {
        let key = line.get(..KEY.len())?;
        let is_it = key.eq_ignore_ascii_case(KEY);
        is_it.then(|| line[KEY.len()..].to_owned())
    })?;
    for more in lines.map_while(|line| line.strip_prefix(' ')) {
        version += more;
    }
    line(Some(&version))
}

/// On one line, for a list. `None` for a text with nothing in it.
fn line(text: Option<&str>) -> Option<String> {
    let words: Vec<&str> = text?.split_whitespace().collect();
    (!words.is_empty()).then(|| words.join(" "))
}
