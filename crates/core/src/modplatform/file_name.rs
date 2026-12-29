//! The names a site gives its files, which not every system can hold.

/// The rules are the same everywhere, so that an installation can move to another computer.
const LONGEST: usize = 200;

/// The name to save a file under: the site's own, with `-` for each character Windows can't write. A
/// `:` there would even put the bytes into a hidden part of another file. `None` for a name that can't
/// be used: one that leads to another folder, that Windows cuts short or takes for a device, or that
/// doesn't end in `ending`, which is `.jar` for a mod.
pub fn safe_file_name(name: &str, ending: &str) -> Option<String> {
    if name.contains(['/', '\\']) || name.contains(char::is_control) {
        return None;
    }
    let safe = name.replace([':', '*', '?', '"', '<', '>', '|'], "-");
    let is_right = !safe.starts_with('.')
        && !safe.ends_with(['.', ' '])
        && safe.len() <= LONGEST
        && safe
            .to_ascii_lowercase()
            .ends_with(&ending.to_ascii_lowercase())
        && !is_device_name(&safe);
    is_right.then_some(safe)
}

/// Whether Windows takes a file of this name for a device: `NUL`, and `nul.jar` too.
pub fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_ascii_uppercase();
    if matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    let mut number = port.unwrap_or_default().chars();
    matches!(
        (number.next(), number.next()),
        (Some('1'..='9' | '¹' | '²' | '³'), None)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_windows_cant_hold_is_written_another_way() {
        for (name, saved) in [
            ("sodium-0.6.0+mc1.21.1.jar", "sodium-0.6.0+mc1.21.1.jar"),
            ("A: B.jar", "A- B.jar"),
            (r#"*?"<>|.jar"#, "------.jar"),
            ("CONfig.jar", "CONfig.jar"),
            ("com10.jar", "com10.jar"),
            ("a..b.jar", "a..b.jar"),
            ("Ünïcode мод.JAR", "Ünïcode мод.JAR"),
        ] {
            assert_eq!(safe_file_name(name, ".jar").as_deref(), Some(saved));
        }
        let pack = safe_file_name("Bingo: Ultimate-3.0.0.mrpack", ".mrpack");
        assert_eq!(pack.as_deref(), Some("Bingo- Ultimate-3.0.0.mrpack"));
        let longest = format!("{}.jar", "a".repeat(196));
        assert_eq!(safe_file_name(&longest, ".jar"), Some(longest));
    }

    #[test]
    fn a_name_that_leads_elsewhere_is_refused() {
        let too_long = format!("{}.jar", "a".repeat(197));
        for name in [
            "",
            "a/b.jar",
            r"..\a.jar",
            "a\n.jar",
            ".a.jar",
            ".jar",
            "a.jar.",
            "a.jar ",
            "a.zip",
            "jar",
            "NUL.jar",
            "nul .jar",
            "Aux.x.jar",
            "com1.x.jar",
            "LPT³.jar",
            &too_long,
        ] {
            assert_eq!(safe_file_name(name, ".jar"), None, "{name:?}");
        }
    }

    #[test]
    fn a_device_has_no_ending_of_its_own() {
        for name in ["CON", "prn", "aux.txt", "LPT9", "com²"] {
            assert!(is_device_name(name), "{name}");
        }
        for name in ["", "COM", "COM0", "COM12", "console", "my.nul", "lpt"] {
            assert!(!is_device_name(name), "{name}");
        }
    }
}
