//! Fills a folder with a runtime: downloads, unpacks, then folders, links and modes.

use std::collections::HashSet;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lzma_rust2::LzmaReader;
use sha1::{Digest, Sha1};
use tempfile::NamedTempFile;
use tokio_util::sync::CancellationToken;

use super::blocking;
use super::manifest::{File, Manifest, PACKED_FOLDER, Remote};
use crate::error::{Error, ErrorKind};
use crate::fs::{remove_retry, rename_retry};
use crate::net::client::Client;
use crate::net::download::{DownloadItem, DownloadOptions, Hash, Verify, download};
use crate::paths::DataPaths;
use crate::task::{JobContext, Stage};

/// The most memory a decoder may take, in KiB. Mojang's files need about 8 MiB.
const DECODER_MEMORY_KIB: u32 = 64 * 1024;

#[derive(Clone)]
pub(super) struct Filling {
    pub(super) client: Client,
    pub(super) paths: DataPaths,
    pub(super) job: JobContext,
    pub(super) concurrency: u8,
    pub(super) verify: Verify,
}

/// Where each file comes from.
struct Sources {
    /// Indices into the manifest's files.
    packed: Vec<usize>,
    raw: Vec<usize>,
}

impl Filling {
    /// Makes `dir` hold the whole runtime. Stopped half way, it holds only whole, checked files.
    pub(super) async fn fill(&self, dir: &Path, manifest: &Arc<Manifest>) -> Result<(), Error> {
        let sources = {
            let (dir, manifest) = (dir.to_owned(), Arc::clone(manifest));
            let cancel = self.job.cancel.clone();
            blocking(move || sources(&dir, &manifest, &cancel)).await?
        };
        let packed = self.fetch(dir, manifest, sources).await?;

        let (to_unpack, listed) = (dir.to_owned(), Arc::clone(manifest));
        let cancel = self.job.cancel.clone();
        let failed = blocking(move || unpack_all(&to_unpack, &listed, &packed, &cancel)).await?;
        if !failed.is_empty() {
            for &number in &failed {
                self.warn_unpacked(&manifest.files[number]);
            }
            let sources = Sources {
                packed: Vec::new(),
                raw: failed,
            };
            self.fetch(dir, manifest, sources).await?;
        }

        let (dir, manifest) = (dir.to_owned(), Arc::clone(manifest));
        blocking(move || finish(&dir, &manifest)).await
    }

    fn warn_unpacked(&self, file: &File) {
        self.job.warn(format!(
            "A packed Java file arrived damaged, so it is downloaded unpacked: {}",
            file.path
        ));
    }

    /// Downloads the raw files into place and the packed ones beside them, and says which packed
    /// ones came. A packed download that arrives damaged is asked for raw instead.
    async fn fetch(
        &self,
        dir: &Path,
        manifest: &Manifest,
        mut sources: Sources,
    ) -> Result<Vec<usize>, Error> {
        let mut options = DownloadOptions::new(&self.paths, self.concurrency);
        options.verify = self.verify;
        options.stage = Stage::DownloadingJava;
        loop {
            let raw = sources.raw.iter().map(|&number| {
                let file = &manifest.files[number];
                item(&file.raw, dir.join(&file.path))
            });
            let packed = sources.packed.iter().filter_map(|&number| {
                let lzma = manifest.files[number].lzma.as_ref()?;
                Some(item(lzma, packed_file(dir, lzma)))
            });
            let items = raw.chain(packed).collect();
            let err = match download(&self.client, items, &options, &self.job).await {
                Ok(_) => return Ok(sources.packed),
                Err(err) if err.kind() == ErrorKind::Corrupted => err,
                Err(err) => return Err(err),
            };
            // The engine's message starts with the URL whose bytes were wrong.
            let message = err.to_string();
            let (damaged, rest): (Vec<usize>, Vec<usize>) =
                sources.packed.iter().partition(|&&number| {
                    let lzma = manifest.files[number].lzma.as_ref();
                    lzma.is_some_and(|lzma| message.starts_with(&format!("{}: ", lzma.url)))
                });
            if damaged.is_empty() {
                return Err(err);
            }
            for &number in &damaged {
                self.warn_unpacked(&manifest.files[number]);
            }
            sources.packed = rest;
            sources.raw.extend(damaged);
        }
    }
}

fn item(remote: &Remote, dest: PathBuf) -> DownloadItem {
    DownloadItem::new(vec![remote.url.clone()], dest)
        .size(remote.size)
        .hash(remote.sha1)
}

fn packed_file(dir: &Path, lzma: &Remote) -> PathBuf {
    dir.join(PACKED_FOLDER).join(lzma.sha1.to_string())
}

/// Which packed files still have to come. An unpacked file that is already right needs nothing; the
/// engine checks the raw ones itself.
fn sources(dir: &Path, manifest: &Manifest, cancel: &CancellationToken) -> Result<Sources, Error> {
    let mut sources = Sources {
        packed: Vec::new(),
        raw: Vec::new(),
    };
    for (number, file) in manifest.files.iter().enumerate() {
        check(cancel)?;
        if file.lzma.is_none() {
            sources.raw.push(number);
        } else if !is_right(&dir.join(&file.path), &file.raw)? {
            sources.packed.push(number);
        }
    }
    Ok(sources)
}

fn is_right(path: &Path, wanted: &Remote) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && metadata.len() == wanted.size => {}
        Ok(_) => return Ok(false),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(Error::io(path, err)),
    }
    let mut file = fs::File::open(path).map_err(|err| Error::io(path, err))?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(Error::io(path, err)),
        }
    }
    Ok(Hash::Sha1(hasher.finalize().into()) == wanted.sha1)
}

/// Unpacks every packed file into place and deletes the packed ones. Returns the files whose packed
/// form doesn't give the right bytes.
fn unpack_all(
    dir: &Path,
    manifest: &Manifest,
    packed: &[usize],
    cancel: &CancellationToken,
) -> Result<Vec<usize>, Error> {
    let mut failed = Vec::new();
    for &number in packed {
        let file = &manifest.files[number];
        if let Some(lzma) = &file.lzma
            && !unpack(
                &packed_file(dir, lzma),
                &dir.join(&file.path),
                &file.raw,
                cancel,
            )?
        {
            failed.push(number);
        }
    }
    let folder = dir.join(PACKED_FOLDER);
    if folder.exists() {
        remove_retry(&folder)?;
    }
    Ok(failed)
}

/// `false` when `packed` can't be decoded or gives other bytes than `wanted`. `dest` gets its name
/// only when they are right.
fn unpack(
    packed: &Path,
    dest: &Path,
    wanted: &Remote,
    cancel: &CancellationToken,
) -> Result<bool, Error> {
    let input = fs::File::open(packed).map_err(|err| Error::io(packed, err))?;
    let Ok(mut decoder) =
        LzmaReader::new_mem_limit(BufReader::new(input), DECODER_MEMORY_KIB, None)
    else {
        return Ok(false);
    };
    let folder = dest.parent().unwrap_or(dest);
    fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    let mut temp = NamedTempFile::new_in(folder).map_err(|err| Error::io(folder, err))?;
    let mut hasher = Sha1::new();
    let mut size = 0;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        check(cancel)?;
        let read = match decoder.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => return Ok(false),
        };
        size += read as u64;
        // A damaged or hostile file must not fill the disk.
        if size > wanted.size {
            return Ok(false);
        }
        hasher.update(&buffer[..read]);
        temp.write_all(&buffer[..read])
            .map_err(|err| Error::io(temp.path(), err))?;
    }
    if size != wanted.size || Hash::Sha1(hasher.finalize().into()) != wanted.sha1 {
        return Ok(false);
    }
    rename_retry(&temp.into_temp_path(), dest)?;
    Ok(true)
}

fn check(cancel: &CancellationToken) -> Result<(), Error> {
    if cancel.is_cancelled() {
        Err(Error::new(ErrorKind::Cancelled, "installing Java"))
    } else {
        Ok(())
    }
}

/// Folders, then links, then modes.
fn finish(dir: &Path, manifest: &Manifest) -> Result<(), Error> {
    for directory in &manifest.directories {
        let path = dir.join(&directory.path);
        fs::create_dir_all(&path).map_err(|err| Error::io(&path, err))?;
    }
    make_links(dir, manifest)?;
    for file in manifest.files.iter().filter(|file| file.executable) {
        make_executable(&dir.join(&file.path))?;
    }
    Ok(())
}

#[cfg(unix)]
fn make_links(dir: &Path, manifest: &Manifest) -> Result<(), Error> {
    for link in &manifest.links {
        let path = dir.join(&link.path);
        clear_for_link(&path)?;
        std::os::unix::fs::symlink(&link.target, &path).map_err(|err| Error::io(&path, err))?;
    }
    Ok(())
}

/// Windows needs Developer Mode for symlinks, so a link is a copy of its target there.
#[cfg(not(unix))]
fn make_links(dir: &Path, manifest: &Manifest) -> Result<(), Error> {
    for link in &manifest.links {
        let path = dir.join(&link.path);
        // A target that is a link itself may not have been copied yet, so go to its end.
        let mut source = &link.resolved;
        for _ in 0..manifest.links.len() {
            match manifest.links.iter().find(|next| &next.path == source) {
                Some(next) => source = &next.resolved,
                None => break,
            }
        }
        clear_for_link(&path)?;
        fs::copy(dir.join(source), &path).map_err(|err| Error::io(&path, err))?;
    }
    Ok(())
}

fn clear_for_link(path: &Path) -> Result<(), Error> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|err| Error::io(folder, err))?;
    }
    if path.symlink_metadata().is_ok() {
        remove_retry(path)?;
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|err| Error::io(path, err))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), Error> {
    Ok(())
}

/// Takes out of a half-filled folder whatever the manifest doesn't put there, and every link: it
/// may hold another manifest's files, and a file must never be written through an old link.
pub(super) fn prune(dir: &Path, manifest: &Manifest) -> Result<(), Error> {
    let files: HashSet<PathBuf> = manifest
        .files
        .iter()
        .map(|file| dir.join(&file.path))
        .collect();
    let folders: HashSet<PathBuf> = manifest
        .files
        .iter()
        .map(|file| &file.path)
        .chain(manifest.links.iter().map(|link| &link.path))
        .flat_map(|path| Path::new(path).ancestors().skip(1))
        .chain(
            manifest
                .directories
                .iter()
                .flat_map(|directory| Path::new(&directory.path).ancestors()),
        )
        .map(|path| dir.join(path))
        .chain([dir.join(PACKED_FOLDER)])
        .collect();
    if dir.exists() {
        prune_folder(dir, &dir.join(PACKED_FOLDER), &files, &folders)?;
    }
    Ok(())
}

fn prune_folder(
    folder: &Path,
    packed: &Path,
    files: &HashSet<PathBuf>,
    folders: &HashSet<PathBuf>,
) -> Result<(), Error> {
    for entry in fs::read_dir(folder).map_err(|err| Error::io(folder, err))? {
        let entry = entry.map_err(|err| Error::io(folder, err))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|err| Error::io(&path, err))?;
        if kind.is_dir() && folders.contains(&path) {
            // What is packed is named by its own hash, so it is right for any manifest.
            if path != packed {
                prune_folder(&path, packed, files, folders)?;
            }
        } else if !(kind.is_file() && files.contains(&path)) {
            remove_retry(&path)?;
        }
    }
    Ok(())
}
