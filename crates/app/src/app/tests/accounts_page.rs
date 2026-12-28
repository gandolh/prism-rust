//! The Accounts screen in the window, with nobody at Microsoft's end.

use prism_rust_core::auth::chain::Step;
use prism_rust_core::auth::secret_store::StoreErrorKind;
use prism_rust_core::auth::{Kind, XboxRefusal};
use prism_rust_core::task::spawn_job;
use serde_json::json;

use super::*;

/// A player's build, with two installations, on the Accounts screen.
fn opened(width: u32, height: u32, prepare: impl FnOnce(&Desk)) -> Desk {
    let policy = OfflinePolicy::NeedsOwnedAccount;
    let mut desk = Desk::with(Memory::new(width, height), policy);
    desk.serve_versions();
    write_installations(&desk.app.paths, &TWO);
    prepare(&desk);
    desk.open();
    desk.click("Accounts");
    desk
}

fn two_players() -> Desk {
    opened(1280, 720, Desk::save_two_players)
}

impl Desk {
    fn hear(&mut self, news: News) {
        self.flow.say(news);
        self.catch_up();
    }

    /// The last control on the page must be in the window, whole.
    fn assert_in_sight(&self, label: &str) {
        let control = self.last_control(label);
        let (corner, size) = (control.absolute_position(), control.size());
        let window = self.screen.size.get();
        assert!(corner.x >= 220.0 && corner.y >= 0.0, "{label}");
        assert!(corner.x + size.width <= window.width as f32, "{label}");
        assert!(corner.y + size.height <= window.height as f32, "{label}");
    }

    fn click_last(&mut self, label: &str) {
        let control = self.last_control(label);
        self.click_on(&control);
        self.catch_up();
    }
}

#[test]
fn a_player_signs_in_through_a_code() {
    sign_in(1280, 720, "");
}

#[test]
fn a_player_signs_in_in_the_smallest_window() {
    sign_in(960, 600, "-small");
}

fn sign_in(width: u32, height: u32, suffix: &str) {
    let mut desk = opened(width, height, |_| ());
    let picture = |desk: &Desk, name: &str| {
        desk.screen.picture(&format!("{name}{suffix}"));
    };
    picture(&desk, "accounts-empty");
    assert!(!desk.has("Add offline profile"));
    desk.do_click("Add Microsoft account");
    picture(&desk, "sign-in-browser");
    assert_eq!(*desk.flow.asked.borrow(), [Some(Way::Browser)]);
    assert!(desk.has("Sign in with Microsoft in your browser."));
    desk.assert_in_sight("Cancel");

    desk.do_click("Use a code instead");
    picture(&desk, "sign-in-code-asked");
    assert_eq!(desk.flow.asked.borrow().last(), Some(&Some(Way::Code)));
    desk.hear(News::Code {
        code: Secret::new("ABCD1234"),
        page: "https://www.microsoft.com/link".to_owned(),
    });
    picture(&desk, "sign-in-code");
    // The code can be selected and copied.
    desk.click("Code");
    let code = desk.control("Code");
    assert_eq!(code.accessible_value().unwrap(), "ABCD1234");
    // Read here, not by the app, which would open the browser.
    desk.click("Open the page");
    let asked = desk.messages.try_recv().unwrap();
    desk.app.receive(asked);
    let asked = desk.messages.try_recv().unwrap();
    assert!(matches!(asked, Message::OpenLink(page) if page == "https://www.microsoft.com/link"));

    for (step, words, name) in [
        (Step::Xbox, "Checking your Xbox profile", "xbox"),
        (Step::Ownership, "Checking you own Minecraft", "ownership"),
        (Step::PlayerName, "Getting your player name", "name"),
    ] {
        desk.hear(News::Step(step));
        picture(&desk, &format!("sign-in-{name}"));
        assert!(desk.has(words) && !desk.has("Code") && !desk.has("Use a code instead"));
    }
    desk.hear(News::Ended(Ok(signed_in("Birch_Wood", CLIENT))));
    desk.finish_the_change();
    picture(&desk, "accounts-owner");
    assert!(!desk.has("Cancel"));
    assert_eq!(desk.listed(), [("Birch_Wood".into(), true)]);
    assert!(desk.has("Birch_Wood, Microsoft") && desk.has("Owns Minecraft"));

    // Now that somebody owns the game, a player's build has offline profiles too.
    desk.do_click("Add offline profile");
    picture(&desk, "offline-form-player");
    desk.press(Key::Escape);
    desk.catch_up();
    assert!(!desk.has("Name"));
    desk.do_click("Remove");
    picture(&desk, "remove-question");
    assert!(desk.has("Remove Birch_Wood from Prism Rust? You can add it again later."));
    desk.click_last("Remove");
    desk.finish_the_change();
    assert_eq!(desk.listed(), []);
    assert!(!desk.has("Add offline profile"), "with the last owner gone");
}

#[test]
fn a_sign_in_is_cancelled_by_the_button_and_by_the_keyboard() {
    let mut desk = opened(1280, 720, |_| ());
    // Cancel has the keyboard, and Escape is Cancel.
    for key in [None, Some(Key::Return), Some(Key::Escape)] {
        desk.do_click("Add Microsoft account");
        match key {
            None => desk.do_click("Cancel"),
            Some(key) => {
                desk.press(key);
                desk.catch_up();
            }
        }
        assert_eq!(desk.flow.asked.borrow().last(), Some(&None), "{key:?}");
        assert!(!desk.has("Cancel") && desk.has("Sign-in was cancelled."));
    }
    desk.screen.picture("sign-in-cancelled");
    desk.hear(News::Ended(Ok(signed_in("Birch_Wood", CLIENT))));
    assert_eq!(desk.listed(), [], "it came too late");
}

#[test]
fn without_a_listener_the_code_comes_by_itself() {
    end_in_the_code(|flow| flow.refuse(Kind::NoListener, ""));
}

#[test]
fn without_a_browser_the_code_comes_by_itself() {
    end_in_the_code(|flow| flow.say(News::NoBrowser));
}

fn end_in_the_code(fail: impl FnOnce(&StubFlow)) {
    let mut desk = opened(1280, 720, |_| ());
    desk.do_click("Add Microsoft account");
    fail(&desk.flow);
    desk.catch_up();
    let asked = [Some(Way::Browser), Some(Way::Code)];
    assert_eq!(*desk.flow.asked.borrow(), asked);
    assert_eq!(desk.accounts(|view| view.get_problem()), "");
    assert!(desk.has("Asking Microsoft for a code."));
}

#[test]
fn every_failure_of_a_sign_in_has_its_words() {
    let xbox = |refusal, code| Kind::Xbox { refusal, code };
    let mut desk = opened(1280, 720, |_| ());
    for (kind, words) in [
        (Kind::NotAvailable, "Sign-in isn't available in this build."),
        (
            Kind::AppNotRegistered,
            "Sign-in isn't available in this build.",
        ),
        (
            Kind::AppNotApproved,
            "Mojang hasn't approved this build of Prism Rust for sign-in yet.\n\
             Use a build that can sign in.",
        ),
        (Kind::Cancelled, "Sign-in was cancelled."),
        (Kind::Declined, "Sign-in was declined."),
        (Kind::CodeExpired, "The code expired.\nStart again."),
        (
            Kind::Protocol,
            "Microsoft's sign-in answered in a way Prism Rust doesn't understand.\n\
             Start again. If it keeps happening, copy the details when you report it.",
        ),
        (
            xbox(XboxRefusal::Banned, 2148916227),
            "This account is banned from Xbox, so it can't sign in.",
        ),
        (
            xbox(XboxRefusal::ParentalControls, 2148916229),
            "A parent's settings block online play for this account.\n\
             Ask a parent to allow it in Microsoft Family.",
        ),
        (
            xbox(XboxRefusal::NoXboxProfile, 2148916233),
            "This account has no Xbox profile yet.\nSign in once at xbox.com, then try again.",
        ),
        (
            xbox(XboxRefusal::TermsNotAccepted, 2148916234),
            "This account hasn't accepted Xbox's terms.\nAccept them at xbox.com, then try again.",
        ),
        (
            xbox(XboxRefusal::CountryNotSupported, 2148916235),
            "Xbox Live isn't offered in this account's country.",
        ),
        (
            xbox(XboxRefusal::ProofOfAge, 2148916236),
            "This account needs age verification.\nFollow the steps Microsoft shows at xbox.com.",
        ),
        (
            xbox(XboxRefusal::ProofOfAgeOrPlaytime, 2148916237),
            "This account needs age verification.\nFollow the steps Microsoft shows at xbox.com.",
        ),
        (
            xbox(XboxRefusal::ChildWithoutFamily, 2148916238),
            "This child account isn't in a Microsoft family.\n\
             An adult adds it in Microsoft Family, then try again.",
        ),
        (
            xbox(XboxRefusal::InvalidRequest, 2148916262),
            "Xbox refused the sign-in (code 2148916262).\nTry again later.",
        ),
        (
            xbox(XboxRefusal::Other, 2148916999),
            "Xbox refused the sign-in (code 2148916999).\nTry again later.",
        ),
        (
            Kind::NotOwned,
            "This Microsoft account doesn't own Minecraft: Java Edition.\n\
             Sign in with the account that bought it.",
        ),
        (
            Kind::NoProfileName,
            "This account has no Minecraft player name yet.\n\
             Pick one at minecraft.net, then add the account again.",
        ),
        (
            Kind::RateLimited,
            "Microsoft is getting too many sign-in requests.\nWait a minute and try again.",
        ),
        (
            Kind::ServiceDown,
            "Microsoft's sign-in service isn't answering.\nTry again later.",
        ),
        (
            Kind::SignInAgain,
            "Your sign-in has expired.\nSign in again.",
        ),
        (
            Kind::Offline,
            "Prism Rust can't reach the internet. Check your connection, then try again.",
        ),
    ] {
        desk.do_click("Add Microsoft account");
        let details = match kind {
            Kind::Xbox { code, .. } => format!("refused (Xbox error {code})"),
            _ => "why".to_owned(),
        };
        desk.flow.refuse(kind, &details);
        desk.catch_up();
        assert_eq!(desk.accounts(|view| view.get_problem()), words, "{kind:?}");
        assert_eq!(desk.accounts(|view| view.get_details()), details);
        assert!(!desk.has("Cancel"), "{kind:?}: the dialog is gone");
    }
}

#[test]
fn a_failed_sign_in_is_shown_with_its_details() {
    fail_a_sign_in(1280, 720, "");
}

#[test]
fn a_failed_sign_in_fits_the_smallest_window() {
    fail_a_sign_in(960, 600, "-small");
}

fn fail_a_sign_in(width: u32, height: u32, suffix: &str) {
    let mut desk = opened(width, height, Desk::save_two_players);
    desk.do_click("Add Microsoft account");
    let refusal = XboxRefusal::ChildWithoutFamily;
    let code = 2148916238;
    desk.flow.refuse(
        Kind::Xbox { refusal, code },
        "sign-in failed\n\
         the XSTS token: refused, ChildWithoutFamily (Xbox error 2148916238)\n\n\
         Log: logs/prism-rust.2026-12-28.log",
    );
    desk.catch_up();
    desk.screen.picture(&format!("sign-in-failed{suffix}"));
    desk.click("Details");
    desk.screen
        .picture(&format!("sign-in-failed-details{suffix}"));
    desk.assert_in_sight("Details");
    // The first account is still in sight under it.
    let row = desk.control("Birch_Wood");
    assert!(row.absolute_position().y + row.size().height <= height as f32);

    // The next try takes it away.
    desk.do_click("Add Microsoft account");
    assert_eq!(desk.accounts(|view| view.get_problem()), "");
}

#[test]
fn another_account_is_used_from_then_on() {
    let mut desk = two_players();
    desk.screen.picture("accounts-two");
    assert_eq!(
        desk.listed(),
        [("Birch_Wood".into(), true), ("Old_Oak".into(), false)]
    );
    assert!(desk.has("Sign in again") && desk.has("Birch_Wood, Microsoft"));
    desk.click("Use");
    desk.finish_the_change();
    assert_eq!(
        desk.listed(),
        [("Birch_Wood".into(), false), ("Old_Oak".into(), true)]
    );
    assert!(desk.has("Old_Oak, Microsoft"));

    // The sign-in is another build's, so core refuses the start, in its own words.
    desk.click("Play");
    desk.click_play();
    desk.receive_until(|event| matches!(event, Event::Failed(_)));
    desk.screen.picture("play-refused");
    assert_eq!(
        desk.view(|view| view.get_problem()),
        "Your sign-in for Old_Oak has expired. Sign in again in Accounts."
    );
    let text = std::fs::read_to_string(desk.app.paths.root.join("accounts.toml")).unwrap();
    let active = text
        .lines()
        .find(|line| line.starts_with("active"))
        .unwrap();
    let old_oak = desk.app.known_accounts().unwrap().active().unwrap();
    assert_eq!(old_oak.name, "Old_Oak");
    assert!(active.contains(&old_oak.id), "{active}");

    // Signing in again mends it, and the Play screen no longer says otherwise.
    desk.click("Accounts");
    desk.do_click("Add Microsoft account");
    desk.hear(News::Ended(Ok(signed_in("Old_Oak", CLIENT))));
    desk.finish_the_change();
    assert_eq!(
        desk.listed(),
        [("Birch_Wood".into(), false), ("Old_Oak".into(), true)]
    );
    assert!(!desk.has("Sign in again"));
    assert_eq!(desk.view(|view| view.get_problem()), "");
}

/// Microsoft says at the start that the saved sign-in is no good any more.
#[test]
fn a_start_that_ends_a_sign_in_shows_it_in_the_list() {
    let mut desk = two_players();
    assert_eq!(
        desk.accounts(|view| view.get_rows())
            .row_data(0)
            .unwrap()
            .state,
        "Owns Minecraft"
    );
    let expired = ResponseTemplate::new(400).set_body_json(json!({
        "error": "invalid_grant", "error_description": "AADSTS70000: expired",
    }));
    let token = path("/login.microsoftonline.com/consumers/oauth2/v2.0/token");
    let token = Mock::given(token).respond_with(expired);
    desk.runtime.block_on(token.mount(&desk.server));
    desk.click("Play");
    desk.click_play();
    desk.receive_until(|event| matches!(event, Event::Failed(_)));
    let row = desk.accounts(|view| view.get_rows()).row_data(0).unwrap();
    assert_eq!((&*row.state, row.needs_care), ("Sign in again", true));
}

/// An offline profile that was made while an owner was in the list.
#[test]
fn a_players_build_keeps_an_offline_profile_locked_without_an_owner() {
    let mut desk = opened(1280, 720, |desk| {
        let text = "format_version = 1\nactive = \"0000000b\"\n\n[[accounts]]\nid = \"0000000b\"\n\
                    kind = \"offline\"\nname = \"Alex_01\"\n\
                    uuid = \"00000000-0000-3000-8000-00000000000b\"\n";
        std::fs::write(desk.app.paths.root.join("accounts.toml"), text).unwrap();
    });
    assert!(desk.has("Alex_01, Offline") && !desk.has("Add offline profile"));
    desk.click("Play");
    desk.click_play();
    desk.receive_until(|event| matches!(event, Event::Failed(_)));
    assert_eq!(
        desk.view(|view| view.get_problem()),
        "Offline profiles need a Microsoft account that owns Minecraft."
    );
}

#[test]
fn without_a_password_store_the_player_is_told_and_can_still_go_on() {
    go_without_a_password_store(1280, 720, "");
}

#[test]
fn the_password_stores_words_fit_the_smallest_window() {
    go_without_a_password_store(960, 600, "-small");
}

fn go_without_a_password_store(width: u32, height: u32, suffix: &str) {
    let mut desk = opened(width, height, |desk| {
        desk.save_two_players();
        *desk.passwords.broken.lock().unwrap() = Some(StoreErrorKind::Missing);
    });
    desk.screen.picture(&format!("accounts-no-keyring{suffix}"));
    assert!(desk.has(
        "This computer has no password store, so Prism Rust can't remember your sign-in. \
         You'll sign in again next time you open it."
    ));
    desk.do_click("Remove");
    desk.click_last("Remove");
    desk.finish_the_change();
    desk.screen
        .picture(&format!("accounts-sign-in-left{suffix}"));
    assert_eq!(desk.listed(), [("Old_Oak".into(), true)]);
    let left = "The account is removed, but its saved sign-in couldn't be deleted: no password \
                store answers on this computer now. If yours comes back, delete the PrismRust \
                entries in it.";
    assert!(desk.has(left));
    assert_eq!(desk.accounts(|view| view.get_problem()), "");
}

#[test]
fn an_account_whose_sign_in_cant_be_deleted_stays_and_says_why() {
    let mut desk = two_players();
    *desk.passwords.stuck.lock().unwrap() = true;
    desk.do_click("Remove");
    desk.click_last("Remove");
    desk.finish_the_change();
    desk.screen.picture("remove-refused");
    assert_eq!(
        desk.accounts(|view| view.get_problem()),
        "Couldn't delete your sign-in from the system's password store. Unlock it, then try again."
    );
    assert!(
        desk.accounts(|view| view.get_details())
            .contains("it is locked")
    );
    assert_eq!(desk.listed().len(), 2);
}

#[test]
fn accounts_that_cant_be_read_are_read_by_a_retry() {
    let mut desk = opened(1280, 720, |desk| {
        // A folder in the file's place.
        std::fs::create_dir(desk.app.paths.root.join("accounts.toml")).unwrap();
    });
    desk.screen.picture("accounts-unread");
    assert_ne!(desk.accounts(|view| view.get_problem()), "");
    assert_ne!(desk.view(|view| view.get_problem()), "", "Play says so too");
    assert!(!desk.accounts(|view| view.get_can_change()));

    std::fs::remove_dir(desk.app.paths.root.join("accounts.toml")).unwrap();
    desk.do_click("Retry");
    desk.wait_until(|app| app.accounts.borrow().can_change());
    assert!(desk.has("No accounts yet."));
    assert_eq!(desk.view(|view| view.get_problem()), "");
}

/// What a job warns of is over the picture, with what the job is doing, and stays when it fails.
#[test]
fn a_starts_warnings_are_shown_on_the_play_screen() {
    warn_and_fail(1280, 720, "");
}

#[test]
fn a_starts_warnings_fit_the_smallest_window() {
    warn_and_fail(960, 600, "-small");
}

fn warn_and_fail(width: u32, height: u32, suffix: &str) {
    let mut desk = opened(width, height, Desk::save_two_players);
    desk.click("Play");
    desk.app.screen.borrow_mut().handle(Event::Play);
    let (go_on, waits) = tokio::sync::oneshot::channel::<()>();
    let warnings = [
        "Couldn't save the list of accounts, so a change to yours may be lost when Prism Rust \
         closes. Check that the disk has space and that Prism Rust may write to its data folder.",
        "Couldn't reach Microsoft, so the game starts in offline mode. Singleplayer works; \
         online servers will refuse you.",
    ];
    let job = spawn_job(desk.runtime.handle(), move |ctx| async move {
        for warning in warnings {
            ctx.warn(warning);
        }
        let _ = waits.await;
        Err(Error::new(ErrorKind::Offline, "the client jar"))
    });
    let logs = desk.app.paths.logs();
    desk.runtime
        .spawn(watch_game(job, logs, desk.app.messages.clone()));
    desk.wait_until(|app| app.screen.borrow().warnings().len() == 2);
    desk.screen.picture(&format!("play-warnings{suffix}"));
    assert!(warnings.iter().all(|warning| desk.has(warning)));
    assert!(desk.has("Cancel") && desk.has("Getting ready"));

    go_on.send(()).unwrap();
    desk.receive_until(|event| matches!(event, Event::Failed(_)));
    desk.screen
        .picture(&format!("play-warnings-failed{suffix}"));
    assert!(warnings.iter().all(|warning| desk.has(warning)));

    desk.do_click("Details");
    desk.screen
        .picture(&format!("play-warnings-details{suffix}"));
    // At its tallest too, the failure's panel ends above them and the version.
    let details = desk.app.window.borrow().as_ref().map(|window| {
        ElementHandle::find_by_element_type_name(window, "TextEdit")
            .next()
            .unwrap()
    });
    let details = details.unwrap();
    let panel_ends = details.absolute_position().y + details.size().height + 20.0;
    let version = desk.control("Minecraft 1.20.1").absolute_position().y;
    assert!(panel_ends <= version && version < desk.control(warnings[0]).absolute_position().y);
}

#[test]
fn nothing_plays_while_an_account_goes() {
    let mut desk = two_players();
    desk.do_click("Remove");
    desk.click_on(&desk.last_control("Remove"));
    // The click alone. What the worker says of it comes later.
    assert!(matches!(desk.receive(), Message::Accounts(_)));
    assert!(!desk.view(|view| view.get_can_play()));
    desk.app.receive(Message::Play(Event::Play));
    assert!(!desk.view(|view| view.get_working()));
    desk.finish_the_change();
    assert!(desk.view(|view| view.get_can_play()));
}

/// Nothing may be added to a list a game is starting from.
#[test]
fn a_start_ends_a_sign_in_that_waits() {
    let mut desk = two_players();
    desk.do_click("Add Microsoft account");
    desk.click_on(&desk.control_of("Play", AccessibleRole::Tab));
    desk.click_play();
    desk.receive_until(|event| *event == Event::Play);
    assert_eq!(*desk.flow.asked.borrow(), [Some(Way::Browser), None]);
    assert!(!desk.accounts(|view| view.get_signing_in() || view.get_can_change()));
    desk.receive_until(|event| matches!(event, Event::Failed(_)));
    assert!(desk.accounts(|view| view.get_can_change()));
}
