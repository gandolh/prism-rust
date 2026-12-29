use uuid::Uuid;

use super::*;
use crate::auth::Secret;

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../tests/fixtures/crash/", $name))
    };
}

const VANILLA: &str = fixture!("crash-vanilla.txt");
const SUSPECTED: &str = fixture!("crash-suspected-mod.txt");
const LOADING: &str = fixture!("crash-loading-issue.txt");
const DRIVER: &str = fixture!("hs_err_driver.log");
const WITH_TOKEN: &str = fixture!("hs_err_token.log");
const NO_MEMORY: &str = fixture!("hs_err_no_memory.log");
const HEAP_REFUSED: &str = fixture!("output-heap-refused.log");
const OUT_OF_MEMORY: &str = fixture!("output-out-of-memory.log");

const REPORT: &str = "crash-reports/crash-2026-12-27_20.15.04-client.txt";
const JAVA_REPORT: &str = "hs_err_pid4321.log";
const OUTPUT: &str = "logs/launcher-output.log";
const COPY: &str = "logs/launcher-crash.log";
const FAILED: GameExit = GameExit::Code(1);
/// Both are made up. The report above has them.
const TOKEN: &str = "made-up.access-token.not-a-real-one.0123456789";
const PROFILE: Uuid = Uuid::from_u128(0xfa4e57e5_e000_4000_8000_00c0ffee0013);

/// A game folder after an exit, with times set by hand.
struct Folder {
    dir: tempfile::TempDir,
    started_at: SystemTime,
}

impl Folder {
    /// The files were written a minute after the start.
    fn with(files: &[(&str, &str)]) -> Self {
        let folder = Self {
            dir: tempfile::tempdir().unwrap(),
            started_at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        };
        for (name, text) in files {
            folder.write(name, text, 60);
        }
        folder
    }

    /// `seconds` after the start, or before it.
    fn write(&self, name: &str, text: impl AsRef<[u8]>, seconds: i64) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let gap = Duration::from_secs(seconds.unsigned_abs());
        let written = if seconds < 0 {
            self.started_at - gap
        } else {
            self.started_at + gap
        };
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(written).unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn verdict(&self, exit: GameExit) -> Verdict {
        self.masked(exit, &Mask::default())
    }

    fn masked(&self, exit: GameExit, mask: &Mask) -> Verdict {
        let output = self.path(OUTPUT);
        diagnose(self.dir.path(), self.started_at, exit, output, mask)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn reason(&self, exit: GameExit) -> Reason {
        self.verdict(exit).reason
    }
}

fn reason(files: &[(&str, &str)], exit: GameExit) -> Reason {
    Folder::with(files).reason(exit)
}

fn suspects(mods: &[&str]) -> Reason {
    Reason::ModCrashed {
        mods: mods.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn a_game_that_closes_by_itself_is_no_crash() {
    let folder = Folder::with(&[(OUTPUT, OUT_OF_MEMORY), ("mods/lamps.jar", "")]);
    folder.write(REPORT, VANILLA, -3);
    let verdict = folder.verdict(GameExit::Code(0));
    assert_eq!(verdict.reason, Reason::Normal);
    assert_eq!(
        (verdict.crash_file, verdict.exit),
        (None, GameExit::Code(0))
    );
    assert_eq!(verdict.output_file, folder.path(OUTPUT));
}

#[test]
fn a_new_report_is_a_crash_whatever_the_exit_code() {
    let folder = Folder::with(&[(REPORT, VANILLA)]);
    let verdict = folder.verdict(GameExit::Code(0));
    assert_eq!(verdict.reason, Reason::GameCrashed { has_mods: false });
    assert_eq!(verdict.crash_file, Some(folder.path(REPORT)));
}

#[test]
fn a_heap_that_is_full_is_out_of_memory_wherever_it_is_said() {
    let in_report = VANILLA.replace("NullPointerException", "OutOfMemoryError");
    let in_java_report = format!("{DRIVER}\njava.lang.OutOfMemoryError thrown\n");
    for files in [
        [(OUTPUT, OUT_OF_MEMORY)],
        [(REPORT, &in_report)],
        [(JAVA_REPORT, &in_java_report)],
        [(JAVA_REPORT, NO_MEMORY)],
    ] {
        assert_eq!(reason(&files, FAILED), Reason::OutOfMemory, "{files:?}");
    }
    // Before every other rule: it is the cause of what the others would say.
    let suspected = SUSPECTED.replace("IllegalStateException", "OutOfMemoryError");
    let all = [
        (REPORT, &*suspected),
        (JAVA_REPORT, DRIVER),
        (OUTPUT, HEAP_REFUSED),
    ];
    assert_eq!(reason(&all, KILLED), Reason::OutOfMemory);
}

#[test]
fn a_heap_java_cant_have_is_too_large() {
    let invalid = "Invalid maximum heap size: -Xmx99999999M\n";
    assert_eq!(
        reason(&[(OUTPUT, HEAP_REFUSED)], FAILED),
        Reason::MemoryTooLarge
    );
    assert_eq!(reason(&[(OUTPUT, invalid)], FAILED), Reason::MemoryTooLarge);
}

#[test]
fn a_kill_is_the_systems() {
    assert_eq!(reason(&[], KILLED), Reason::StoppedBySystem);
    // A player who asked for the end sends 15, and a program that ends itself can say 137.
    let crashed = Reason::GameCrashed { has_mods: false };
    assert_eq!(reason(&[], GameExit::Signal(15)), crashed);
    assert_eq!(reason(&[], GameExit::Code(137)), crashed);
    let files = [(REPORT, SUSPECTED), (JAVA_REPORT, DRIVER)];
    assert_eq!(reason(&files, KILLED), Reason::StoppedBySystem);
}

#[test]
fn javas_own_report_says_whether_a_driver_did_it() {
    let folder = Folder::with(&[(JAVA_REPORT, DRIVER), (REPORT, SUSPECTED)]);
    let verdict = folder.verdict(GameExit::Signal(6));
    let graphics_driver = true;
    assert_eq!(verdict.reason, Reason::JavaCrashed { graphics_driver });
    assert_eq!(verdict.crash_file, Some(folder.path(JAVA_REPORT)));

    let frame = "C  [nvoglv64.dll+0x9d1f2c]";
    for (other, graphics_driver) in [
        ("C  [atio6axx.dll+0x1b2c3d]", true),
        ("C  [amdxc64.dll+0x1]", true),
        ("C  [ig9icd64.dll+0x7f3a]", true),
        ("C  [libnvidia-glcore.so.550.54+0x1]", true),
        ("C  [radeonsi_dri.so+0x5e2]", true),
        ("V  [jvm.dll+0x3c1f]", false),
        ("C  [libglfw.so+0x1c2]", false),
        (
            "J 812 c2 net.irisshaders.iris.Iris.run()V (5 bytes) @ 0x7f [0x7e+0x1]",
            false,
        ),
    ] {
        let text = DRIVER.replace(frame, other);
        let expected = Reason::JavaCrashed { graphics_driver };
        assert_eq!(reason(&[(JAVA_REPORT, &text)], FAILED), expected, "{other}");
    }
}

#[test]
fn the_mods_a_report_suspects_are_named() {
    let two = suspects(&["Lamps & Lights", "Wires"]);
    assert_eq!(reason(&[(REPORT, SUSPECTED)], FAILED), two);
    let on_windows = SUSPECTED.replace('\n', "\r\n");
    assert_eq!(reason(&[(REPORT, &on_windows)], FAILED), two);
    assert_eq!(reason(&[(REPORT, LOADING)], FAILED), suspects(&["lamps"]));
    let older = LOADING.replace("Mod loading issue for: lamps", "MOD lamps");
    assert_eq!(reason(&[(REPORT, &older)], FAILED), suspects(&["lamps"]));

    let one_line = VANILLA.replace("\n-- System", "Suspected Mod: Lamps (lamps)\n\n-- System");
    assert_eq!(reason(&[(REPORT, &one_line)], FAILED), suspects(&["Lamps"]));
}

/// Forge writes the line into every report.
#[test]
fn nobody_suspected_is_no_mods_name() {
    let none = VANILLA.replace("\n-- System", "Suspected Mods: NONE\n\n-- System");
    let folder = Folder::with(&[(REPORT, &none)]);
    let has_mods = |has_mods| Reason::GameCrashed { has_mods };
    assert_eq!(folder.reason(FAILED), has_mods(false));
    folder.write("mods/lamps.jar.disabled", "", 0);
    folder.write("mods/readme.txt", "", 0);
    assert_eq!(folder.reason(FAILED), has_mods(false));
    folder.write("mods/Wires.JAR", "", 0);
    assert_eq!(folder.reason(FAILED), has_mods(true));
}

#[test]
fn only_files_of_this_start_count_and_the_newest_is_opened() {
    let folder = Folder::with(&[(OUTPUT, "")]);
    folder.write("crash-reports/crash-old.txt", SUSPECTED, -3);
    folder.write("hs_err_pid1.log", DRIVER, -3600);
    let verdict = folder.verdict(FAILED);
    assert_eq!(verdict.reason, Reason::GameCrashed { has_mods: false });
    assert_eq!(verdict.crash_file, None);

    // A file's time can lag two seconds behind.
    folder.write("crash-reports/crash-lagging.txt", SUSPECTED, -2);
    let lagging = folder.path("crash-reports/crash-lagging.txt");
    assert_eq!(folder.verdict(FAILED).crash_file, Some(lagging));
    folder.write("crash-reports/crash-a-later.txt", VANILLA, 9);
    folder.write("crash-reports/notes.txt", SUSPECTED, 10);
    let verdict = folder.verdict(FAILED);
    let newest = folder.path("crash-reports/crash-a-later.txt");
    assert_eq!(verdict.crash_file, Some(newest));
    assert_eq!(verdict.reason, Reason::GameCrashed { has_mods: false });
}

#[test]
fn a_long_output_is_read_from_its_end() {
    let filler = "a line of a long evening\n".repeat(100_000);
    assert!(filler.len() as u64 > MOST_READ);
    let early = format!("{OUT_OF_MEMORY}{filler}");
    let late = format!("{filler}{OUT_OF_MEMORY}");
    let crashed = Reason::GameCrashed { has_mods: false };
    assert_eq!(reason(&[(OUTPUT, &early)], FAILED), crashed);
    assert_eq!(reason(&[(OUTPUT, &late)], FAILED), Reason::OutOfMemory);
}

fn signed_in() -> Mask {
    Mask::new(PROFILE, Some(&Secret::new(TOKEN)))
}

/// Java cuts the second of its two lines after 2,000 characters, which can be inside the token.
#[test]
fn javas_report_with_the_token_is_opened_as_a_copy_without_it() {
    let folder = Folder::with(&[(OUTPUT, ""), (JAVA_REPORT, WITH_TOKEN)]);
    folder.write(COPY, "of an earlier crash", -60);
    let verdict = folder.masked(GameExit::Signal(6), &signed_in());
    assert_eq!(verdict.crash_file, Some(folder.path(COPY)));
    let graphics_driver = false;
    assert_eq!(verdict.reason, Reason::JavaCrashed { graphics_driver });

    let copy = folder.read(COPY);
    let changed: Vec<_> = copy
        .split('\n')
        .zip(WITH_TOKEN.split('\n'))
        .filter(|(line, before)| line != before)
        .map(|(line, _)| line)
        .collect();
    assert_eq!(
        changed,
        [
            "Command Line: -Xmx2048m net.minecraft.client.main.Main --username Player \
             --uuid <PROFILE ID> --accessToken <ACCESS TOKEN> --userType msa",
            "java_command: net.minecraft.client.main.Main --username Player \
             --uuid <PROFILE ID> --accessToken <ACCESS TOKEN>",
        ]
    );
    assert_eq!(copy.split('\n').count(), WITH_TOKEN.split('\n').count());
    assert_eq!(folder.read(JAVA_REPORT), WITH_TOKEN);
}

/// The reason comes from the end of a file, and the copy has all of it.
#[test]
fn the_games_report_with_the_token_is_opened_as_a_copy_too() {
    let folder = Folder::with(&[(OUTPUT, "")]);
    let filler = "a line of a long report\n".repeat(100_000);
    assert!(filler.len() as u64 > MOST_READ);
    let mut report = format!("--accessToken {TOKEN}\r\n{filler}{VANILLA}").into_bytes();
    report.extend(b"\xff\n");
    folder.write(REPORT, &report, 60);
    let verdict = folder.masked(FAILED, &signed_in());
    assert_eq!(verdict.reason, Reason::GameCrashed { has_mods: false });
    assert_eq!(verdict.crash_file, Some(folder.path(COPY)));
    let wanted = format!("--accessToken <ACCESS TOKEN>\r\n{filler}{VANILLA}\u{fffd}\n");
    assert!(folder.read(COPY) == wanted);
    assert!(fs::read(folder.path(REPORT)).unwrap() == report);
}

#[test]
fn a_profile_id_alone_is_hidden_and_a_report_without_one_is_opened_itself() {
    let folder = Folder::with(&[(OUTPUT, ""), (REPORT, VANILLA)]);
    let verdict = folder.masked(FAILED, &signed_in());
    assert_eq!(verdict.crash_file, Some(folder.path(REPORT)));
    assert!(!folder.path(COPY).exists());

    let offline_mode = Mask::new(PROFILE, None);
    folder.write(REPORT, format!("{VANILLA}{PROFILE}\n"), 60);
    let verdict = folder.masked(FAILED, &offline_mode);
    assert_eq!(verdict.crash_file, Some(folder.path(COPY)));
    assert_eq!(folder.read(COPY), format!("{VANILLA}<PROFILE ID>\n"));
}

#[test]
fn a_token_that_cant_be_hidden_is_not_opened() {
    let folder = Folder::with(&[(OUTPUT, ""), (JAVA_REPORT, WITH_TOKEN)]);
    // A folder stands where the copy goes.
    fs::create_dir(folder.path(COPY)).unwrap();
    let verdict = folder.masked(FAILED, &signed_in());
    assert_eq!(verdict.crash_file, None);
    assert_eq!(verdict.output_file, folder.path(OUTPUT));
    let graphics_driver = false;
    assert_eq!(verdict.reason, Reason::JavaCrashed { graphics_driver });
}
