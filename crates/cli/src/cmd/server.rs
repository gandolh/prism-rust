use std::io::{BufRead as _, Write};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use prism_rust_core::build_info::{BuildInfo, user_agent};
use prism_rust_core::endpoints::Endpoints;
use prism_rust_core::error::ErrorKind;
use prism_rust_core::installation::{Installation, InstallationStore};
use prism_rust_core::launch::args::JoinTarget;
use prism_rust_core::launch::{LaunchProfile, PlayRequest, play};
use prism_rust_core::loader::LoaderKind;
use prism_rust_core::lock::DataLock;
use prism_rust_core::modplatform::modrinth::{Choices, Modrinth, PackPlan};
use prism_rust_core::net::client::{Client, ClientOptions};
use prism_rust_core::server::mods::{Notes, ServerMod, Source, read_pack};
use prism_rust_core::server::players::{Order, carry_out};
use prism_rust_core::server::profiles::Profiles;
use prism_rust_core::server::properties::ONLINE_MODE;
use prism_rust_core::server::{
    self, DEFAULT_PORT, EndReason, Ended, Entry, LoadCrash, Made, NewServer, RunningServer,
    ServerStore, StartMode, State, lan,
};
use prism_rust_core::settings::Settings;
use prism_rust_core::task::{JobEvent, JobHandle, Stage};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, interval_at, sleep_until};

use super::loaders::{one_of, recommended};
use super::modpack::Answers;
use super::{Context, Told, launch};
use crate::messages;

const PVP: &str = "pvp";

/// Make a server on this computer, set it up and run it
#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Print each server's id, name, version, mod loader, port and memory
    List,
    /// Download a server and let it write its settings. It doesn't start yet
    Create {
        #[arg(long, value_name = "TITLE")]
        name: String,
        /// A version id, as `versions` lists it
        #[arg(long, value_name = "VERSION")]
        version: String,
        /// A mod loader to put on it
        #[arg(long, value_parser = one_of(&LoaderKind::ALL))]
        loader: Option<LoaderKind>,
        /// One that `loaders` lists, in place of the recommended one
        #[arg(long, value_name = "VERSION", requires = "loader")]
        loader_version: Option<String>,
        #[command(flatten)]
        basics: Basics,
        /// Take a snapshot too
        #[arg(long)]
        snapshots: bool,
    },
    /// Make a server that an installation can join, with those of its mods that may run on one
    FromInstallation {
        /// The installation's id, as `installation list` prints it. It stays as it is
        installation: String,
        /// In place of the installation's
        #[arg(long, value_name = "TITLE")]
        name: Option<String>,
        #[command(flatten)]
        basics: Basics,
    },
    /// Make a server of the files that a modpack in an .mrpack file has for one
    FromPack {
        file: PathBuf,
        /// In place of the modpack's
        #[arg(long, value_name = "TITLE")]
        name: Option<String>,
        #[command(flatten)]
        basics: Basics,
        #[command(flatten)]
        answers: Answers,
    },
    /// Print a server's mods, or switch one while the server is stopped
    Mods {
        id: String,
        #[command(subcommand)]
        action: ModsAction,
    },
    /// Say that you accept Mojang's EULA for a server
    AcceptEula { id: String },
    /// Print a server's settings, or change them while it is stopped
    Properties {
        id: String,
        /// Such as `difficulty=hard "motd=Friends only"`
        #[arg(value_name = "KEY=VALUE", value_parser = pair)]
        changes: Vec<(String, String)>,
    },
    /// Say who can join a stopped server, who may use its commands and who is banned. A running one
    /// takes these from its console
    Players {
        id: String,
        #[command(subcommand)]
        action: PlayersAction,
    },
    /// Print the addresses at which friends on your network find this computer
    Lan,
    /// Delete a server with its world
    Delete { id: String },
    /// Run a server here. What you type goes to its console, and Ctrl-C stops it
    Start {
        id: String,
        /// Type this into the console once players can join. Can be given again
        #[arg(long, value_name = "COMMAND")]
        send: Vec<String>,
        /// Then start this installation, which joins the server. When the game closes, so does the
        /// server
        #[arg(long, value_name = "INSTALLATION", requires = "offline")]
        join: Option<String>,
        /// Join without an account, under this name
        #[arg(long, value_name = "NAME", requires = "join")]
        offline: Option<String>,
        /// Stop the server this many seconds after players can join, and read nothing you type. With
        /// --join, close the game this many seconds after its start
        #[arg(long, value_name = "SECONDS")]
        stop_after: Option<u64>,
        /// Run a server whose EULA nobody accepted, up to where it says so
        #[arg(long, hide = true, conflicts_with_all = ["send", "stop_after", "join"])]
        until_eula: bool,
    },
}

/// What every new server can be told.
#[derive(clap::Args)]
struct Basics {
    /// The memory the server gets, in MiB, in place of 2048, or of 4096 with a mod loader
    #[arg(long, value_name = "MIB", value_parser = clap::value_parser!(u32).range(1..))]
    memory: Option<u32>,
    /// Where players connect
    #[arg(long, default_value_t = DEFAULT_PORT, value_parser = clap::value_parser!(u16).range(1..))]
    port: u16,
    /// Make this player an operator at the first start
    #[arg(long, value_name = "NAME")]
    op: Option<String>,
}

#[derive(clap::Subcommand)]
enum ModsAction {
    /// Print each mod's name, version, whether it fits the loader and may run on a server, on or off,
    /// and its file
    List,
    /// Switch a mod off
    Disable {
        /// The mod's file, as `list` prints it
        file: String,
    },
    /// Switch a mod on
    Enable {
        /// The mod's file, as `list` prints it
        file: String,
    },
}

#[derive(clap::Subcommand)]
enum PlayersAction {
    /// Print the whitelist, the operators and the banned players
    List,
    WhitelistAdd {
        name: String,
    },
    WhitelistRemove {
        name: String,
    },
    /// Make a player an operator, who may use every command
    Op {
        name: String,
    },
    Deop {
        name: String,
    },
    Ban {
        name: String,
        /// What the player reads
        #[arg(default_value = "")]
        reason: String,
    },
    Pardon {
        name: String,
    },
}

pub async fn run(args: Args, context: &Context) -> anyhow::Result<()> {
    act(args.action, client, context).await
}

async fn act(
    action: Action,
    client: impl Fn() -> anyhow::Result<Client>,
    context: &Context,
) -> anyhow::Result<()> {
    let store = ServerStore::new(&context.paths);
    match action {
        Action::List => {
            let entries = store.list().await?;
            if entries.is_empty() {
                println!("No servers yet.");
            }
            for entry in &entries {
                println!("{}", line(entry));
            }
        }
        Action::Create {
            name,
            version,
            loader,
            loader_version,
            basics,
            snapshots,
        } => {
            let _lock = DataLock::acquire(&context.paths)?;
            let loader = match (loader, loader_version) {
                (None, _) => None,
                (Some(kind), Some(own)) => Some((kind, own)),
                (Some(kind), None) => Some((kind, recommended(kind, &version, context).await?)),
            };
            let new = basics.server(name, version, loader);
            let (paths, client) = (&context.paths, client()?);
            let handle = Handle::current();
            let mut job = server::create(new, snapshots, &store, paths, &client, &handle);
            follow(&mut job).await;
            let made = job.wait().await?;
            eprintln!("{}", messages::eula_next(&made.id));
            println!("{}", line(&Entry::Ready(made)));
        }
        Action::FromInstallation {
            installation,
            name,
            basics,
        } => {
            let _lock = DataLock::acquire(&context.paths)?;
            let installations = InstallationStore::new(&context.paths);
            let from = installations.get(&installation).await?;
            let name = name.unwrap_or_else(|| from.name.clone());
            let loader = from.loader().map(|(kind, own)| (kind, own.to_owned()));
            let new = basics.server(name, from.minecraft().to_owned(), loader);
            let client = client()?;
            let source = Source::Installation {
                game_folder: installations.game_folder(&from.id),
                modrinth: Arc::new(Modrinth::new(client.clone(), &context.paths)),
            };
            create_from(new, source, &store, &client, context).await?;
        }
        Action::FromPack {
            file,
            name,
            basics,
            answers,
        } => {
            let _lock = DataLock::acquire(&context.paths)?;
            let client = client()?;
            let pack = read_pack(file, &client, &context.paths).await?;
            for file in &pack.plan.optional {
                println!("Optional: {}, {} bytes", file.path, file.size);
            }
            let mut hosts = pack.plan.foreign_hosts(&answers.optional);
            hosts.retain(|host| !answers.allow_host.contains(host));
            if !hosts.is_empty() {
                eprintln!("{}", PackPlan::hosts_question(&hosts));
                eprintln!("Nothing was installed. --allow-host <host> is a yes to one.");
                return Err(Told.into());
            }
            let choices = Choices {
                optional: answers.optional,
                hosts: answers.allow_host,
            };
            let name = name.unwrap_or_else(|| pack.plan.name.clone());
            // The modpack says which version and which loader.
            let new = basics.server(name, String::new(), None);
            create_from(new, Source::Pack(pack, choices), &store, &client, context).await?;
        }
        Action::Mods { id, action } => match action {
            ModsAction::List => {
                let modrinth = Modrinth::new(client()?, &context.paths);
                let listed = match store.mods(&id, Some(&modrinth)).await {
                    Err(err) if is_network(err.kind()) => {
                        eprintln!("{}", messages::by_the_mods_alone(&err));
                        store.mods(&id, None).await?
                    }
                    listed => listed?,
                };
                if listed.is_empty() {
                    println!("No mods yet.");
                }
                for one in &listed {
                    println!("{}", mod_line(one));
                }
            }
            ModsAction::Disable { file } => {
                let _lock = DataLock::acquire(&context.paths)?;
                println!("Off: {}", store.switch_mod(&id, &file, false).await?);
            }
            ModsAction::Enable { file } => {
                let _lock = DataLock::acquire(&context.paths)?;
                println!("On: {}", store.switch_mod(&id, &file, true).await?);
            }
        },
        Action::AcceptEula { id } => {
            let _lock = DataLock::acquire(&context.paths)?;
            println!("{}", messages::eula_link());
            server::accept_eula(&store, &id).await?;
            println!("You accepted it for the server {id}.");
        }
        Action::Properties { id, changes } if changes.is_empty() => {
            let properties = store.properties(&id).await?;
            let pvp = properties.get(PVP).map(|value| (PVP, value));
            for (key, value) in properties.settings().into_iter().chain(pvp) {
                println!("{key}={value}");
            }
        }
        Action::Properties { id, changes } => {
            let _lock = DataLock::acquire(&context.paths)?;
            change(&id, changes, &store, context).await?;
            println!("Saved.");
        }
        Action::Players { id, action } => {
            let order = match action {
                PlayersAction::List => {
                    let lists = store.players(&id).await?;
                    print!("{}", messages::players(&lists));
                    return Ok(());
                }
                PlayersAction::WhitelistAdd { name } => Order::AddToWhitelist(name),
                PlayersAction::WhitelistRemove { name } => Order::RemoveFromWhitelist(name),
                PlayersAction::Op { name } => Order::MakeOperator(name),
                PlayersAction::Deop { name } => Order::RemoveOperator(name),
                PlayersAction::Ban { name, reason } => Order::Ban { name, reason },
                PlayersAction::Pardon { name } => Order::Pardon(name),
            };
            let _lock = DataLock::acquire(&context.paths)?;
            let profiles = Profiles::new(&context.paths);
            let response = carry_out(&id, order, &store, &profiles, &client()?).await?;
            println!("{}", messages::player_changed(&response));
        }
        Action::Lan => {
            let addresses = tokio::task::spawn_blocking(lan::addresses).await??;
            if addresses.is_empty() {
                println!("{}", messages::NO_HOME_NETWORK);
            }
            for address in addresses {
                println!("{address}");
            }
        }
        Action::Delete { id } => {
            let _lock = DataLock::acquire(&context.paths)?;
            store.delete(&id).await?;
            println!("Deleted {id}.");
        }
        Action::Start {
            id,
            send,
            join,
            offline,
            stop_after,
            until_eula,
        } => {
            // A wrong id costs no start of the server.
            let installations = InstallationStore::new(&context.paths);
            let join = match join.zip(offline) {
                Some((id, name)) => Some(Join {
                    installation: installations.get(&id).await?,
                    name,
                }),
                None => None,
            };
            let plan = Plan {
                send,
                stop_after: stop_after.map(Duration::from_secs),
                until_eula,
                join,
                sent: Notify::new(),
            };
            return start(&id, &plan, &store, &client()?, context).await;
        }
    }
    Ok(())
}

impl Basics {
    fn server(
        self,
        name: String,
        minecraft: String,
        loader: Option<(LoaderKind, String)>,
    ) -> NewServer {
        NewServer {
            name,
            minecraft,
            loader,
            memory_mb: self.memory,
            port: self.port,
            operator: self.op,
        }
    }
}

async fn create_from(
    new: NewServer,
    source: Source,
    store: &ServerStore,
    client: &Client,
    context: &Context,
) -> anyhow::Result<()> {
    let handle = Handle::current();
    let mut job = server::create_from(new, source, store, &context.paths, client, &handle);
    follow(&mut job).await;
    let Made { server, notes } = job.wait().await?;
    for one in &notes.left_out {
        println!("Left out: {}. {}", one.file, one.why.text());
    }
    for file in &notes.unsure {
        println!("{}", Notes::unsure_text(file));
    }
    eprintln!("{}", messages::eula_next(&server.id));
    println!("{}", line(&Entry::Ready(server)));
    Ok(())
}

/// Whether an error says that somebody couldn't be asked.
fn is_network(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Offline | ErrorKind::ServerDown | ErrorKind::ClockWrong
    )
}

fn mod_line(one: &ServerMod) -> String {
    let state = if one.info.enabled { "on" } else { "off" };
    let columns = [
        &one.info.name,
        one.info.version_text(),
        &one.info.fit_text(),
        one.side.text(),
        state,
        &one.info.file_name,
    ];
    let said = columns.into_iter().filter(|text| !text.is_empty());
    said.collect::<Vec<_>>().join("  ")
}

fn client() -> anyhow::Result<Client> {
    let client = Client::new(
        Endpoints::live()?,
        &user_agent(BuildInfo::current().ua_contact),
        ClientOptions::default(),
    );
    Ok(client?)
}

fn pair(text: &str) -> Result<(String, String), String> {
    let (key, value) = text.split_once('=').ok_or("give it as KEY=VALUE")?;
    Ok((key.to_owned(), value.to_owned()))
}

fn line(entry: &Entry) -> String {
    match entry {
        Entry::Ready(server) => {
            let loader = match server.loader() {
                Some((kind, version)) => format!(", {} {version}", kind.name()),
                None => String::new(),
            };
            format!(
                "{}  {}: Minecraft {}{loader}, port {}, {} MB",
                server.id,
                server.name,
                server.minecraft(),
                server.port,
                server.memory()
            )
        }
        Entry::Unusable { id, why } => format!("{id}  {}", why.sentence()),
    }
}

async fn change(
    id: &str,
    changes: Vec<(String, String)>,
    store: &ServerStore,
    context: &Context,
) -> anyhow::Result<()> {
    let is_open =
        |(key, value): &(String, String)| key == ONLINE_MODE && value.eq_ignore_ascii_case("false");
    let opens = changes.iter().any(is_open);
    let (pvp, others): (Vec<_>, Vec<_>) = changes.into_iter().partition(|(key, _)| key == PVP);
    store.change_properties(id, others).await?;
    if opens {
        eprintln!("{}", messages::ONLINE_MODE_OFF);
    }
    // Not one of the settings above: since 1.21.9 only a running server takes it.
    for (_, value) in pvp {
        let is_on = value.parse().context("pvp is true or false")?;
        server::set_pvp(id, is_on, store, &context.paths, &client()?).await?;
    }
    Ok(())
}

async fn start(
    id: &str,
    plan: &Plan,
    store: &ServerStore,
    client: &Client,
    context: &Context,
) -> anyhow::Result<()> {
    // Until the server has ended: it uses the files another copy could change.
    let _lock = DataLock::acquire(&context.paths)?;
    let mut asked = Asked::listen().context("Ctrl-C can't be listened to")?;
    let mode = if plan.until_eula {
        StartMode::UntilEula
    } else {
        StartMode::Play
    };
    let handle = Handle::current();
    let mut job = server::start(id, mode, store, &context.paths, client, &handle);
    let is_cancelled = tokio::select! {
        () = follow(&mut job) => false,
        () = asked.wait() => {
            job.cancel.cancel();
            true
        }
    };
    let server = job.wait().await?;
    if is_cancelled {
        // Too late: it runs already.
        server.stop();
    }
    let typed = (plan.stop_after.is_none() && !plan.until_eula).then(typed_lines);
    let mut out = std::io::stdout();
    let (ended, played) = tokio::join!(
        drive(&server, plan, typed, asked.wait(), &mut out),
        join_once_sent(&server, plan, store, client, context),
    );
    println!("{}", messages::server_ended(&ended));
    if let Some(said) = about_mods(&ended) {
        println!("{said}");
    }
    played?;
    let wanted = if plan.until_eula {
        EndReason::NeedsEula
    } else {
        EndReason::Stopped
    };
    if ended.reason == wanted {
        Ok(())
    } else {
        Err(Told.into())
    }
}

/// Which mod stopped the server. When the log doesn't say, its last lines follow the words that
/// point to them.
fn about_mods(ended: &Ended) -> Option<String> {
    let crash = ended.crash.as_ref()?;
    let mut said = crash.sentence();
    if *crash == LoadCrash::Unnamed {
        for line in &ended.last_lines {
            said.push('\n');
            said.push_str(line);
        }
    }
    Some(said)
}

/// What to do with a server that runs, besides what is typed.
#[derive(Default)]
struct Plan {
    send: Vec<String>,
    stop_after: Option<Duration>,
    until_eula: bool,
    join: Option<Join>,
    /// Players can join, and `send` is typed.
    sent: Notify,
}

struct Join {
    installation: Installation,
    name: String,
}

/// Plays on the server as soon as its first commands are typed. The game and the server end
/// together, whichever is the first to.
async fn join_once_sent(
    server: &RunningServer,
    plan: &Plan,
    store: &ServerStore,
    client: &Client,
    context: &Context,
) -> anyhow::Result<()> {
    let Some(join) = &plan.join else {
        return Ok(());
    };
    tokio::select! {
        () = plan.sent.notified() => {}
        _ = server.wait() => return Ok(()),
    }
    let played = play_on(server, join, plan.stop_after, store, client, context).await;
    server.stop();
    played
}

async fn play_on(
    server: &RunningServer,
    join: &Join,
    stop_after: Option<Duration>,
    store: &ServerStore,
    client: &Client,
    context: &Context,
) -> anyhow::Result<()> {
    let settings = Settings::load(&context.paths)?.settings;
    let installations = InstallationStore::new(&context.paths);
    let installation = join.installation.clone();
    let version = installation.minecraft().to_owned();
    let profile = LaunchProfile::Offline {
        name: join.name.clone(),
    };
    let mut request =
        PlayRequest::from_installation(installation, &installations, &settings, profile);
    request.join = Some(JoinTarget {
        host: "localhost".to_owned(),
        port: store.get(server.id()).await?.port,
    });
    let mut job = play(request, &context.paths, client, &Handle::current());
    let cancel = job.cancel.clone();
    tokio::select! {
        () = launch::follow(&mut job) => {}
        _ = server.wait() => cancel.cancel(),
    }
    let game = job.wait().await?;
    println!("Minecraft {version} started (pid {}).", game.pid);
    let stop_after = stop_after.map(|after| after.as_secs());
    tokio::select! {
        closed = launch::until_closed(&game, stop_after) => closed,
        _ = server.wait() => launch::stop(&game).await,
    }
}

/// Prints the server's console and types into it until it has ended. The end of `typed`, or `asked`,
/// stops it. `sent` is told once players can join and `send` is typed.
async fn drive(
    server: &RunningServer,
    plan: &Plan,
    mut typed: Option<mpsc::UnboundedReceiver<String>>,
    asked: impl Future<Output = ()>,
    out: &mut impl Write,
) -> Ended {
    let mut asked = pin!(asked);
    let (mut was_asked, mut was_ready) = (false, false);
    let mut stop_at = None;
    let mut state = server.state();
    let mut shown = 0;
    loop {
        // Before the lines: all of them are there when the server has ended.
        let now = state.borrow_and_update().clone();
        shown = print_new(server, shown, out);
        match now {
            State::Stopped(ended) => return ended,
            State::Running if !was_ready => {
                was_ready = true;
                plan.send.iter().for_each(|line| tell(server, line));
                plan.sent.notify_one();
                let own_end = plan.stop_after.filter(|_| plan.join.is_none());
                stop_at = own_end.map(|after| Instant::now() + after);
                if plan.until_eula {
                    // It should have ended before this.
                    server.stop();
                }
            }
            _ => {}
        }
        let time_is_up = async {
            match stop_at {
                Some(end) => sleep_until(end).await,
                None => std::future::pending().await,
            }
        };
        let next_line = async {
            match &mut typed {
                Some(typed) => typed.recv().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = server.console().more_than(shown) => {}
            _ = state.changed() => {}
            line = next_line => match line {
                Some(line) => tell(server, &line),
                None => {
                    typed = None;
                    // With a game on it, that one's end stops it.
                    if plan.join.is_none() {
                        server.stop();
                    }
                }
            },
            () = &mut asked, if !was_asked => {
                was_asked = true;
                server.stop();
            }
            () = time_is_up => {
                stop_at = None;
                server.stop();
            }
        }
    }
}

/// Returns how many lines have been shown by now. A terminal that is gone doesn't end the server.
fn print_new(server: &RunningServer, shown: u64, out: &mut impl Write) -> u64 {
    let (lines, count) = server.console().since(shown);
    let missed = count - shown - lines.len() as u64;
    if missed > 0 {
        let _ = writeln!(out, "({missed} lines left out; logs/latest.log has them)");
    }
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
    let _ = out.flush();
    count
}

fn tell(server: &RunningServer, line: &str) {
    if line.trim().is_empty() {
        return;
    }
    if let Err(err) = server.send(line) {
        eprintln!("{}", err.sentence());
    }
}

/// From a thread of its own. Tokio's stdin would keep the program from ending until one more line is
/// typed.
fn typed_lines() -> mpsc::UnboundedReceiver<String> {
    let (lines, typed) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().split(b'\n') {
            let Ok(line) = line else { return };
            let line = String::from_utf8_lossy(&line);
            if lines.send(line.trim_end_matches('\r').to_owned()).is_err() {
                return;
            }
        }
    });
    typed
}

/// The ways to end this program that leave it a moment: Ctrl-C, a closed terminal, and on Linux and
/// macOS a plain `kill`.
struct Asked {
    #[cfg(unix)]
    signals: [tokio::signal::unix::Signal; 3],
    #[cfg(windows)]
    keys: tokio::signal::windows::CtrlC,
    #[cfg(windows)]
    closing: tokio::signal::windows::CtrlClose,
}

impl Asked {
    /// From here on they don't end the program.
    #[cfg(unix)]
    fn listen() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            signals: [
                signal(SignalKind::interrupt())?,
                signal(SignalKind::hangup())?,
                signal(SignalKind::terminate())?,
            ],
        })
    }

    #[cfg(windows)]
    fn listen() -> std::io::Result<Self> {
        Ok(Self {
            keys: tokio::signal::windows::ctrl_c()?,
            closing: tokio::signal::windows::ctrl_close()?,
        })
    }

    async fn wait(&mut self) {
        #[cfg(unix)]
        {
            let [interrupt, hangup, terminate] = &mut self.signals;
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = hangup.recv() => {}
                _ = terminate.recv() => {}
            }
        }
        #[cfg(windows)]
        tokio::select! {
            _ = self.keys.recv() => {}
            _ = self.closing.recv() => {}
        }
    }
}

/// Prints each stage as it starts, how far a download is once a second, and the job's events, until
/// the job ends.
async fn follow<T>(job: &mut JobHandle<T>) {
    let second = Duration::from_secs(1);
    let mut seconds = interval_at(Instant::now() + second, second);
    let mut shown = None;
    loop {
        let progress = *job.progress.borrow_and_update();
        if shown != Some(progress.stage) {
            shown = Some(progress.stage);
            eprintln!("{}", stage_words(progress.stage));
        }
        tokio::select! {
            event = job.events.recv() => match event {
                Some(JobEvent::Warning(text) | JobEvent::Log(text)) => eprintln!("{text}"),
                Some(JobEvent::Finished | JobEvent::Failed { .. }) | None => return,
            },
            Ok(()) = job.progress.changed() => {}
            _ = seconds.tick() => {
                if progress.bytes_done > 0 {
                    let megabytes = |bytes| (bytes + 500_000) / 1_000_000;
                    let (done, total) = (progress.bytes_done, progress.bytes_total);
                    let words = stage_words(progress.stage);
                    eprintln!("{words}: {} / {} MB", megabytes(done), megabytes(total));
                }
            }
        }
    }
}

fn stage_words(stage: Stage) -> String {
    match stage {
        Stage::Preparing => "Getting ready".to_owned(),
        Stage::Verifying => "Checking files".to_owned(),
        Stage::Downloading | Stage::DownloadingGame => "Downloading the server".to_owned(),
        Stage::DownloadingJava => "Downloading Java".to_owned(),
        Stage::InstallingLoader(name) => format!("Installing {name}"),
        Stage::PreparingLoader(name) => format!("Preparing {name}"),
        Stage::Starting => "Starting the server".to_owned(),
    }
}

#[cfg(test)]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod join_tests;

/// A script stands in for the server.
#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::future::pending;
    use std::path::PathBuf;

    use prism_rust_core::paths::DataPaths;
    use prism_rust_core::server::{Server, ServerCommand};

    use super::*;

    /// Prints what it reads.
    const TALKING: &str = r#"
        echo 'Starting minecraft server version 1.21.1'
        echo 'Done (0.5s)! For help, type "help"'
        while read -r line; do
            echo "> $line"
            [ "$line" = stop ] && exit 0
        done
        exit 7"#;
    const START: &str =
        "Starting minecraft server version 1.21.1\nDone (0.5s)! For help, type \"help\"\n";

    async fn stub(script: &str) -> (tempfile::TempDir, RunningServer) {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::new(&DataPaths::current(Some(dir.path().to_owned())).unwrap());
        let new = Server::new(NewServer {
            name: "Stub".to_owned(),
            minecraft: "1.21.1".to_owned(),
            loader: None,
            memory_mb: None,
            port: DEFAULT_PORT,
            operator: None,
        });
        let made = store.create(new.unwrap(), |_, _| async { Ok(()) }).await;
        let made = made.unwrap();
        let command = ServerCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".to_owned(), script.to_owned()],
            cwd: store.folder(&made.id),
        };
        let server = server::spawn(&command, &made, &store).unwrap();
        (dir, server)
    }

    fn text(out: Vec<u8>) -> String {
        String::from_utf8(out).unwrap()
    }

    /// Of a server that checks no accounts, so that nobody is asked about a name.
    #[tokio::test]
    async fn players_are_changed_in_the_files_of_a_stopped_server() {
        #[derive(clap::Parser)]
        struct Line {
            #[command(subcommand)]
            action: Action,
        }
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().to_owned())).unwrap();
        paths.ensure().unwrap();
        let store = ServerStore::new(&paths);
        let new = Server::new(NewServer {
            name: "Stub".to_owned(),
            minecraft: "1.21.1".to_owned(),
            loader: None,
            memory_mb: None,
            port: DEFAULT_PORT,
            operator: None,
        });
        let made = store.create(new.unwrap(), |_, _| async { Ok(()) }).await;
        let id = made.unwrap().id;
        let properties = "white-list=true\nonline-mode=false\n";
        std::fs::write(store.folder(&id).join("server.properties"), properties).unwrap();
        let context = Context { paths };
        let nowhere = || {
            let endpoints = Endpoints::mock("http://127.0.0.1:9")?;
            let options = ClientOptions::default();
            Ok(Client::new(endpoints, &user_agent(None), options)?)
        };
        for words in [
            &["whitelist-add", "Steve"][..],
            &["whitelist-add", "Alex"],
            &["whitelist-remove", "alex"],
            &["op", "Alex"],
            &["op", "Steve"],
            &["deop", "Steve"],
            &["ban", "Birch_Wood", "Broke the bridge"],
            &["ban", "Old_Oak"],
            &["pardon", "Old_Oak"],
            &["list"],
        ] {
            let start = ["server", "players", &id];
            let words = start.iter().chain(words);
            let line = <Line as clap::Parser>::try_parse_from(words).unwrap();
            act(line.action, nowhere, &context).await.unwrap();
        }
        let lists = store.players(&id).await.unwrap();
        assert_eq!(
            messages::players(&lists),
            "Only listed players can join: yes\nWhitelist: Steve\nOperators: Alex\n\
             Banned: Birch_Wood (Broke the bridge)\n"
        );
    }

    #[test]
    fn the_end_names_the_mod_or_shows_the_last_lines() {
        let ended = |crash| Ended {
            reason: EndReason::Unexpected,
            exit: prism_rust_core::launch::process::GameExit::Code(1),
            crash_report: None,
            last_lines: vec!["one".to_owned(), "two".to_owned()],
            crash,
        };
        let cause = server::CrashCause {
            mod_name: "Shiny Things".to_owned(),
            file: "shiny-1.0.jar".to_owned(),
            pattern: server::Pattern::WrongSide,
        };
        let named = about_mods(&ended(Some(LoadCrash::Named(cause)))).unwrap();
        assert_eq!(
            named,
            "Shiny Things (shiny-1.0.jar) is made for the game window, not for a server."
        );
        let unnamed = about_mods(&ended(Some(LoadCrash::Unnamed))).unwrap();
        assert!(
            unnamed.ends_with("Its last lines are below.\none\ntwo"),
            "{unnamed}"
        );
        assert_eq!(about_mods(&ended(None)), None);
    }

    #[test]
    fn a_mod_is_printed_with_where_it_runs() {
        use prism_rust_core::mods::{Fit, ModInfo};
        use prism_rust_core::server::mods::ServerSide;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("zoom.jar.disabled");
        std::fs::write(&file, "no jar").unwrap();
        let one = ServerMod {
            info: ModInfo {
                name: "Zoom".to_owned(),
                version: Some("1.2".to_owned()),
                fit: Fit::Yes,
                ..ModInfo::read(&file, &["fabric"]).unwrap()
            },
            side: ServerSide::No,
        };
        let expected = "Zoom  1.2  Fits  Only for the game window  off  zoom.jar.disabled";
        assert_eq!(mod_line(&one), expected);
    }

    #[tokio::test]
    async fn sent_lines_go_first_then_what_is_typed_and_its_end_stops_the_server() {
        let (_dir, server) = stub(TALKING).await;
        let plan = Plan {
            send: vec!["/whitelist add Steve".to_owned(), "list".to_owned()],
            ..Plan::default()
        };
        let (lines, typed) = mpsc::unbounded_channel();
        let watched = server.clone();
        tokio::spawn(async move {
            // Two lines of its own and the two that were sent.
            watched.console().more_than(3).await;
            for line in ["/say hi", "  ", "list"] {
                lines.send(line.to_owned()).unwrap();
            }
        });
        let mut out = Vec::new();
        let ended = drive(&server, &plan, Some(typed), pending(), &mut out).await;
        assert_eq!(ended.reason, EndReason::Stopped);
        let expected = "> whitelist add Steve\n> list\n> say hi\n> list\n> stop\n";
        assert_eq!(text(out), format!("{START}{expected}"));
    }

    #[tokio::test]
    async fn ctrl_c_stops_the_server_and_not_this_program() {
        let mut asked = Asked::listen().unwrap();
        let (_dir, server) = stub(TALKING).await;
        let watched = server.clone();
        tokio::spawn(async move {
            watched.console().more_than(1).await;
            let own = std::process::id().to_string();
            let mut kill = tokio::process::Command::new("kill");
            assert!(kill.args(["-INT", &own]).status().await.unwrap().success());
        });
        let (_open, typed) = mpsc::unbounded_channel();
        let mut out = Vec::new();
        let plan = Plan::default();
        let ended = drive(&server, &plan, Some(typed), asked.wait(), &mut out).await;
        assert_eq!(ended.reason, EndReason::Stopped);
        assert_eq!(text(out), format!("{START}> stop\n"));
    }

    #[tokio::test]
    async fn stop_after_counts_from_when_players_can_join() {
        // Ready once it has read a line.
        let (_dir, server) = stub(&format!("read -r go; {TALKING}")).await;
        let plan = Plan {
            // Sent in the same moment that the count starts.
            send: vec!["list".to_owned()],
            stop_after: Some(Duration::from_secs(60)),
            ..Plan::default()
        };
        // A task that blocks keeps the test's clock from running ahead by itself.
        let (release, held) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || held.recv());
        tokio::time::pause();
        let clock = async {
            tokio::time::advance(Duration::from_secs(61)).await;
            server.send("go").unwrap();
            server.console().more_than(2).await;
            tokio::time::advance(Duration::from_secs(59)).await;
            server.send("59 seconds").unwrap();
            server.console().more_than(3).await;
            tokio::time::advance(Duration::from_secs(2)).await;
            drop(release);
            tokio::time::resume();
        };
        let mut out = Vec::new();
        let (ended, ()) = tokio::join!(drive(&server, &plan, None, pending(), &mut out), clock);
        assert_eq!(ended.reason, EndReason::Stopped);
        assert_eq!(text(out), format!("{START}> list\n> 59 seconds\n> stop\n"));
    }

    #[tokio::test]
    async fn a_server_that_should_end_at_the_eula_is_stopped_if_it_goes_on() {
        let (_dir, server) = stub(TALKING).await;
        let plan = Plan {
            until_eula: true,
            ..Plan::default()
        };
        let mut out = Vec::new();
        let ended = drive(&server, &plan, None, pending(), &mut out).await;
        assert_eq!(ended.reason, EndReason::Stopped);
        assert_eq!(text(out), format!("{START}> stop\n"));

        let eula = "You need to agree to the EULA in order to run the server.";
        let (_dir, server) = stub(&format!("echo '{eula}'")).await;
        let ended = drive(&server, &plan, None, pending(), &mut Vec::new()).await;
        assert_eq!(ended.reason, EndReason::NeedsEula);
    }
}
