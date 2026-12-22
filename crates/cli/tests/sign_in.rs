//! Runs the built `prism-rust-cli sign-in` against the fake services. Release builds don't know the
//! two flags this needs.
#![cfg(test)]
#![cfg(debug_assertions)]

use std::fs;
use std::path::Path;
use std::process::Command;

use prism_rust_core::auth::fake::{CLIENT_ID, Call, FakeServices, PLAYER_NAME, Trouble, USER_CODE};

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    /// The log file, with every level of every library.
    log: String,
}

/// The fake answers from a thread of its own, so waiting here for the program is fine.
fn sign_in(fake: &FakeServices, args: &[&str]) -> Ran {
    let folder = tempfile::tempdir().unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_prism-rust-cli"))
        .env("PRISM_RUST_LOG", "trace")
        .arg("-v")
        .arg("--data-dir")
        .arg(folder.path())
        .args(["sign-in", "--services", &fake.url()])
        .args(args)
        .output()
        .unwrap();
    Ran {
        code: ran.status.code(),
        stdout: String::from_utf8(ran.stdout).unwrap(),
        stderr: String::from_utf8(ran.stderr).unwrap(),
        log: logs(&folder.path().join("logs")),
    }
}

fn logs(folder: &Path) -> String {
    let files = fs::read_dir(folder).unwrap();
    files
        .map(|file| fs::read_to_string(file.unwrap().path()).unwrap())
        .collect()
}

impl Ran {
    fn assert_hides_secrets(&self, fake: &FakeServices) {
        assert!(self.log.contains("TRACE"), "{}", self.log);
        for secret in fake.secrets() {
            for shown in [&self.stdout, &self.stderr, &self.log] {
                let found = shown.to_lowercase().contains(&secret.to_lowercase());
                assert!(!found, "{secret} is in:\n{shown}");
            }
        }
    }
}

/// The fake's own code asks for 5 seconds between tries, which here would be real ones.
fn plan_no_waits(fake: &FakeServices) {
    let times = Trouble::CodeTimes {
        expires_in: 900,
        interval: 0,
    };
    fake.plan(Call::DeviceCode, times);
}

#[tokio::test]
async fn signing_in_prints_the_code_and_the_name_and_no_token() {
    for (login_api, pair) in [("launcher", "launcher"), ("xbox", "wiki")] {
        let fake = FakeServices::start().await;
        plan_no_waits(&fake);
        fake.plan(Call::Token, Trouble::OAuth("authorization_pending"));
        let ran = sign_in(&fake, &["--client-id", CLIENT_ID, "--login-api", login_api]);
        let refresh_token = |it: &&String| it.starts_with("fake-refresh-");
        let secrets = fake.secrets();
        let length = secrets.iter().find(refresh_token).unwrap().len();
        let page = "https://www.microsoft.com/link";
        assert_eq!(
            ran.stdout,
            format!(
                "To sign in, open {page} and enter the code {USER_CODE}.\n\
                 Signed in as {PLAYER_NAME}. Owns Minecraft: yes. \
                 Refresh token: {length} characters.\n"
            ),
            "{}",
            ran.stderr
        );
        assert_eq!(ran.code, Some(0));
        ran.assert_hides_secrets(&fake);
        let login = format!("fake-minecraft-{pair}-");
        assert!(secrets.iter().any(|it| it.starts_with(&login)), "{pair}");
    }
}

#[tokio::test]
async fn an_unknown_client_id_is_refused_without_repeating_it() {
    let fake = FakeServices::start().await;
    fake.plan(Call::DeviceCode, Trouble::OAuth("unauthorized_client"));
    let ran = sign_in(&fake, &["--client-id", CLIENT_ID]);
    let said = "Sign-in isn't available in this build.\nDetails: ";
    let (_, details) = ran.stderr.split_once(said).unwrap();
    let details = details.lines().next().unwrap();
    assert!(details.contains("unauthorized_client. AADSTS"), "{details}");
    assert_eq!((ran.code, ran.stdout.as_str()), (Some(1), ""));
    ran.assert_hides_secrets(&fake);
}

#[tokio::test]
async fn a_build_without_a_client_id_says_so() {
    // A developer may build with a real one.
    if option_env!("PRISM_RUST_MSA_CLIENT_ID").is_some_and(|id| !id.is_empty()) {
        return;
    }
    let fake = FakeServices::start().await;
    let ran = sign_in(&fake, &[]);
    let said = "Sign-in isn't available in this build.\n";
    assert!(ran.stderr.contains(said), "{}", ran.stderr);
    assert_eq!((ran.code, ran.stdout.as_str()), (Some(1), ""));
    assert_eq!(fake.asked(), []);
}
