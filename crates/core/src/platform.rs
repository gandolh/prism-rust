//! The computer a decision is made for. It is a value, so that tests on one system cover all three.

use std::fmt;
use std::sync::OnceLock;

use crate::error::{Error, ErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Os {
    Windows,
    Linux,
    MacOs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    X86_64,
    X86,
    Aarch64,
}

/// A system and an architecture: this computer's, or the one a Java runtime was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
}

impl Os {
    /// Mojang's name for it in version files.
    pub fn rule_name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::MacOs => "osx",
        }
    }
}

impl Arch {
    /// `x86` is the only one Mojang's version files use.
    pub fn rule_name(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::X86 => "x86",
            Self::Aarch64 => "aarch64",
        }
    }
}

/// `windows x86_64`
impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.os.rule_name(), self.arch.rule_name())
    }
}

impl Platform {
    /// What this program was built for: an x86_64 build on an ARM computer says x86_64.
    pub fn current() -> Result<Self, Error> {
        Self::from_names(std::env::consts::OS, std::env::consts::ARCH)
    }

    fn from_names(os: &str, arch: &str) -> Result<Self, Error> {
        let os = match os {
            "windows" => Some(Os::Windows),
            "linux" => Some(Os::Linux),
            "macos" => Some(Os::MacOs),
            _ => None,
        };
        let arch = match arch {
            "x86_64" => Some(Arch::X86_64),
            "x86" => Some(Arch::X86),
            "aarch64" => Some(Arch::Aarch64),
            _ => None,
        };
        match (os, arch) {
            (Some(os), Some(arch)) => Ok(Self { os, arch }),
            _ => Err(Error::new(
                ErrorKind::Unsupported,
                "Prism Rust runs on Windows, Linux and macOS.",
            )),
        }
    }
}

/// This computer's system version, for rules that ask for one: `10.0.<build>` on Windows, 11
/// included, the product version on macOS, the kernel's release on Linux. Empty when the system
/// won't say. Read once; on macOS that first call waits for a short program.
pub fn os_version() -> String {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(read_os_version).clone()
}

#[cfg(windows)]
fn read_os_version() -> String {
    let version = windows_version::OsVersion::current();
    format!("{}.{}.{}", version.major, version.minor, version.build)
}

#[cfg(target_os = "macos")]
fn read_os_version() -> String {
    let output = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output();
    text_or_empty(output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_os_version() -> String {
    text_or_empty(std::fs::read_to_string("/proc/sys/kernel/osrelease"))
}

#[cfg(not(windows))]
fn text_or_empty(read: std::io::Result<String>) -> String {
    match read {
        Ok(text) => text.trim().to_owned(),
        Err(err) => {
            tracing::warn!("this system's version can't be read: {err}");
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_systems_have_a_platform_and_others_are_unsupported() {
        let platform = |os, arch| Platform::from_names(os, arch);
        assert_eq!(
            platform("macos", "aarch64").unwrap(),
            Platform {
                os: Os::MacOs,
                arch: Arch::Aarch64
            }
        );
        assert_eq!(
            platform("windows", "x86").unwrap().to_string(),
            "windows x86"
        );
        for (os, arch) in [("freebsd", "x86_64"), ("linux", "riscv64")] {
            let err = platform(os, arch).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Unsupported);
            assert_eq!(
                err.sentence(),
                "Prism Rust runs on Windows, Linux and macOS."
            );
        }
    }

    #[test]
    fn this_computer_has_a_dotted_version() {
        let version = os_version();
        let mut parts = version.split('.');
        assert!(
            parts.next().is_some_and(|part| part.parse::<u32>().is_ok()),
            "{version}"
        );
        assert!(parts.next().is_some(), "{version}");
        assert_eq!(version.trim(), version);
    }

    #[cfg(windows)]
    #[test]
    fn windows_10_and_11_say_10_0_and_the_build() {
        let version = os_version();
        let build = version.strip_prefix("10.0.").unwrap();
        assert!(build.parse::<u32>().unwrap() >= 10_240, "{version}");
    }
}
