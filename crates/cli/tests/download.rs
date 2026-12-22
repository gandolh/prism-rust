//! Runs the built `prism-rust-cli download` against a server on this computer.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};
use std::thread;

/// "0123456789" 200,000 times. The hash is sha1sum's.
const BODY_SHA1: &str = "be9e798db93e387f48c6ab4ae45045191cf2d1c3";

fn body() -> Vec<u8> {
    b"0123456789".repeat(200_000)
}

/// Answers every request with the same body. Returns the server's address.
fn serve() -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let head = BufReader::new(&stream).lines();
            head.map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .for_each(drop);
            let body = body();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(&body));
        }
    });
    Ok(format!("http://{address}"))
}

fn download(folder: &Path, args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .current_dir(folder)
        .arg("--data-dir")
        .arg(folder.join("data"))
        .arg("download")
        .args(args)
        .output()
}

#[test]
fn a_file_is_saved_under_its_name_or_where_to_says() {
    let folder = tempfile::tempdir().unwrap();
    let url = format!("{}/files/thing.bin?from=here", serve().unwrap());
    for (args, saved) in [
        (vec![url.as_str(), BODY_SHA1], "thing.bin"),
        (
            vec![url.as_str(), BODY_SHA1, "--to", "other.bin"],
            "other.bin",
        ),
    ] {
        let ran = download(folder.path(), &args).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            format!("Downloaded {saved} (2 MB)\n")
        );
        assert_eq!(ran.status.code(), Some(0));
        assert_eq!(fs::read(folder.path().join(saved)).unwrap(), body());
    }
}

#[test]
fn a_file_with_another_hash_fails_and_leaves_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let url = format!("{}/thing.bin", serve().unwrap());
    let ran = download(folder.path(), &[&url, &"0".repeat(40)]).unwrap();
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(
        stderr.contains(
            "\nA downloaded file arrived damaged. Try again. \
             If it keeps happening, something on your network is changing downloads.\nDetails: "
        ),
        "{stderr}"
    );
    assert_eq!(ran.status.code(), Some(1));
    let left: Vec<_> = fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["data"]);
}
