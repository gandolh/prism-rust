//! What a server prints, and what may be typed to it.

use std::collections::VecDeque;

use tokio::sync::watch;

use crate::error::{Error, ErrorKind};

/// The most lines kept in memory. The server's own `logs/latest.log` has them all.
pub const CONSOLE_LINES: usize = 2_000;

#[derive(Debug, Default)]
pub struct Console {
    ring: watch::Sender<Ring>,
}

#[derive(Debug, Default)]
struct Ring {
    lines: VecDeque<String>,
    /// All there ever were, the forgotten ones too.
    count: u64,
}

impl Console {
    pub(super) fn push(&self, line: String) {
        self.ring.send_modify(|ring| {
            if ring.lines.len() == CONSOLE_LINES {
                ring.lines.pop_front();
            }
            ring.lines.push_back(line);
            ring.count += 1;
        });
    }

    /// The lines after the first `seen`, and how many there have been by now. A reader who comes back
    /// too late misses the ones that are forgotten: the server never waits for one.
    pub fn since(&self, seen: u64) -> (Vec<String>, u64) {
        let ring = self.ring.borrow();
        let new = usize::try_from(ring.count.saturating_sub(seen)).unwrap_or(usize::MAX);
        let known = ring.lines.len().saturating_sub(new);
        (ring.lines.iter().skip(known).cloned().collect(), ring.count)
    }

    /// Returns when there have been more than `seen` lines.
    pub async fn more_than(&self, seen: u64) {
        let mut ring = self.ring.subscribe();
        // Fails only without a sender, and `self` is one.
        let _ = ring.wait_for(|ring| ring.count > seen).await;
    }

    pub(super) fn last(&self, most: usize) -> Vec<String> {
        let ring = self.ring.borrow();
        let known = ring.lines.len().saturating_sub(most);
        ring.lines.iter().skip(known).cloned().collect()
    }

    pub(super) fn any(&self, is_it: impl Fn(&str) -> bool) -> bool {
        self.ring.borrow().lines.iter().any(|line| is_it(line))
    }
}

/// One command as the console reads it. A line break would make two of it, the second with an
/// operator's rights and seen by nobody.
pub(super) fn command(text: &str) -> Result<&str, Error> {
    if text.contains(['\n', '\r']) {
        let words = "A command can't contain a line break.";
        return Err(Error::new(ErrorKind::Invalid, words));
    }
    // Typed as in the game's chat.
    Ok(text.strip_prefix('/').unwrap_or(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_two_thousand_lines_are_kept_and_a_reader_gets_what_is_new() {
        let console = Console::default();
        assert_eq!(console.since(0), (Vec::new(), 0));
        for number in 1..=2_003 {
            console.push(number.to_string());
        }
        let (lines, count) = console.since(0);
        assert_eq!((lines.len(), count), (2_000, 2_003));
        assert_eq!((lines[0].as_str(), lines[1_999].as_str()), ("4", "2003"));
        assert_eq!(console.since(2_001).0, ["2002", "2003"]);
        assert_eq!(console.since(2_003), (Vec::new(), 2_003));
        assert_eq!(console.last(2), ["2002", "2003"]);
    }

    #[test]
    fn a_command_is_one_line_without_its_slash() {
        assert_eq!(command("/op Steve").unwrap(), "op Steve");
        assert_eq!(command("say a/b").unwrap(), "say a/b");
        assert_eq!(command("//wand").unwrap(), "/wand");
        for text in ["say hi\nstop", "say hi\rstop", "stop\n"] {
            let refused = command(text).unwrap_err();
            assert_eq!(refused.sentence(), "A command can't contain a line break.");
        }
    }
}
