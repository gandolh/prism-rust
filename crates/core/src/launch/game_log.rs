//! What the game prints, kept in a file that can't grow without end.
//!
//! Mojang's logging config makes the game print each log line as a `log4j:Event` element. They
//! become plain lines, without their times: the game's own `logs/latest.log` has those.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::mask::Mask;
use crate::error::Error;
use crate::fs::{remove_retry, rename_retry};

/// The file and the one before it: twice this at most.
pub const FILE_CAP: u64 = 10 * 1024 * 1024;
/// Whatever is longer is kept as it came, in pieces.
const LONGEST_LINE: u64 = 1024 * 1024;
const BATCH: usize = 256;

const EVENT_START: &str = "<log4j:Event";
const EVENT_END: &str = "</log4j:Event>";
const CDATA_START: &str = "<![CDATA[";
const CDATA_END: &str = "]]>";

/// Reads one of the game's pipes to its end, or until `stop`, whatever happens to the lines: a full
/// pipe would freeze the game.
pub async fn read(
    pipe: impl AsyncRead + Unpin,
    lines: mpsc::Sender<String>,
    stop: CancellationToken,
) {
    let mut pipe = BufReader::new(pipe);
    let mut events = Events::default();
    let mut is_open = true;
    while is_open {
        let mut bytes = Vec::new();
        let mut piece = (&mut pipe).take(LONGEST_LINE);
        is_open = tokio::select! {
            read = piece.read_until(b'\n', &mut bytes) => read.is_ok_and(|length| length > 0),
            () = stop.cancelled() => false,
        };
        // What came before the end of the pipe, or before `stop`, may be a line without its end.
        let mut plain = Vec::new();
        if !bytes.is_empty() {
            let text = String::from_utf8_lossy(&bytes);
            events.feed(text.trim_end_matches(['\r', '\n']), &mut plain);
        }
        if !is_open {
            events.finish(&mut plain);
        }
        for line in plain {
            // Refused only when the writer is gone.
            let _ = lines.send(line).await;
        }
    }
}

/// Writes the lines until every reader is done.
pub async fn write(mut lines: mpsc::Receiver<String>, mut output: OutputFile) {
    let mut batch = Vec::new();
    while lines.recv_many(&mut batch, BATCH).await > 0 {
        let ready = std::mem::take(&mut batch);
        let written = tokio::task::spawn_blocking(move || {
            for line in &ready {
                output.write(line);
            }
            output
        });
        match written.await {
            Ok(back) => output = back,
            Err(_) => return,
        }
    }
}

/// The lines of one start of the game: `<name>`, and `<name>.1` with what came before it once the
/// first is full.
#[derive(Debug)]
pub struct OutputFile {
    path: PathBuf,
    /// `None` after a failed write. The rest of the output is lost and the game goes on.
    file: Option<File>,
    length: u64,
    cap: u64,
    mask: Mask,
}

impl OutputFile {
    /// Replaces the files of an earlier start. The folder must exist. Blocks.
    pub fn create(path: PathBuf, cap: u64, mask: Mask) -> Result<Self, Error> {
        let before = before(&path);
        if before.exists() {
            remove_retry(&before)?;
        }
        let file = File::create(&path).map_err(|err| Error::io(&path, err))?;
        Ok(Self {
            path,
            file: Some(file),
            length: 0,
            cap,
            mask,
        })
    }

    fn write(&mut self, line: &str) {
        if self.file.is_none() {
            return;
        }
        if let Err(err) = self.try_write(&self.mask.apply(line)) {
            tracing::warn!(
                error = &err as &dyn std::error::Error,
                "the rest of the game's output isn't kept"
            );
            self.file = None;
        }
    }

    fn try_write(&mut self, line: &str) -> Result<(), Error> {
        let fail = |err: io::Error| Error::io(&self.path, err);
        let length = line.len() as u64 + 1;
        if self.length > 0 && self.length + length > self.cap {
            // Closed first: Windows doesn't always rename an open file.
            self.file = None;
            rename_retry(&self.path, &before(&self.path))?;
            self.file = Some(File::create(&self.path).map_err(fail)?);
            self.length = 0;
        }
        if let Some(file) = &mut self.file {
            file.write_all(format!("{line}\n").as_bytes())
                .map_err(fail)?;
            self.length += length;
        }
        Ok(())
    }
}

fn before(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// Turns printed lines into plain ones, holding back an event until all of it is here.
#[derive(Debug, Default)]
struct Events {
    /// Empty between events.
    event: String,
}

impl Events {
    fn feed(&mut self, line: &str, plain: &mut Vec<String>) {
        let mut rest = line;
        if self.event.is_empty() {
            let Some(start) = rest.find(EVENT_START) else {
                plain.push(rest.to_owned());
                return;
            };
            if !rest[..start].trim().is_empty() {
                plain.push(rest[..start].to_owned());
            }
            rest = &rest[start..];
        } else {
            self.event.push('\n');
        }
        self.event += rest;
        // A message may hold the end tag too, so finding one isn't enough.
        if rest.contains(EVENT_END)
            && let Some((text, after)) = parse(&self.event)
        {
            let after = after.to_owned();
            plain.push(text);
            self.event.clear();
            if !after.trim().is_empty() {
                self.feed(&after, plain);
            }
        } else if self.event.len() as u64 > LONGEST_LINE {
            self.finish(plain);
        }
    }

    /// An event without its end is kept as it came.
    fn finish(&mut self, plain: &mut Vec<String>) {
        if !self.event.is_empty() {
            plain.push(std::mem::take(&mut self.event));
        }
    }
}

/// `[thread/LEVEL]: message`, the stack trace on the lines after it, and what follows the event.
/// `None` when the event has no end yet.
fn parse(event: &str) -> Option<(String, &str)> {
    let (tag, mut rest) = event.split_once('>')?;
    let (mut message, mut trace, mut ignored) = (String::new(), String::new(), String::new());
    let mut into = &mut ignored;
    loop {
        let (text, markup) = rest.split_at(rest.find('<')?);
        *into += &unescape(text);
        if let Some(cdata) = markup.strip_prefix(CDATA_START) {
            let (text, after) = cdata.split_once(CDATA_END)?;
            *into += text;
            rest = after;
            continue;
        }
        let (tag, after) = markup.split_once('>')?;
        rest = after;
        into = match tag {
            "<log4j:Message" => &mut message,
            "<log4j:Throwable" => &mut trace,
            "</log4j:Event" => break,
            _ => &mut ignored,
        };
    }
    let thread = attribute(tag, "thread");
    let level = attribute(tag, "level");
    let mut text = format!("[{thread}/{level}]: {}", message.trim_end());
    if !trace.trim().is_empty() {
        text.push('\n');
        text += trace.trim_end();
    }
    Some((text, rest))
}

/// log4j escapes `<`, `>`, `&` and `"` in these.
fn attribute(tag: &str, name: &str) -> String {
    let value = tag
        .split_once(&format!(" {name}=\""))
        .and_then(|(_, rest)| rest.split_once('"'));
    value.map_or_else(String::new, |(value, _)| unescape(value))
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn plain(printed: &str) -> Vec<String> {
        let mut events = Events::default();
        let mut plain = Vec::new();
        for line in printed.lines() {
            events.feed(line, &mut plain);
        }
        events.finish(&mut plain);
        plain
    }

    #[test]
    fn an_event_becomes_its_message_and_its_stack_trace() {
        let printed = r#"<log4j:Event logger="a.B" timestamp="1734700000000" level="ERROR" thread="Worker &lt;1&gt;">
	<log4j:Message><![CDATA[Couldn't load <pack> & "more"
in two lines]]></log4j:Message>
	<log4j:Throwable><![CDATA[java.io.IOException: gone
	at a.B.load(B.java:12)
]]></log4j:Throwable>
</log4j:Event>
<log4j:Event logger="a.B" timestamp="1734700000001" level="INFO" thread="Render thread">
	<log4j:Message><![CDATA[Setting user: Steve]]></log4j:Message>
</log4j:Event>"#;
        assert_eq!(
            plain(printed),
            [
                "[Worker <1>/ERROR]: Couldn't load <pack> & \"more\"\nin two lines\n\
                 java.io.IOException: gone\n\tat a.B.load(B.java:12)",
                "[Render thread/INFO]: Setting user: Steve",
            ]
        );
    }

    /// log4j ends the CDATA, escapes the marks that would have ended it, and starts another.
    #[test]
    fn a_message_may_hold_the_marks_that_end_it() {
        let printed = r#"<log4j:Event level="INFO" thread="main"><log4j:Message><![CDATA[a </log4j:Event>
b ]]>]]&gt;<![CDATA[ c]]></log4j:Message></log4j:Event>"#;
        assert_eq!(plain(printed), ["[main/INFO]: a </log4j:Event>\nb ]]> c"]);
    }

    #[test]
    fn plain_lines_pass_through_around_events_and_half_an_event_is_kept() {
        let printed = r#"Java HotSpot(TM) warning: <something>

before<log4j:Event level="INFO" thread="main"><log4j:Message><![CDATA[x]]></log4j:Message></log4j:Event>after
<log4j:Event level="INFO" thread="main">
	<log4j:Message><![CDATA[cut"#;
        assert_eq!(
            plain(printed),
            [
                "Java HotSpot(TM) warning: <something>",
                "",
                "before",
                "[main/INFO]: x",
                "after",
                "<log4j:Event level=\"INFO\" thread=\"main\">\n\t<log4j:Message><![CDATA[cut",
            ]
        );
    }

    #[test]
    fn a_full_file_moves_aside_and_an_earlier_starts_files_go() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("out.log");
        let older = folder.path().join("out.log.1");
        fs::write(&path, "an earlier start").unwrap();
        fs::write(&older, "an earlier start").unwrap();

        // Room for two lines of four letters and their ends.
        let mut output = OutputFile::create(path.clone(), 10, Mask::default()).unwrap();
        assert!(!older.exists());
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        output.write("one1");
        output.write("two2");
        assert_eq!(read(&path), "one1\ntwo2\n");
        assert!(!older.exists());

        output.write("thr3");
        assert_eq!(read(&older), "one1\ntwo2\n");
        assert_eq!(read(&path), "thr3\n");
        output.write("longer than the cap");
        output.write("end5");
        assert_eq!(read(&older), "longer than the cap\n");
        assert_eq!(read(&path), "end5\n");
    }
}
