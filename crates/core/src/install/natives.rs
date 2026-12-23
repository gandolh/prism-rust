//! The folder a start's native libraries are unpacked into. These functions block.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::{Error, ErrorKind};
use crate::platform::Os;

/// Folders that 26.2-snapshot-1 and later point their libraries at.
const SUBFOLDERS: [&str; 4] = ["java", "jna", "lwjgl", "netty"];

/// An old-style natives jar on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeArchive {
    pub path: PathBuf,
    /// Entries starting with one of these stay in the jar.
    pub exclude: Vec<String>,
}

/// Leaves `dir` with nothing in it but the four folders.
pub fn prepare_natives_dir(dir: &Path) -> Result<(), Error> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(Error::io(dir, err)),
        _ => {}
    }
    for folder in SUBFOLDERS {
        let folder = dir.join(folder);
        fs::create_dir_all(&folder).map_err(|err| Error::io(&folder, err))?;
    }
    Ok(())
}

/// Unpacks the jars into `dir`, as Java on `os` looks for them. An entry that would land outside it
/// is an error, and links are left out.
pub fn extract_natives(jars: &[NativeArchive], dir: &Path, os: Os) -> Result<(), Error> {
    for jar in jars {
        extract(jar, dir, os)?;
    }
    Ok(())
}

fn extract(jar: &NativeArchive, dir: &Path, os: Os) -> Result<(), Error> {
    let broken = |err: ZipError| match err {
        ZipError::Io(err) => Error::io(&jar.path, err),
        err => Error::new(ErrorKind::Corrupted, jar.path.display().to_string()).with_source(err),
    };
    let file = File::open(&jar.path).map_err(|err| Error::io(&jar.path, err))?;
    let mut archive = ZipArchive::new(file).map_err(broken)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(broken)?;
        let name = entry.name().map_err(broken)?.into_owned();
        let excluded = |prefix: &String| name.starts_with(prefix.as_str());
        if jar.exclude.iter().any(excluded) || entry.is_symlink() {
            continue;
        }
        let dest = entry.enclosed_name().map(|inside| dir.join(inside));
        let Some(mut dest) = dest.filter(|dest| dest.starts_with(dir)) else {
            return Err(Error::new(
                ErrorKind::Corrupted,
                format!(
                    "{} holds {name:?}, which would land outside its folder",
                    jar.path.display()
                ),
            ));
        };
        if entry.is_dir() {
            fs::create_dir_all(&dest).map_err(|err| Error::io(&dest, err))?;
            continue;
        }
        // Java looks for `.dylib` since version 7. LWJGL 2.9.1 and jinput have the older ending.
        if os == Os::MacOs && dest.extension().is_some_and(|ending| ending == "jnilib") {
            dest.set_extension("dylib");
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| Error::io(parent, err))?;
        }
        let mut out = File::create(&dest).map_err(|err| Error::io(&dest, err))?;
        io::copy(&mut entry, &mut out).map_err(|err| Error::io(&dest, err))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn jar(path: &Path, files: &[&str], link: Option<&str>) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for name in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        if let Some(name) = link {
            zip.add_symlink(name, "/etc/hosts", SimpleFileOptions::default())
                .unwrap();
        }
        zip.finish().unwrap();
    }

    fn natives(path: PathBuf) -> NativeArchive {
        NativeArchive {
            path,
            exclude: vec!["META-INF/".to_owned()],
        }
    }

    #[test]
    fn excluded_entries_and_links_stay_in_the_jar_and_an_escape_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("natives.jar");
        jar(
            &path,
            &["META-INF/MANIFEST.MF", "liblwjgl.so", "../escape"],
            None,
        );
        let dir = folder.path().join("natives");
        prepare_natives_dir(&dir).unwrap();

        let err = extract_natives(&[natives(path.clone())], &dir, Os::Linux).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Corrupted);
        assert_eq!(fs::read(dir.join("liblwjgl.so")).unwrap(), b"liblwjgl.so");
        assert!(!dir.join("META-INF").exists());
        assert!(!folder.path().join("escape").exists());

        jar(&path, &["sub/native.so"], Some("link"));
        extract_natives(&[natives(path)], &dir, Os::Linux).unwrap();
        assert_eq!(
            fs::read(dir.join("sub").join("native.so")).unwrap(),
            b"sub/native.so"
        );
        assert!(dir.join("link").symlink_metadata().is_err());
    }

    #[test]
    fn only_macos_gets_the_ending_its_java_looks_for() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("natives.jar");
        // The names in LWJGL 2.9.1's and jinput's jars for macOS, one of them in a folder here.
        let files = [
            "liblwjgl.jnilib",
            "openal.dylib",
            "sub/libjinput-osx.jnilib",
        ];
        jar(&path, &files, None);
        for (os, lwjgl, jinput) in [
            (Os::MacOs, "liblwjgl.dylib", "libjinput-osx.dylib"),
            (Os::Linux, "liblwjgl.jnilib", "libjinput-osx.jnilib"),
        ] {
            let dir = folder.path().join(os.rule_name());
            fs::create_dir(&dir).unwrap();
            extract_natives(&[natives(path.clone())], &dir, os).unwrap();
            // Each one once, with its own bytes.
            assert_eq!(fs::read(dir.join(lwjgl)).unwrap(), b"liblwjgl.jnilib");
            assert_eq!(fs::read(dir.join("openal.dylib")).unwrap(), b"openal.dylib");
            let jinput = fs::read(dir.join("sub").join(jinput)).unwrap();
            assert_eq!(jinput, b"sub/libjinput-osx.jnilib");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        }
    }

    #[test]
    fn preparing_empties_the_folder_and_makes_the_four() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path().join("natives");
        fs::create_dir_all(dir.join("lwjgl")).unwrap();
        fs::write(dir.join("lwjgl").join("old.so"), "old").unwrap();
        fs::write(dir.join("older.so"), "old").unwrap();

        prepare_natives_dir(&dir).unwrap();
        let mut names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["java", "jna", "lwjgl", "netty"]);
        assert_eq!(fs::read_dir(dir.join("lwjgl")).unwrap().count(), 0);
    }
}
