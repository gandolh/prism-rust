//! The game's command line, from the version's own `arguments`, or from its `minecraftArguments` and
//! a list of ours for Java before 17w43a.

use std::fmt;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::mask::{Mask, TOKEN};
use super::{classpath, natives_dir};
use crate::build_info::BuildInfo;
use crate::error::{Error, ErrorKind};
use crate::meta::manifest::VersionType;
use crate::meta::rules::{Features, RuleContext};
use crate::meta::version::{Arg, Version};
use crate::paths::DataPaths;
use crate::platform::{Arch, Os};

const LAUNCHER_NAME: &str = "PrismRust";
/// Flags that only the official launcher has values for. Each has one after it.
const LEFT_OUT: [&str; 2] = ["--clientId", "--xuid"];
/// Java, or something else on the computer, reads these, and they change how the game starts. Prism
/// clears the same ones.
const CLEARED_VARIABLES: [&str; 8] = [
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JAVA_OPTIONS",
    "JAVA_HOME",
    "JRE_HOME",
    "CLASSPATH",
    "JAVA_ARGS",
    "CONFIGPATH",
];
/// What the arguments that join a server ask for, from 23w14a on.
const JOINS: &str = "is_quick_play_multiplayer";
const JOINED: &str = "quickPlayMultiplayer";
/// Windows takes 32,767, with the zero at the end.
const WINDOWS_LONGEST: usize = 32_000;
/// Over this length, a Java that can reads its own arguments from a file.
const WINDOWS_LONG: usize = 30_000;
/// The first Java that reads arguments from a file.
const READS_FILES: u32 = 9;

/// Who plays, in the words the game is started with.
pub struct Player {
    pub name: String,
    pub uuid: Uuid,
    /// Never logged: see [`LaunchCommand::redacted`].
    pub access_token: String,
    /// What versions before 1.7 take in place of the token.
    pub session: String,
    pub user_type: &'static str,
    pub mask: Mask,
}

/// A server the game joins as soon as it has started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinTarget {
    pub host: String,
    pub port: u16,
}

/// Everything a command line is made of.
pub struct Launch<'a> {
    pub version: &'a Version,
    pub rule_ctx: &'a RuleContext,
    pub paths: &'a DataPaths,
    /// Absolute, like every path here.
    pub game_dir: &'a Path,
    pub java: &'a Path,
    pub player: &'a Player,
    /// The size somebody chose, in MiB.
    pub memory_mb: Option<u32>,
    /// The size without one, in MiB, unless the version lists a default of its own.
    pub automatic_mb: u32,
    /// `InstallReport::classpath`, which ends with the client jar, as
    /// [`classpath::rename_game_jar`] left it.
    pub classpath: &'a [PathBuf],
    pub log_argument: Option<&'a str>,
    pub join: Option<&'a JoinTarget>,
}

/// A program to start and how. `args` holds the access token.
#[derive(Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub program: PathBuf,
    /// Each one is one argument, spaces included.
    pub args: Vec<String>,
    /// How many of `args`, from the first on, Java reads from a file, because Windows takes no longer
    /// command line. They are Java's own: the game's hold the access token, which no file may.
    pub args_in_file: usize,
    pub cwd: PathBuf,
    /// Variables of this program's environment that the new one doesn't get.
    pub env_remove: Vec<&'static str>,
    /// What nobody may read in the log or in the game's output.
    pub mask: Mask,
}

impl LaunchCommand {
    /// The program and its arguments without the player's sign-in: the only form that may be logged.
    pub fn redacted(&self) -> Vec<String> {
        let mut words = vec![self.program.display().to_string()];
        let mut is_token = false;
        for arg in &self.args {
            words.push(if is_token {
                TOKEN.to_owned()
            } else {
                self.mask.apply(arg)
            });
            is_token = arg == "--accessToken";
        }
        words
    }

    /// In the units Windows counts, with the quotes it needs around spaces.
    fn windows_length(&self) -> usize {
        let args = self.args.iter().map(|arg| {
            let quotes = if arg.contains([' ', '\t']) || arg.is_empty() {
                2
            } else {
                0
            };
            1 + quotes + arg.encode_utf16().count() + arg.matches('"').count()
        });
        let program = self.program.to_string_lossy();
        2 + program.encode_utf16().count() + args.sum::<usize>()
    }
}

impl fmt::Debug for LaunchCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchCommand")
            .field("command", &self.redacted())
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

/// The version's default for the player's own Java arguments, its Java arguments, the memory, the
/// logging config, the main class, the game's arguments. `-Xmx` wins over every other way to set the
/// heap, so a chosen size wins over the version's default and the rest of that stays.
/// Placeholders are filled inside each argument, so a value with spaces never becomes two.
pub fn build(launch: &Launch) -> Result<LaunchCommand, Error> {
    let version = launch.version;
    let values = placeholders(launch)?;
    let quick_play = quick_play(launch);
    let rule_ctx = quick_play.as_ref().unwrap_or(launch.rule_ctx);
    let filled = |list: &[Arg]| -> Vec<String> {
        let applying = list.iter().flat_map(|arg| arg.values(rule_ctx));
        applying.map(|template| fill(template, &values)).collect()
    };
    let (mut args, java, game) = match &version.arguments {
        Some(arguments) => (
            filled(&arguments.default_user_jvm),
            filled(&arguments.jvm),
            filled(&arguments.game),
        ),
        None => {
            let java = old_java_arguments(launch.rule_ctx).into_iter();
            // Split first: a value may have spaces.
            let game = version.minecraft_arguments.as_deref().unwrap_or_default();
            (
                Vec::new(),
                java.map(|template| fill(template, &values)).collect(),
                game.split_ascii_whitespace()
                    .map(|template| fill(template, &values))
                    .collect(),
            )
        }
    };

    let has_its_own_default = !args.is_empty();
    args.extend(java);
    match launch.memory_mb {
        None if has_its_own_default => {}
        chosen => {
            let size = chosen.unwrap_or(launch.automatic_mb);
            args.push(format!("-Xmx{size}M"));
        }
    }
    args.extend(launch.log_argument.map(str::to_owned));
    let javas_own = args.len();
    args.push(version.main_class.clone());
    let mut game = game.into_iter();
    while let Some(arg) = game.next() {
        if LEFT_OUT.contains(&arg.as_str()) {
            game.next();
        } else {
            args.push(arg);
        }
    }
    if let Some(JoinTarget { host, port }) = launch.join.filter(|_| quick_play.is_none()) {
        args.extend(["--server", host, "--port", &port.to_string()].map(str::to_owned));
    }

    let mut command = LaunchCommand {
        program: launch.java.to_owned(),
        args,
        args_in_file: 0,
        cwd: launch.game_dir.to_owned(),
        env_remove: CLEARED_VARIABLES.to_vec(),
        mask: launch.player.mask.clone(),
    };
    if launch.rule_ctx.platform.os == Os::Windows {
        let length = command.windows_length();
        let java = version.java_version.as_ref();
        let reads_files = java.is_some_and(|java| java.major_version >= READS_FILES)
            // Java reads it in the system's old code page, where `é` would be another letter.
            && command.args[..javas_own].iter().all(|arg| arg.is_ascii());
        if length > WINDOWS_LONG && reads_files {
            command.args_in_file = javas_own;
        } else if length > WINDOWS_LONGEST {
            return Err(Error::new(
                ErrorKind::Invalid,
                "This installation's command line is too long for Windows.",
            ));
        }
    }
    Ok(command)
}

/// The rules' answers for a game that joins a server, or `None` for a version without such arguments:
/// one before 23w14a takes `--server` and `--port`, which its file doesn't list.
fn quick_play(launch: &Launch) -> Option<RuleContext> {
    launch.join?;
    let arguments = launch.version.arguments.as_ref()?;
    // Nothing else asks for a feature.
    let joins = RuleContext {
        features: Features::from([(JOINS, true)]),
        ..launch.rule_ctx.clone()
    };
    let mut templates = arguments.game.iter().flat_map(|arg| arg.values(&joins));
    let knows_it = templates.any(|template| template.contains(JOINED));
    knows_it.then_some(joins)
}

/// For a version whose file has no Java arguments: the ones of 1.13, the first release that lists
/// any. Only its `-XstartOnFirstThread` for macOS is left out, which LWJGL 2 can't work with.
fn old_java_arguments(rule_ctx: &RuleContext) -> Vec<&'static str> {
    let mut args = Vec::new();
    if rule_ctx.platform.os == Os::Windows {
        args.push(
            "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump",
        );
        // Mojang's Java 8 for Windows came out before Windows 10 and doesn't know it.
        if rule_ctx.os_version.starts_with("10.") {
            args.extend(["-Dos.name=Windows 10", "-Dos.version=10.0"]);
        }
    }
    if rule_ctx.platform.arch == Arch::X86 {
        args.push("-Xss1M");
    }
    args.extend([
        "-Djava.library.path=${natives_directory}",
        "-Dminecraft.launcher.brand=${launcher_name}",
        "-Dminecraft.launcher.version=${launcher_version}",
        "-cp",
        "${classpath}",
    ]);
    args
}

type Values = Vec<(&'static str, String)>;

fn placeholders(launch: &Launch) -> Result<Values, Error> {
    let Launch {
        version, player, ..
    } = launch;
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let index = version.asset_index.as_ref();
    let os = launch.rule_ctx.platform.os;
    let separator = classpath::separator(os);
    let classpath = classpath::join(launch.classpath, os)?;
    Ok(vec![
        ("auth_player_name", player.name.clone()),
        ("auth_uuid", player.uuid.simple().to_string()),
        ("auth_access_token", player.access_token.clone()),
        ("auth_session", player.session.clone()),
        ("user_type", player.user_type.to_owned()),
        ("user_properties", "{}".to_owned()),
        // Dropped with their flags, so they never reach the game.
        ("clientid", String::new()),
        ("auth_xuid", String::new()),
        ("version_name", version.id.clone()),
        (
            "version_type",
            version
                .kind
                .as_ref()
                .map_or(String::new(), VersionType::to_string),
        ),
        ("game_directory", path(launch.game_dir)),
        ("assets_root", path(&launch.paths.assets())),
        (
            "assets_index_name",
            index.map_or(String::new(), |index| index.id.clone()),
        ),
        ("natives_directory", path(&natives_dir(launch.game_dir))),
        // Only a loader's file has these two.
        ("library_directory", path(&launch.paths.libraries())),
        ("classpath_separator", separator.to_owned()),
        ("launcher_name", LAUNCHER_NAME.to_owned()),
        ("launcher_version", BuildInfo::current().version.to_owned()),
        ("classpath", classpath),
        (
            JOINED,
            launch.join.map_or(String::new(), |server| {
                format!("{}:{}", server.host, server.port)
            }),
        ),
    ])
}

/// Fills each `${name}`. One nobody knows becomes nothing, with a warning in the log.
fn fill(template: &str, values: &Values) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        let name = &rest[start + 2..start + length];
        filled += &rest[..start];
        match values.iter().find(|(known, _)| *known == name) {
            Some((_, value)) => filled += value,
            None => tracing::warn!("nothing to fill {name:?} with in the argument {template:?}"),
        }
        rest = &rest[start + length + 1..];
    }
    filled + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_where_they_stand_and_unknown_ones_vanish() {
        let values = vec![("a", "one two".to_owned()), ("b", "${a}".to_owned())];
        assert_eq!(fill("-D${a}/x${a}", &values), "-Done two/xone two");
        assert_eq!(fill("[${of_tomorrow}]", &values), "[]");
        // A value that looks like a placeholder is a value.
        assert_eq!(fill("${b}", &values), "${a}");
        assert_eq!(fill("$a {b} ${a", &values), "$a {b} ${a");
    }
}
