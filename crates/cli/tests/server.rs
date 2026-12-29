//! Runs the built `prism-rust-cli server` as far as it goes without a real server: none of this
//! asks Mojang's servers for anything.
#![cfg(test)]

use std::fs;
use std::path::Path;
use std::process::Command;

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(folder: &Path, args: &[&str]) -> Ran {
    let output = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .arg("--data-dir")
        .arg(folder)
        .arg("server")
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\r', "");
    Ran {
        code: output.status.code(),
        stdout: text(&output.stdout),
        stderr: text(&output.stderr),
    }
}

#[test]
fn a_server_is_listed_set_up_and_deleted_and_doesnt_start_without_its_eula() {
    let folder = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| run(folder.path(), args);
    assert_eq!(run(&["list"]).stdout, "No servers yet.\n");
    let own = folder.path().join("servers/1a2b3c4d");
    fs::create_dir_all(&own).unwrap();
    let game = "[[components]]\nuid = \"net.minecraft\"\nversion = \"1.21.1\"\n";
    fs::write(
        own.join("server.toml"),
        format!("name = \"Friends\"\n{game}"),
    )
    .unwrap();
    fs::write(
        own.join("server.properties"),
        "white-list=true\nmotd=Hi\npvp=true\n",
    )
    .unwrap();
    let listed = "1a2b3c4d  Friends: Minecraft 1.21.1, port 25565, 2048 MB\n";
    assert_eq!(run(&["list"]).stdout, listed);

    let refused = run(&["start", "1a2b3c4d"]);
    assert_eq!(refused.code, Some(1));
    let words = "Accept Mojang's EULA to start this server.\n";
    assert!(refused.stderr.contains(words), "{}", refused.stderr);
    assert!(
        !folder.path().join("meta").exists(),
        "nothing was asked for"
    );
    assert!(!own.join("eula.txt").exists());

    let off = run(&[
        "properties",
        "1a2b3c4d",
        "online-mode=false",
        "motd=a=b",
        "server-port=25570",
    ]);
    assert_eq!((off.code, off.stdout.as_str()), (Some(0), "Saved.\n"));
    let warning = "Anyone who can reach this computer can join under any name, including yours as \
                   an operator. Only use this to test.\n";
    assert_eq!(off.stderr, warning);
    let shown = "motd=a=b\nserver-port=25570\nonline-mode=false\npvp=true\n";
    assert_eq!(run(&["properties", "1a2b3c4d"]).stdout, shown);
    assert!(run(&["list"]).stdout.contains("port 25570"));
    let on = run(&["properties", "1a2b3c4d", "online-mode=true"]);
    assert_eq!((on.code, on.stderr.as_str()), (Some(0), ""));
    assert_eq!(run(&["properties", "1a2b3c4d", "motd"]).code, Some(2));

    let accepted = run(&["accept-eula", "1a2b3c4d"]);
    assert_eq!(accepted.code, Some(0));
    let link = "Mojang's EULA: https://aka.ms/MinecraftEULA\n";
    assert!(accepted.stdout.starts_with(link), "{}", accepted.stdout);
    assert_eq!(
        fs::read_to_string(own.join("eula.txt")).unwrap(),
        "eula=true\n"
    );

    assert_eq!(run(&["delete", "1a2b3c4d"]).stdout, "Deleted 1a2b3c4d.\n");
    assert!(!own.exists());
    let gone = run(&["start", "1a2b3c4d"]);
    let words = "There is no server with the id 1a2b3c4d.\n";
    assert!(gone.stderr.contains(words), "{}", gone.stderr);
}
