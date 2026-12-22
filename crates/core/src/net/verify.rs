//! Hashes, and the verify index: the files already checked, so that a start doesn't read gigabytes
//! again.

use std::collections::HashMap;
use std::fmt;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha1::Sha1;
use sha2::{Digest, Sha512};

use crate::error::Error;
use crate::fs::write_atomic;

/// What a file's bytes must hash to. Mojang lists SHA-1, Modrinth SHA-512.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha1([u8; 20]),
    Sha512([u8; 64]),
}

impl Hash {
    /// 40 hex digits are a SHA-1 and 128 a SHA-512; anything else is `None`.
    pub fn from_hex(text: &str) -> Option<Self> {
        match text.len() {
            40 => bytes_from_hex(text).map(Self::Sha1),
            128 => bytes_from_hex(text).map(Self::Sha512),
            _ => None,
        }
    }
}

/// Lower-case hex, as Mojang and Modrinth write it.
impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes: &[u8] = match self {
            Self::Sha1(bytes) => bytes,
            Self::Sha512(bytes) => bytes,
        };
        bytes.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

fn bytes_from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let mut digits = text.chars().map(|digit| digit.to_digit(16));
    for byte in &mut bytes {
        let value = digits.next()?? * 16 + digits.next()??;
        *byte = u8::try_from(value).ok()?;
    }
    digits.next().is_none().then_some(bytes)
}

/// Counts and hashes bytes as they pass, with the algorithm of the hash they should have.
pub(super) struct Checker {
    expected: Option<Hash>,
    hasher: Hasher,
    len: u64,
}

enum Hasher {
    None,
    Sha1(Sha1),
    Sha512(Sha512),
}

impl Checker {
    pub(super) fn new(expected: Option<Hash>) -> Self {
        let hasher = match expected {
            None => Hasher::None,
            Some(Hash::Sha1(_)) => Hasher::Sha1(Sha1::new()),
            Some(Hash::Sha512(_)) => Hasher::Sha512(Sha512::new()),
        };
        Self {
            expected,
            hasher,
            len: 0,
        }
    }

    /// The same check with nothing counted yet.
    pub(super) fn fresh(&self) -> Self {
        Self::new(self.expected)
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        self.len += bytes.len() as u64;
        match &mut self.hasher {
            Hasher::None => {}
            Hasher::Sha1(hasher) => hasher.update(bytes),
            Hasher::Sha512(hasher) => hasher.update(bytes),
        }
    }

    pub(super) fn len(&self) -> u64 {
        self.len
    }

    /// Whether the bytes so far are the whole file. What isn't known can't be wrong.
    pub(super) fn is_right(&self, size: Option<u64>) -> bool {
        let actual = match &self.hasher {
            Hasher::None => None,
            Hasher::Sha1(hasher) => Some(Hash::Sha1(hasher.clone().finalize().into())),
            Hasher::Sha512(hasher) => Some(Hash::Sha512(hasher.clone().finalize().into())),
        };
        size.is_none_or(|size| size == self.len) && actual == self.expected
    }
}

/// `verify-index.tsv` in the cache folder: a line per file with its size, its time of change in
/// nanoseconds, its hash and its absolute path. Losing it costs hashing everything once.
pub(super) struct VerifyIndex {
    file: PathBuf,
    checked: HashMap<PathBuf, Entry>,
    changed: bool,
}

#[derive(PartialEq, Eq)]
struct Entry {
    size: u64,
    modified: u128,
    hash: Hash,
}

impl Entry {
    /// `None` for a file whose time is before 1970, which is then hashed every time.
    fn new(metadata: &Metadata, hash: Hash) -> Option<Self> {
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            size: metadata.len(),
            modified: modified.as_nanos(),
            hash,
        })
    }
}

impl VerifyIndex {
    /// A file that is missing or damaged is an empty index.
    pub(super) fn load(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        Self {
            file,
            checked: text.lines().filter_map(parse_line).collect(),
            changed: false,
        }
    }

    /// Whether this very file, unchanged since, was found to have this hash.
    pub(super) fn holds(&self, path: &Path, metadata: &Metadata, hash: Hash) -> bool {
        let now = Entry::new(metadata, hash);
        now.is_some() && self.checked.get(path) == now.as_ref()
    }

    pub(super) fn record(&mut self, path: &Path, metadata: &Metadata, hash: Hash) {
        if let Some(entry) = Entry::new(metadata, hash) {
            self.checked.insert(path.to_owned(), entry);
            self.changed = true;
        }
    }

    /// Writes nothing when nothing was recorded.
    pub(super) fn save(&self) -> Result<(), Error> {
        if !self.changed {
            return Ok(());
        }
        let mut text = String::new();
        for (path, entry) in &self.checked {
            // A path the format can't hold is hashed again next time.
            if let Some(path) = path.to_str().filter(|path| !path.contains(['\n', '\r'])) {
                let Entry {
                    size,
                    modified,
                    hash,
                } = entry;
                text.push_str(&format!("{size}\t{modified}\t{hash}\t{path}\n"));
            }
        }
        write_atomic(&self.file, text.as_bytes())
    }
}

fn parse_line(line: &str) -> Option<(PathBuf, Entry)> {
    let mut fields = line.splitn(4, '\t');
    let entry = Entry {
        size: fields.next()?.parse().ok()?,
        modified: fields.next()?.parse().ok()?,
        hash: Hash::from_hex(fields.next()?)?,
    };
    Some((fields.next()?.into(), entry))
}
