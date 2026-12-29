//! `server.properties`, and `eula.txt`, which has the same form: Java's `.properties` files. What
//! nobody changes is written back byte for byte, comments and unknown keys too.

use std::iter::Peekable;
use std::str::Chars;

use crate::error::{Error, ErrorKind};

pub(super) const FILE: &str = "server.properties";
pub const PORT: &str = "server-port";
pub const ONLINE_MODE: &str = "online-mode";
pub(super) const WHITELIST: &str = "white-list";
pub(super) const PVP: &str = "pvp";
/// What Java takes for a blank inside a line.
const BLANKS: [char; 3] = [' ', '\t', '\x0c'];
const LINE_ENDS: [char; 2] = ['\r', '\n'];

/// The settings a player can change, in the order they are shown.
const SETTINGS: [(&str, Values); 9] = [
    ("motd", Values::Text),
    (
        "gamemode",
        Values::Words(&["survival", "creative", "adventure", "spectator"]),
    ),
    (
        "difficulty",
        Values::Words(&["peaceful", "easy", "normal", "hard"]),
    ),
    ("max-players", Values::Number(1, i32::MAX as u32)),
    (PORT, Values::Number(1, u16::MAX as u32)),
    (ONLINE_MODE, Values::TrueOrFalse),
    ("level-seed", Values::Text),
    ("view-distance", Values::Number(3, 32)),
    ("simulation-distance", Values::Number(3, 32)),
];

enum Values {
    Text,
    /// In the order of the numbers that stood for them before 1.14.
    Words(&'static [&'static str]),
    Number(u32, u32),
    TrueOrFalse,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Properties {
    lines: Vec<Line>,
    /// Older servers write one byte for each letter.
    is_latin1: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    /// As it is in the file, with its line end and the lines it goes on in.
    text: String,
    /// `None` for a comment or an empty line.
    pair: Option<(String, String)>,
}

impl Properties {
    /// Java reads anything, so nothing here is an error.
    pub fn parse(bytes: &[u8]) -> Self {
        let utf8 = std::str::from_utf8(bytes).map(str::to_owned);
        let is_latin1 = utf8.is_err();
        let text = utf8.unwrap_or_else(|_| bytes.iter().copied().map(char::from).collect());
        let mut lines = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let (line, after) = rest.split_at(line_length(rest));
            lines.push(Line {
                text: line.to_owned(),
                pair: (!is_ignored(line)).then(|| read_pair(line)),
            });
            rest = after;
        }
        Self { lines, is_latin1 }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let text: String = self.lines.iter().map(|line| line.text.as_str()).collect();
        if self.is_latin1 {
            // Every letter came from one byte, or was written by `set` in ASCII.
            text.chars()
                .filter_map(|letter| u8::try_from(letter).ok())
                .collect()
        } else {
            text.into_bytes()
        }
    }

    /// The last line with this key counts, as in Java.
    pub fn get(&self, key: &str) -> Option<&str> {
        let mut pairs = self
            .lines
            .iter()
            .rev()
            .filter_map(|line| line.pair.as_ref());
        pairs
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        let line = Line {
            text: format!("{}={}\n", escaped(key, true), escaped(value, false)),
            pair: Some((key.to_owned(), value.to_owned())),
        };
        let mut lines = self.lines.iter_mut().rev();
        let is_it = |line: &&mut Line| line.pair.as_ref().is_some_and(|(name, _)| name == key);
        if let Some(there) = lines.find(is_it) {
            *there = line;
            return;
        }
        if let Some(last) = self.lines.last_mut()
            && !last.text.ends_with(LINE_ENDS)
        {
            last.text.push('\n');
        }
        self.lines.push(line);
    }

    /// The settings a player can change that this server has, with their values. A version without a
    /// setting has no line for it.
    pub fn settings(&self) -> Vec<(&'static str, &str)> {
        let shown = SETTINGS
            .iter()
            .filter_map(|(key, _)| Some((*key, self.get(key)?)));
        shown.collect()
    }

    /// Changes one of the settings a player can change. The error says what the value may be.
    pub fn change(&mut self, key: &str, value: &str) -> Result<(), Error> {
        let invalid = |words| Err(Error::new(ErrorKind::Invalid, words));
        let Some((_, values)) = SETTINGS.iter().find(|(name, _)| *name == key) else {
            let names: Vec<&str> = SETTINGS.iter().map(|(name, _)| *name).collect();
            return invalid(format!(
                "Prism Rust can't change {key}. It can change {}.",
                names.join(", ")
            ));
        };
        let written = match values {
            Values::Text => value.to_owned(),
            Values::TrueOrFalse => match value.to_ascii_lowercase().as_str() {
                word @ ("true" | "false") => word.to_owned(),
                _ => return invalid(format!("{key} is true or false.")),
            },
            Values::Number(least, most) => match value.parse::<u32>() {
                Ok(number) if (*least..=*most).contains(&number) => number.to_string(),
                _ => return invalid(format!("{key} is a number from {least} to {most}.")),
            },
            Values::Words(words) => {
                let number = value.parse().ok().filter(|number| *number < words.len());
                let word = || words.iter().position(|w| w.eq_ignore_ascii_case(value));
                let Some(number) = number.or_else(word) else {
                    return invalid(format!("{key} is one of {}.", words.join(", ")));
                };
                // A server from before the words takes a word for its default.
                let takes_numbers = self.get(key).is_some_and(|now| now.parse::<u32>().is_ok());
                if takes_numbers {
                    number.to_string()
                } else {
                    words[number].to_owned()
                }
            }
        };
        self.set(key, &written);
        Ok(())
    }

    /// The port the server will listen on, when the file says one.
    pub fn port(&self) -> Option<u16> {
        let port = self.get(PORT)?.trim().parse().ok();
        port.filter(|port| *port > 0)
    }
}

fn is_ignored(line: &str) -> bool {
    let line = line.trim_start_matches(BLANKS);
    line.trim_end_matches(LINE_ENDS).is_empty() || line.starts_with(['#', '!'])
}

/// Up to the end of the line, or of the last line it goes on in: a `\` at the end of one joins the
/// next to it, except in a comment.
fn line_length(text: &str) -> usize {
    let can_go_on = !is_ignored(text.split_inclusive(LINE_ENDS).next().unwrap_or(text));
    let mut is_escaped = false;
    let mut letters = text.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\r' | '\n' => {
                let is_pair =
                    letter == '\r' && letters.next_if(|(_, next)| *next == '\n').is_some();
                if !(is_escaped && can_go_on) {
                    return at + if is_pair { 2 } else { 1 };
                }
                is_escaped = false;
            }
            '\\' => is_escaped = !is_escaped,
            _ => is_escaped = false,
        }
    }
    text.len()
}

/// `=`, `:` or a blank ends the key.
fn read_pair(line: &str) -> (String, String) {
    let line = line.trim_start_matches(BLANKS);
    let mut letters = line.trim_end_matches(LINE_ENDS).chars().peekable();
    let key = unescaped(&mut letters, |letter| {
        BLANKS.contains(&letter) || matches!(letter, '=' | ':')
    });
    skip_blanks(&mut letters);
    if letters
        .next_if(|letter| matches!(letter, '=' | ':'))
        .is_some()
    {
        skip_blanks(&mut letters);
    }
    (key, unescaped(&mut letters, |_| false))
}

fn skip_blanks(letters: &mut Peekable<Chars>) {
    while letters.next_if(|letter| BLANKS.contains(letter)).is_some() {}
}

fn unescaped(letters: &mut Peekable<Chars>, ends: impl Fn(char) -> bool) -> String {
    // Java's own letters: one outside the first 65,536 is two of them, each with its `\u`.
    let mut units: Vec<u16> = Vec::new();
    while let Some(letter) = letters.next_if(|letter| !ends(*letter)) {
        let plain = match letter {
            '\\' => match letters.next() {
                Some('u') => {
                    let digits: String = letters.by_ref().take(4).collect();
                    units.extend(u16::from_str_radix(&digits, 16));
                    continue;
                }
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('f') => '\x0c',
                Some(end @ ('\r' | '\n')) => {
                    if end == '\r' {
                        letters.next_if_eq(&'\n');
                    }
                    skip_blanks(letters);
                    continue;
                }
                Some(other) => other,
                None => break,
            },
            plain => plain,
        };
        units.extend_from_slice(plain.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&units)
}

/// ASCII only, which every version reads the same way.
fn escaped(text: &str, is_key: bool) -> String {
    let mut out = String::new();
    for (at, letter) in text.chars().enumerate() {
        match letter {
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x0c' => out.push_str("\\f"),
            '\\' | '=' | ':' | '#' | '!' => out.extend(['\\', letter]),
            ' ' if is_key || at == 0 => out.push_str("\\ "),
            ' '..='~' => out.push(letter),
            _ => {
                for unit in letter.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITTEN: &str = "#Minecraft server properties\r\n#Mon Dec 28 2026\nmotd=A \\: b \\= c\n\
         level-type=minecraft\\:normal\n\n  ! a comment \\\nsome-mods.key : its value \nempty=\n\
         long=one\\\n    two\nport 7\nmotd=last\\u00e9\\ud83d\\ude00";

    #[test]
    fn what_nobody_changes_comes_back_as_it_was() {
        let read = Properties::parse(WRITTEN.as_bytes());
        assert_eq!(read.to_bytes(), WRITTEN.as_bytes());
        for (key, value) in [
            ("level-type", "minecraft:normal"),
            ("some-mods.key", "its value "),
            ("empty", ""),
            ("long", "onetwo"),
            ("port", "7"),
            // The last of the two.
            ("motd", "last\u{e9}\u{1f600}"),
        ] {
            assert_eq!(read.get(key), Some(value), "{key}");
        }
        assert_eq!(read.get("a"), None, "a comment isn't a key");

        // A server from before UTF-8 wrote this é.
        let latin1 = b"motd=caf\xe9\nmax-players=20\n";
        let mut read = Properties::parse(latin1);
        assert_eq!(read.get("motd"), Some("caf\u{e9}"));
        assert_eq!(read.to_bytes(), latin1);
        read.set("max-players", "5");
        assert_eq!(read.to_bytes(), b"motd=caf\xe9\nmax-players=5\n");
    }

    #[test]
    fn a_change_touches_its_own_line_and_escapes_what_java_would() {
        let mut file = Properties::parse(WRITTEN.as_bytes());
        file.set("motd", " Friday: 5=6 #\u{e9}\u{1f600}");
        file.set("long", "x");
        file.set("new-key", "C:\\worlds");
        let written = String::from_utf8(file.to_bytes()).unwrap();
        let start = WRITTEN.split("long=").next().unwrap();
        let end = "long=x\nport 7\nmotd=\\ Friday\\: 5\\=6 \\#\\u00E9\\uD83D\\uDE00\n\
                   new-key=C\\:\\\\worlds\n";
        assert_eq!(written, format!("{start}{end}"));

        let again = Properties::parse(written.as_bytes());
        assert_eq!(again.get("motd"), Some(" Friday: 5=6 #\u{e9}\u{1f600}"));
        assert_eq!(again.get("new-key"), Some("C:\\worlds"));

        let mut cut = Properties::parse(b"a=1");
        cut.set("b", "2");
        assert_eq!(cut.to_bytes(), b"a=1\nb=2\n");
    }

    #[test]
    fn a_setting_takes_only_values_the_server_understands() {
        let mut file = Properties::parse(b"gamemode=survival\ndifficulty=1\n");
        let mut change = |key: &str, value: &str| {
            let done = file.change(key, value);
            done.map(|()| file.get(key).unwrap().to_owned())
                .map_err(|err| err.sentence().to_owned())
        };
        let ok = |value: &str| Ok(value.to_owned());
        let no = |words: &str| Err(words.to_owned());
        assert_eq!(change("motd", "Hi: \u{e9}"), ok("Hi: \u{e9}"));
        assert_eq!(change("gamemode", "Creative"), ok("creative"));
        assert_eq!(change("gamemode", "2"), ok("adventure"));
        // This file counts, as servers did before the words.
        assert_eq!(change("difficulty", "hard"), ok("3"));
        assert_eq!(change("online-mode", "FALSE"), ok("false"));
        assert_eq!(change("view-distance", "32"), ok("32"));
        assert_eq!(change("server-port", "65535"), ok("65535"));

        let words = "difficulty is one of peaceful, easy, normal, hard.";
        assert_eq!(change("difficulty", "4"), no(words));
        let words = "online-mode is true or false.";
        assert_eq!(change("online-mode", "no"), no(words));
        let words = "view-distance is a number from 3 to 32.";
        assert_eq!(change("view-distance", "2"), no(words));
        let words = "server-port is a number from 1 to 65535.";
        assert_eq!(change("server-port", "0"), no(words));
        let words = change("white-list", "false").unwrap_err();
        assert!(words.starts_with("Prism Rust can't change white-list. It can change motd, "));
        assert_eq!(file.get("white-list"), None);
        assert_eq!(file.get("view-distance"), Some("32"), "as it was");
    }

    #[test]
    fn the_settings_a_real_server_has_are_shown_in_their_order() {
        let real = include_bytes!("../../tests/fixtures/server/1.21.1.properties");
        let file = Properties::parse(real);
        assert_eq!(file.to_bytes(), real);
        assert_eq!(
            file.settings(),
            [
                ("motd", "A Minecraft Server"),
                ("gamemode", "survival"),
                ("difficulty", "easy"),
                ("max-players", "20"),
                ("server-port", "25565"),
                ("online-mode", "true"),
                ("level-seed", ""),
                ("view-distance", "10"),
                ("simulation-distance", "10"),
            ]
        );
        assert_eq!(file.port(), Some(25565));
        let old = Properties::parse(b"server-port=\nmotd=x\n");
        assert_eq!((old.port(), old.settings().len()), (None, 2));
    }
}
