//! The list of jars Java loads the game from.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::{io, mem};

use tempfile::NamedTempFile;

use crate::error::{Error, ErrorKind};
use crate::fs::remove_retry;
use crate::meta::rules::RuleContext;
use crate::meta::version::Version;
use crate::paths::DataPaths;
use crate::platform::Os;

/// Forge's list of the jars it leaves out, by the beginnings of their names.
const IGNORE_LIST: &str = "-DignoreList=";
/// The game's own jar in that list.
const GAME_JAR: &str = "${version_name}.jar";

/// What stands between two jars.
pub fn separator(os: Os) -> &'static str {
    match os {
        Os::Windows => ";",
        Os::Linux | Os::MacOs => ":",
    }
}

/// The jars as one argument, in their order.
pub fn join(jars: &[PathBuf], os: Os) -> Result<String, Error> {
    let separator = separator(os);
    let jars: Vec<_> = jars.iter().map(|jar| jar.to_string_lossy()).collect();
    if jars.iter().any(|jar| jar.contains(separator)) {
        return Err(Error::new(
            ErrorKind::Invalid,
            format!("A file path contains '{separator}', which Java can't use."),
        ));
    }
    Ok(jars.join(separator))
}

/// Gives the game's own jar, the last of `jars`, the name of the loader's version, when the version's
/// arguments tell the loader to leave it out by that name: older Forge and NeoForge bring a changed
/// copy, and Java stops at two of them. Returns where the jar is and where it has to be too, for
/// [`link_game_jar`].
pub fn rename_game_jar(
    version: &Version,
    rule_ctx: &RuleContext,
    paths: &DataPaths,
    jars: &mut [PathBuf],
) -> Option<(PathBuf, PathBuf)> {
    let arguments = version.arguments.as_ref()?;
    let java = arguments.jvm.iter().flat_map(|arg| arg.values(rule_ctx));
    let mut ignored = java
        .filter_map(|arg| arg.strip_prefix(IGNORE_LIST))
        .flat_map(|list| list.split(','));
    if !ignored.any(|name| name == GAME_JAR) {
        return None;
    }
    let id = &version.id;
    let renamed = paths.versions().join(id).join(format!("{id}.jar"));
    let jar = jars.last_mut()?;
    Some((mem::replace(jar, renamed.clone()), renamed))
}

/// Puts the jar `from` at `to` too, as one file with two names, or as a copy where that can't be. One
/// that is there already stays: another game may have it open.
pub fn link_game_jar(from: &Path, to: &Path) -> Result<(), Error> {
    if is_same(from, to) {
        return Ok(());
    }
    let folder = to.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    if to.exists() {
        remove_retry(to)?;
    }
    match fs::hard_link(from, to) {
        Ok(()) => Ok(()),
        // Another start of this version was first.
        Err(_) if is_same(from, to) => Ok(()),
        Err(err) => {
            tracing::debug!("{} is a copy: {err}", to.display());
            copy(from, to, folder)
        }
    }
}

/// With the time of the original, which [`is_same`] looks at.
fn copy(from: &Path, to: &Path, folder: &Path) -> Result<(), Error> {
    let fail = |err| Error::io(to, err);
    let mut jar = File::open(from).map_err(|err| Error::io(from, err))?;
    let mut temp = NamedTempFile::new_in(folder).map_err(fail)?;
    io::copy(&mut jar, temp.as_file_mut()).map_err(fail)?;
    let time = jar.metadata().and_then(|facts| facts.modified());
    let time = time.map_err(|err| Error::io(from, err))?;
    temp.as_file().set_modified(time).map_err(fail)?;
    temp.persist(to).map_err(|failed| fail(failed.error))?;
    Ok(())
}

/// By size and time, which cost nothing. Two names of one file have the same ones.
fn is_same(from: &Path, to: &Path) -> bool {
    let facts = |file: &Path| {
        let facts = file.metadata().ok()?;
        Some((facts.len(), facts.modified().ok()?))
    };
    facts(from).is_some_and(|known| facts(to) == Some(known))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_separator_is_the_systems_and_no_path_may_hold_it() {
        let jars = ["C:/data/a.jar", "C:/data/b.jar"].map(PathBuf::from);
        assert_eq!(
            join(&jars, Os::Windows).unwrap(),
            "C:/data/a.jar;C:/data/b.jar"
        );
        let err = join(&jars, Os::Linux).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid);
        assert_eq!(
            err.sentence(),
            "A file path contains ':', which Java can't use."
        );

        let jars = ["/data;1/a.jar", "/data;1/b.jar"].map(PathBuf::from);
        assert_eq!(
            join(&jars, Os::MacOs).unwrap(),
            "/data;1/a.jar:/data;1/b.jar"
        );
        assert_eq!(
            join(&jars, Os::Windows).unwrap_err().sentence(),
            "A file path contains ';', which Java can't use."
        );
    }

    /// A folder with the game's jar in it, and where it goes for a loader.
    fn game_jar() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let own = folder.path().join("1.20.1");
        fs::create_dir(&own).unwrap();
        let from = own.join("1.20.1.jar");
        fs::write(&from, "the game").unwrap();
        let to = folder.path().join("forge").join("forge.jar");
        (folder, from, to)
    }

    fn text(file: &Path) -> String {
        fs::read_to_string(file).unwrap()
    }

    #[test]
    fn the_games_jar_gets_a_second_name_without_a_second_copy() {
        let (_folder, from, to) = game_jar();
        link_game_jar(&from, &to).unwrap();
        assert_eq!(text(&to), "the game");
        // One file: what is written to it is under both names.
        fs::write(&from, "the game, patched").unwrap();
        assert_eq!(text(&to), "the game, patched");
    }

    /// The download engine puts a new file in the old one's place.
    #[test]
    fn a_jar_that_was_downloaded_again_takes_the_old_ones_place() {
        let (_folder, from, to) = game_jar();
        link_game_jar(&from, &to).unwrap();
        fs::remove_file(&from).unwrap();
        fs::write(&from, "the same").unwrap();
        let later = fs::metadata(&to).unwrap().modified().unwrap() + Duration::from_secs(5);
        let file = File::options().write(true).open(&from).unwrap();
        file.set_modified(later).unwrap();
        link_game_jar(&from, &to).unwrap();
        assert_eq!(text(&to), "the same");
    }

    #[test]
    fn where_a_file_has_one_name_only_the_jar_is_copied_once() {
        let (_folder, from, to) = game_jar();
        fs::create_dir(to.parent().unwrap()).unwrap();
        copy(&from, &to, to.parent().unwrap()).unwrap();
        assert_eq!(text(&to), "the game");
        // The next start takes it for the same jar, and leaves it.
        assert!(is_same(&from, &to));
        fs::write(&from, "changed!").unwrap();
        let later = fs::metadata(&to).unwrap().modified().unwrap() + Duration::from_secs(5);
        let file = File::options().write(true).open(&from).unwrap();
        file.set_modified(later).unwrap();
        assert!(!is_same(&from, &to));
        assert_eq!(text(&to), "the game");
    }

    /// Nobody but its owner may give this file a second name, and in most places the test's folder is
    /// on another disk too.
    #[cfg(unix)]
    #[test]
    fn a_jar_that_cant_have_a_second_name_is_copied() {
        let (_folder, _, to) = game_jar();
        let from = Path::new("/etc/hosts");
        link_game_jar(from, &to).unwrap();
        assert!(fs::read(from).unwrap() == fs::read(&to).unwrap());
        assert!(is_same(from, &to));
    }
}
