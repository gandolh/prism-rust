//! Safe file writes, and renames and deletes that wait for a scanner or the game to let go.
//! Everything here blocks: async code calls it inside `spawn_blocking`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use tempfile::NamedTempFile;

use crate::error::{Error, ErrorKind};

/// The waits between five tries.
const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(100),
    Duration::from_millis(300),
    Duration::from_millis(800),
    Duration::from_secs(2),
];

/// Replaces `path` with `bytes`, never leaving half a file. The old file becomes `<name>.bak`. A
/// crash, or a failure, between the two renames leaves only that copy: a file that matters is read
/// back with [`read_with_backup`]. The folder must exist. On Unix only the owner can read the new
/// file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let fail = |err| Error::io(path, err);
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let mut temp = NamedTempFile::new_in(folder).map_err(fail)?;
    temp.write_all(bytes).map_err(fail)?;
    temp.as_file().sync_all().map_err(fail)?;

    let backup = backup_path(path);
    match retry(&RETRY_DELAYS, || fs::rename(path, &backup)) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(fail(err)),
        _ => {}
    }
    let mut temp = Some(temp.into_temp_path());
    retry(&RETRY_DELAYS, || {
        match temp.take().map(|temp| temp.persist(path)) {
            Some(Err(failed)) => {
                temp = Some(failed.path);
                Err(failed.error)
            }
            _ => Ok(()),
        }
    })
    .map_err(fail)
}

/// What [`read_with_backup`] found.
#[derive(Debug)]
pub enum Stored<T> {
    /// Neither the file nor its `.bak` exists.
    Missing,
    Main(T),
    /// The `.bak`, because the file is missing or didn't parse.
    Backup(T),
    /// A copy exists, but none parses. The files are left as they are.
    Damaged(Error),
}

/// Reads a file [`write_atomic`] wrote. `parse` decides whether a copy is good. A file that exists
/// but can't be read (no permission, say) is an `Err`, so nobody takes it for a missing one.
pub fn read_with_backup<T, E>(
    path: &Path,
    parse: impl Fn(&[u8]) -> Result<T, E>,
) -> Result<Stored<T>, Error>
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let main = read_if_present(path)?.map(|bytes| parse(&bytes));
    let main_problem = match main {
        Some(Ok(value)) => return Ok(Stored::Main(value)),
        Some(Err(problem)) => Some(problem),
        None => None,
    };
    let backup_path = backup_path(path);
    let backup = read_if_present(&backup_path)?.map(|bytes| parse(&bytes));
    let problem = match backup {
        Some(Ok(value)) => {
            tracing::warn!(
                "{} is missing or damaged; using {}",
                path.display(),
                backup_path.display()
            );
            return Ok(Stored::Backup(value));
        }
        Some(Err(problem)) => main_problem.or(Some(problem)),
        None => main_problem,
    };
    Ok(match problem {
        Some(problem) => Stored::Damaged(
            Error::new(ErrorKind::Other, format!("{} is damaged", path.display()))
                .with_source(problem),
        ),
        None => Stored::Missing,
    })
}

/// Renames a file or a folder, trying five times while a scanner or the game holds it.
pub fn rename_retry(from: &Path, to: &Path) -> Result<(), Error> {
    retry(&RETRY_DELAYS, || fs::rename(from, to)).map_err(|err| {
        Error::new(
            ErrorKind::from_io(&err),
            format!("renaming {} to {}", from.display(), to.display()),
        )
        .with_source(err)
    })
}

/// Deletes a file, or a folder with everything in it, trying five times while a scanner or the game
/// holds it. A symlink is deleted, never followed.
pub fn remove_retry(path: &Path) -> Result<(), Error> {
    retry(&RETRY_DELAYS, || {
        if path.symlink_metadata()?.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    })
    .map_err(|err| Error::io(path, err))
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(Error::io(path, err)),
    }
}

fn retry(delays: &[Duration], mut attempt: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for delay in delays {
        match attempt() {
            Err(err) if is_held(&err) => {
                tracing::debug!("trying again in {delay:?}: {err}");
                thread::sleep(*delay);
            }
            result => return result,
        }
    }
    attempt()
}

/// On Windows an antivirus scan shows up as either kind.
fn is_held(err: &io::Error) -> bool {
    matches!(
        ErrorKind::from_io(err),
        ErrorKind::FileInUse | ErrorKind::NoPermission
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn number(bytes: &[u8]) -> Result<u32, Box<dyn std::error::Error + Send + Sync>> {
        Ok(std::str::from_utf8(bytes)?.parse()?)
    }

    #[test]
    fn write_atomic_keeps_the_old_copy_and_no_temp_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("list.toml");

        write_atomic(&path, b"one").unwrap();
        assert_eq!(names_in(folder.path()), ["list.toml"]);

        write_atomic(&path, b"two").unwrap();
        write_atomic(&path, b"three").unwrap();
        assert_eq!(names_in(folder.path()), ["list.toml", "list.toml.bak"]);
        assert_eq!(fs::read(&path).unwrap(), b"three");
        assert_eq!(
            fs::read(folder.path().join("list.toml.bak")).unwrap(),
            b"two"
        );
    }

    #[test]
    fn a_failed_write_leaves_no_temp_file() {
        let folder = tempfile::tempdir().unwrap();
        // A folder with something in it can't be replaced by a file, and its `.bak` name is taken by
        // another one, so the first rename fails.
        for name in ["list.toml", "list.toml.bak"] {
            fs::create_dir(folder.path().join(name)).unwrap();
            fs::write(folder.path().join(name).join("inside"), b"").unwrap();
        }
        write_atomic(&folder.path().join("list.toml"), b"new").unwrap_err();
        assert_eq!(names_in(folder.path()), ["list.toml", "list.toml.bak"]);
    }

    #[test]
    fn read_with_backup_takes_the_first_copy_that_parses() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("n");
        let backup = folder.path().join("n.bak");
        let read = || read_with_backup(&path, number).unwrap();

        assert!(matches!(read(), Stored::Missing));
        fs::write(&backup, "1").unwrap();
        assert!(matches!(read(), Stored::Backup(1)), "no main file");
        fs::write(&path, "2").unwrap();
        assert!(matches!(read(), Stored::Main(2)));
        fs::write(&path, "2x").unwrap();
        assert!(matches!(read(), Stored::Backup(1)), "damaged main file");
        fs::write(&backup, "").unwrap();
        assert!(matches!(read(), Stored::Damaged(_)), "both damaged");
        fs::remove_file(&backup).unwrap();
        assert!(matches!(read(), Stored::Damaged(_)), "damaged, no backup");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_a_missing_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("n");
        fs::create_dir(&path).unwrap();
        read_with_backup(&path, number).unwrap_err();
    }

    #[test]
    fn only_a_held_file_is_tried_again() {
        let tries_until = |failures: u32, kind: io::ErrorKind| {
            let mut tries = 0;
            let result = retry(&[Duration::ZERO; 4], || {
                tries += 1;
                if tries <= failures {
                    Err(io::Error::from(kind))
                } else {
                    Ok(())
                }
            });
            (tries, result.is_ok())
        };
        assert_eq!(tries_until(2, io::ErrorKind::PermissionDenied), (3, true));
        assert_eq!(tries_until(9, io::ErrorKind::PermissionDenied), (5, false));
        assert_eq!(tries_until(9, io::ErrorKind::NotFound), (1, false));
    }

    #[cfg(unix)]
    #[test]
    fn rename_retry_waits_for_permission_to_return() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let from = folder.path().join("from");
        fs::write(&from, b"x").unwrap();
        let set_mode = |mode| {
            fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode)).unwrap();
        };
        set_mode(0o555);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(200));
                set_mode(0o755);
            });
            rename_retry(&from, &folder.path().join("to")).unwrap();
        });
        assert_eq!(names_in(folder.path()), ["to"]);
    }

    #[cfg(windows)]
    #[test]
    fn rename_retry_waits_for_another_program_to_close_the_file() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = tempfile::tempdir().unwrap();
        let from = folder.path().join("from");
        fs::write(&from, b"x").unwrap();
        // Share mode 0: nobody else may open, rename or delete it.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&from)
            .unwrap();
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            rename_retry(&from, &folder.path().join("to")).unwrap();
        });
        assert_eq!(names_in(folder.path()), ["to"]);
    }

    #[test]
    fn remove_retry_deletes_files_and_whole_folders() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, b"x").unwrap();
        let nested = folder.path().join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("inside"), b"x").unwrap();

        remove_retry(&file).unwrap();
        remove_retry(&nested).unwrap();
        assert!(names_in(folder.path()).is_empty());
    }
}
