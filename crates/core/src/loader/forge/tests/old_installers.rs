//! The installers for 1.7.10 to 1.12.2, of both kinds.

use super::*;
use crate::install::libraries;

const FORGE_1_7_10: &str = include_str!(
    "../../../../tests/fixtures/forge/forge-1.7.10-10.13.4.1614-1.7.10/install_profile.json"
);
const FORGE_1_8_9: &str = include_str!(
    "../../../../tests/fixtures/forge/forge-1.8.9-11.15.1.2318-1.8.9/install_profile.json"
);
const FORGE_1_12_2: &str =
    include_str!("../../../../tests/fixtures/forge/forge-1.12.2-14.23.5.2847/install_profile.json");
const LATE_1_12_2: &str =
    include_str!("../../../../tests/fixtures/forge/forge-1.12.2-14.23.5.2859/install_profile.json");
const LATE_1_12_2_VERSION: &str =
    include_str!("../../../../tests/fixtures/forge/forge-1.12.2-14.23.5.2859/version.json");

/// What a recorded installer has to be read as.
struct Recorded {
    game: &'static str,
    /// As players and installations have it.
    number: &'static str,
    /// As the Maven repository has it.
    maven: &'static str,
    profile_id: &'static str,
    entries: &'static [(&'static str, &'static str)],
}

const RECORDED: [Recorded; 4] = [
    Recorded {
        game: "1.7.10",
        number: "10.13.4.1614",
        maven: "1.7.10-10.13.4.1614-1.7.10",
        profile_id: "1.7.10-Forge10.13.4.1614-1.7.10",
        entries: &[("install_profile.json", FORGE_1_7_10)],
    },
    Recorded {
        game: "1.8.9",
        number: "11.15.1.2318",
        maven: "1.8.9-11.15.1.2318-1.8.9",
        profile_id: "1.8.9-forge1.8.9-11.15.1.2318-1.8.9",
        entries: &[("install_profile.json", FORGE_1_8_9)],
    },
    Recorded {
        game: "1.12.2",
        number: "14.23.5.2847",
        maven: "1.12.2-14.23.5.2847",
        profile_id: "1.12.2-forge1.12.2-14.23.5.2847",
        entries: &[("install_profile.json", FORGE_1_12_2)],
    },
    Recorded {
        game: "1.12.2",
        number: "14.23.5.2859",
        maven: "1.12.2-14.23.5.2859",
        profile_id: "1.12.2-forge-14.23.5.2859",
        entries: &[
            ("install_profile.json", LATE_1_12_2),
            ("version.json", LATE_1_12_2_VERSION),
        ],
    },
];

/// Every file that the lists of an installer name.
fn files_of(installer: &Installer) -> Vec<libraries::LibraryFile> {
    let mut every = installer.version.clone();
    every
        .libraries
        .extend_from_slice(&installer.profile.libraries);
    libraries::resolve(&every, &on_linux()).unwrap().classpath
}

#[tokio::test]
async fn an_old_installer_is_found_by_forges_number_and_read_by_its_keys() {
    for recorded in RECORDED {
        let Recorded { game, maven, .. } = recorded;
        let served = Served::new().await;
        let list = format!("<versions><version>{maven}</version></versions>");
        served.serve(FORGE_LIST, list).await;
        let installer = jar(recorded.entries);
        let at = format!(
            "/maven.minecraftforge.net/net/minecraftforge/forge/{maven}/forge-{maven}-installer.jar"
        );
        served
            .serve(&format!("{at}.sha1"), sha1_in(&installer))
            .await;
        served.serve(&at, installer).await;

        let (client, paths) = (served.client(), served.paths());
        let job = spawn_job(&Handle::current(), move |ctx| async move {
            let number = recorded.number;
            let artifact = versions::artifact(Maker::Forge, number, game, &client, &paths).await?;
            let place = place(Maker::Forge, &artifact, &paths)?;
            place
                .fetch(&client, &DownloadOptions::new(&paths, 4), &ctx)
                .await
        });
        let installer = job.wait().await.unwrap().unwrap();
        assert_eq!(installer.version.id, recorded.profile_id);
        assert_eq!(installer.profile.processors(Side::Client).len(), 0);
        installer.check_game(game).unwrap();
        let refused = installer.check_game("1.10.2").unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Unsupported);

        // Forge's own jar is on no server under this name, and tests know every server of the others.
        let endpoints = Endpoints::mock("http://127.0.0.1:9").unwrap();
        let (listed, own): (Vec<_>, Vec<_>) = files_of(&installer)
            .into_iter()
            .partition(|file| file.url.is_some());
        for file in listed {
            endpoints.resolve(&file.url.unwrap()).unwrap();
        }
        let own: Vec<_> = own.into_iter().map(|file| file.path).collect();
        let jar = format!("net/minecraftforge/forge/{maven}/forge-{maven}.jar");
        assert_eq!(own, [jar]);
    }
}

/// Forge's jar in the libraries folder and on its server, without the end of the name.
const FORGE: &str = "net/minecraftforge/forge/1.9-12.1-1.9/forge-1.9-12.1-1.9";

/// An installer of the oldest kind that lists Forge and these.
fn listing(libraries: &[Value]) -> Value {
    let name = "net.minecraftforge:forge:1.9-12.1-1.9";
    let mut every = vec![json!({"name": name, "url": "https://maven.minecraftforge.net/"})];
    every.extend_from_slice(libraries);
    json!({
        "install": {"minecraft": "1.9", "path": name, "filePath": "forge-its-own.jar"},
        "versionInfo": {"id": "1.9-forge12.1", "inheritsFrom": "1.9", "jar": "1.9",
            "mainClass": "a.Main", "libraries": every},
        "optionals": []
    })
}

async fn put_old(served: &Served, profile: &Value, forge: Option<&str>) -> Result<Sources, Error> {
    let profile = profile.to_string();
    let mut entries = vec![("install_profile.json", &*profile)];
    entries.extend(forge.map(|body| ("forge-its-own.jar", body)));
    put_from(served.client(), served.paths(), 4, &entries).await
}

#[tokio::test]
async fn an_old_library_comes_from_its_server_or_mojangs_with_any_of_its_checksums() {
    let maven = "https://maven.minecraftforge.net/";
    let profile = listing(&[
        json!({"name": "a:own:1", "url": maven, "serverreq": true}),
        json!({"name": "b.c:mojangs:2"}),
        json!({"name": "a:two:1", "url": maven, "clientreq": false,
            "checksums": [sha1_in(b"packed"), sha1_in(b"two")]}),
    ]);
    let own = "/maven.minecraftforge.net/a/own/1/own-1.jar";
    let mojangs = "/libraries.minecraft.net/b/c/mojangs/2/mojangs-2.jar";
    let two = "/maven.minecraftforge.net/a/two/1/two-1.jar";

    let served = Served::new().await;
    for (at, body) in [(own, "own"), (mojangs, "mojangs"), (two, "two")] {
        served.serve(at, body).await;
    }
    put_old(&served, &profile, Some("forge itself"))
        .await
        .unwrap();
    let folder = served.paths().libraries();
    let forge = inside(&folder, &format!("{FORGE}.jar"));
    let right = [
        (forge.clone(), "forge itself"),
        (inside(&folder, "a/own/1/own-1.jar"), "own"),
        (inside(&folder, "b/c/mojangs/2/mojangs-2.jar"), "mojangs"),
        (inside(&folder, "a/two/1/two-1.jar"), "two"),
    ];
    let assert_right = || {
        for (file, body) in &right {
            assert_eq!(fs::read_to_string(file).unwrap(), *body);
        }
    };
    assert_right();
    let mut asked = served.asked().await;
    asked.sort();
    assert_eq!(asked, [mojangs, own, two]);

    put_old(&served, &profile, Some("forge itself"))
        .await
        .unwrap();
    assert_eq!(served.asked().await, [""; 0], "everything is there");

    // Only these two say that they are damaged: one by its checksums, the other by its size.
    fs::write(&right[3].0, "changed").unwrap();
    fs::write(&forge, "cut off").unwrap();
    served.serve(two, "two").await;
    put_old(&served, &profile, Some("forge itself"))
        .await
        .unwrap();
    assert_right();
    assert_eq!(served.asked().await, [two]);
}

#[tokio::test]
async fn an_old_library_with_none_of_its_checksums_is_deleted_and_stops_the_install() {
    let served = Served::new().await;
    served
        .serve("/libraries.minecraft.net/a/two/1/two-1.jar", "another")
        .await;
    let checksums = [sha1_in(b"packed"), sha1_in(b"two")];
    let profile = listing(&[json!({"name": "a:two:1", "checksums": checksums})]);
    let refused = put_old(&served, &profile, Some("forge itself")).await;
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::Corrupted);
    let file = inside(&served.paths().libraries(), "a/two/1/two-1.jar");
    assert!(!file.exists());
}

#[tokio::test]
async fn an_old_installer_without_forges_jar_has_it_from_the_server() {
    let served = Served::new().await;
    let at = format!("/maven.minecraftforge.net/{FORGE}-universal.jar");
    served.serve(&at, "forge itself").await;
    put_old(&served, &listing(&[]), None).await.unwrap();
    let file = inside(&served.paths().libraries(), &format!("{FORGE}.jar"));
    assert_eq!(fs::read_to_string(file).unwrap(), "forge itself");
    assert_eq!(served.asked().await, [at]);
}

#[tokio::test]
async fn an_old_installer_with_optional_parts_is_refused() {
    let served = Served::new().await;
    let mut profile = listing(&[]);
    profile["optionals"] = json!([{"name": "A map", "artifact": "a:map:1"}]);
    let refused = put_old(&served, &profile, Some("forge itself")).await;
    assert_eq!(
        refused.unwrap_err().sentence(),
        "This Forge version has optional parts Prism Rust can't install."
    );
}

/// Its last builds have no program to run, and still every file they list is there afterwards.
#[tokio::test]
async fn a_late_forge_for_1_12_2_brings_its_jar_and_a_server_has_every_other_file() {
    let served = Served::new().await;
    let mut profile: Value = serde_json::from_str(LATE_1_12_2).unwrap();
    let mut version: Value = serde_json::from_str(LATE_1_12_2_VERSION).unwrap();
    let on_servers = serve_by_name(&served, [&mut profile, &mut version]).await;
    let own = "net/minecraftforge/forge/1.12.2-14.23.5.2859/forge-1.12.2-14.23.5.2859.jar";
    let name = "net.minecraftforge:forge:1.12.2-14.23.5.2859";
    let copies = [(&*format!("maven/{own}"), name)];
    put_all(&served, &profile, &version, &copies).await.unwrap();

    let folder = served.paths().libraries();
    assert_eq!(fs::read_to_string(inside(&folder, own)).unwrap(), name);
    let names =
        "de/oceanlabs/mcp/mcp_config/1.12.2-20200226.224830/mcp_config-1.12.2-20200226.224830.zip";
    assert!(inside(&folder, names).is_file());
    let asked: BTreeSet<_> = served.asked().await.into_iter().collect();
    assert_eq!(asked, on_servers);
}

/// Asks for every library of the four recorded installers, one after the other. They have no jar in
/// them here, so the server is asked for Forge's own too, where it has that.
#[tokio::test]
#[ignore = "talks to Forge's and Mojang's servers"]
async fn live_legacy_forge_libraries() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    let endpoints = Endpoints::live().unwrap();
    let client = Client::new(endpoints, &user_agent(None), ClientOptions::default()).unwrap();
    for recorded in RECORDED {
        let Recorded { maven, entries, .. } = recorded;
        let put = put_from(client.clone(), paths.clone(), 1, entries).await;
        let sources = put.unwrap_or_else(|err| panic!("{maven}: {err}"));
        let unlisted: Vec<_> = sources.unlisted.iter().map(|file| &*file.path).collect();
        let late = "net/minecraftforge/forge/1.12.2-14.23.5.2859/forge-1.12.2-14.23.5.2859.jar";
        let is_late = maven == "1.12.2-14.23.5.2859";
        assert_eq!(unlisted, if is_late { vec![late] } else { vec![] });
        let sizes = sources
            .brought
            .iter()
            .map(|file| fs::metadata(file).unwrap().len());
        writeln!(
            std::io::stderr(),
            "{maven}: {} files, {} bytes",
            sources.brought.len(),
            sizes.sum::<u64>()
        )
        .unwrap();
    }
}
