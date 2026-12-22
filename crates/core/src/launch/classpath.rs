//! The list of jars Java loads the game from.

use std::path::PathBuf;

use crate::error::{Error, ErrorKind};
use crate::platform::Os;

/// The jars as one argument, in their order.
pub fn join(jars: &[PathBuf], os: Os) -> Result<String, Error> {
    let separator = match os {
        Os::Windows => ";",
        Os::Linux | Os::MacOs => ":",
    };
    let jars: Vec<_> = jars.iter().map(|jar| jar.to_string_lossy()).collect();
    if jars.iter().any(|jar| jar.contains(separator)) {
        return Err(Error::new(
            ErrorKind::Invalid,
            format!("A file path contains '{separator}', which Java can't use."),
        ));
    }
    Ok(jars.join(separator))
}

#[cfg(test)]
mod tests {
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
}
