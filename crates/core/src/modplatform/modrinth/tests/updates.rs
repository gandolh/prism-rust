//! Updates, against the same stand-in.

use super::*;

const ANSWERS: &str = "api.modrinth.com";
const FILES: &str = "cdn.modrinth.com";

impl Shelf {
    /// The bytes of a version's file.
    fn bytes(&self, title: &str, number: &str) -> Vec<u8> {
        let hash = sha512(&jar(title, number));
        let mut versions = self.versions.iter();
        assert!(versions.any(|one| one["files"][0]["hashes"]["sha512"] == *hash));
        jar(title, number)
    }

    /// Two releases of a mod, 1 and 2, the new one with these needs.
    fn put_two(&mut self, title: &str, needs: &[Value]) {
        self.put(title, "1", &[]);
        self.version(title, "2", RELEASE, needs);
    }

    /// Something else arrives than Modrinth said.
    fn damage(&mut self, file: &str) {
        let wrong = ResponseTemplate::new(200).set_body_bytes(b"not that file".to_vec());
        self.files.insert(served(file), wrong);
    }
}

impl Shop {
    fn updater(&self) -> ModUpdater {
        ModUpdater::new(Arc::clone(&self.installer), Arc::clone(&self.mods))
    }

    async fn check(&self) -> Checked {
        self.updater().check(&self.installation).await.unwrap()
    }

    /// The first version of each of these is in the folder.
    fn has_the_first(&self, titles: &[&str]) {
        for title in titles {
            let name = format!("{}-1.jar", title.to_lowercase());
            self.has(&name, &jar(title, "1"));
        }
    }

    async fn update(&self, updates: Vec<Update>) -> Result<Updated, Error> {
        let (installation, options) = (self.installation.clone(), self.options());
        let handle = Handle::current();
        let job = self
            .updater()
            .apply(installation, updates, options, &handle);
        job.wait().await
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.folder().join(name)).unwrap()
    }

    /// The bodies sent to this call.
    async fn bodies(&self, call: &str) -> Vec<Value> {
        let sent = self.requests(ANSWERS).await.into_iter();
        let sent = sent.filter(|one| one.url.path().ends_with(call));
        sent.map(|one| one.body_json().unwrap()).collect()
    }

    /// Nothing that was on its way is left.
    fn is_tidy(&self) -> bool {
        names_in(&self.paths.cache_partial()).is_empty()
    }
}

/// "file: from > to" for each.
fn offered(checked: &Checked) -> Vec<String> {
    let updates = checked.updates.iter();
    updates
        .map(|one| format!("{}: {} > {}", one.file, one.from_version, one.to_version()))
        .collect()
}

fn names(updated: &Updated) -> Vec<(&str, &str)> {
    let updated = updated.updated.iter();
    updated.map(|one| (&*one.old, &*one.new)).collect()
}

#[tokio::test]
async fn modrinth_is_asked_once_for_each_kind_of_version_that_is_there() {
    let shop = Shop::with(Some(LoaderKind::Quilt), "1.21.1", |shelf| {
        shelf.put("Lamps", "1", &[]);
        shelf.put("Wires", "1", &[]);
        shelf.project("Pipes");
        shelf.version("Pipes", "1", "beta", &[]);
        shelf.project("Gears");
        shelf.version("Gears", "1", "alpha", &[]);
    })
    .await;
    shop.has_the_first(&["Lamps", "Pipes", "Gears"]);
    shop.has("wires-1.jar.disabled", &jar("Wires", "1"));
    shop.has("own.jar", &jar("My own mod", "1"));
    let checked = shop.check().await;
    assert_eq!((checked.known, checked.unknown), (4, 1));

    let hash = |title: &str| sha512(&jar(title, "1"));
    // One question about what is there, with every file in it.
    let mut first = shop.bodies("/version_files").await;
    let mut hashes: Vec<String> = serde_json::from_value(first[0]["hashes"].take()).unwrap();
    hashes.sort();
    let mut all = ["Lamps", "Wires", "Pipes", "Gears", "My own mod"].map(hash);
    all.sort();
    assert_eq!((first.len(), hashes), (1, all.to_vec()));
    assert_eq!(first[0]["algorithm"], "sha512");

    let question = |titles: &[&str], types: &[&str]| {
        json!({
            "hashes": titles.iter().map(|title| hash(title)).collect::<Vec<_>>(),
            "algorithm": "sha512",
            "loaders": ["quilt", "fabric"],
            "game_versions": ["1.21.1"],
            "version_types": types,
        })
    };
    assert_eq!(
        shop.bodies("/version_files/update").await,
        [
            question(&["Lamps", "Wires"], &["release"]),
            question(&["Pipes"], &["release", "beta"]),
            question(&["Gears"], &["release", "beta", "alpha"]),
        ]
    );
    assert_eq!(shop.requests(ANSWERS).await.len(), 4);
}

#[tokio::test]
async fn only_a_newer_version_is_an_update() {
    let shop = Shop::new(|shelf| {
        // A release stays with releases.
        shelf.put_two("Lamps", &[]);
        shelf.version("Lamps", "3-beta", "beta", &[]);
        // A beta goes to a newer one of either kind.
        shelf.project("Pipes");
        shelf.version("Pipes", "1", "beta", &[]);
        shelf.version("Pipes", "2-beta", "beta", &[]);
        // Up to date.
        shelf.put("Wires", "1", &[]);
        // The one that is there is for a version of the game that Modrinth isn't asked for, and what it
        // answers is older.
        shelf.put("Gears", "0", &[]);
        let new = shelf.version("Gears", "1", RELEASE, &[]);
        shelf.change(&new, |version| version["game_versions"] = json!(["1.21"]));
    })
    .await;
    shop.has("a.jar.disabled", &jar("Lamps", "1"));
    shop.has_the_first(&["Pipes", "Wires", "Gears"]);
    shop.has("own.jar", &jar("My own mod", "1"));
    let checked = shop.check().await;
    let expected = ["a.jar.disabled: 1 > 2", "pipes-1.jar: 1 > 2-beta"];
    assert_eq!(offered(&checked), expected);
    assert_eq!(checked.updates[0].mod_name, "Lamps");
    assert_eq!((checked.known, checked.unknown), (4, 1));
    assert!(checked.updates.iter().all(|one| one.new_deps.is_empty()));
}

#[tokio::test]
async fn every_mod_is_updated_under_its_new_name_and_stays_off_if_it_was() {
    let shop = Shop::new(|shelf| {
        shelf.put_two("Lamps", &[]);
        shelf.put_two("Wires", &[]);
        shelf.put_two("Pipes", &[]);
        shelf.put_two("Gears", &[]);
        for (version, name) in [
            ("V-pipes-1", "pipes.jar"),
            ("V-pipes-2", "pipes.jar"),
            ("V-gears-2", "gears: two.jar"),
        ] {
            shelf.change(version, |one| one["files"][0]["filename"] = json!(name));
        }
    })
    .await;
    shop.has_the_first(&["Lamps", "Gears"]);
    shop.has("wires-1.jar.disabled", &jar("Wires", "1"));
    shop.has("pipes.jar", &jar("Pipes", "1"));
    let checked = shop.check().await;
    let done = shop.update(checked.updates).await.unwrap();
    assert_eq!(
        names(&done),
        [
            ("gears-1.jar", "gears- two.jar"),
            ("lamps-1.jar", "lamps-2.jar"),
            ("pipes.jar", "pipes.jar"),
            ("wires-1.jar.disabled", "wires-2.jar.disabled"),
        ]
    );
    assert!(done.failed.is_empty() && done.added.is_empty() && done.stopped.is_none());
    let expected = [
        "gears- two.jar",
        "lamps-2.jar",
        "pipes.jar",
        "wires-2.jar.disabled",
    ];
    assert_eq!(shop.files(), expected);
    for (name, title) in [
        ("gears- two.jar", "Gears"),
        ("lamps-2.jar", "Lamps"),
        ("pipes.jar", "Pipes"),
        ("wires-2.jar.disabled", "Wires"),
    ] {
        assert_eq!(shop.read(name), jar(title, "2"));
    }
    assert!(shop.is_tidy());
    assert_eq!(offered(&shop.check().await), [""; 0]);
}

#[tokio::test]
async fn a_damaged_file_leaves_the_old_one_and_stops_no_other() {
    let shop = Shop::new(|shelf| {
        for title in ["Lamps", "Pipes", "Wires"] {
            shelf.put_two(title, &[]);
        }
        shelf.damage("pipes-2.jar");
    })
    .await;
    shop.has_the_first(&["Lamps", "Pipes", "Wires"]);
    let checked = shop.check().await;
    let done = shop.update(checked.updates).await.unwrap();
    assert_eq!(
        names(&done),
        [
            ("lamps-1.jar", "lamps-2.jar"),
            ("wires-1.jar", "wires-2.jar")
        ]
    );
    let failed = &done.failed[0];
    assert_eq!((done.failed.len(), &*failed.mod_name), (1, "Pipes"));
    assert_eq!(
        (&*failed.file, failed.error.kind()),
        ("pipes-1.jar", ErrorKind::Corrupted)
    );
    assert_eq!(shop.files(), ["lamps-2.jar", "pipes-1.jar", "wires-2.jar"]);
    assert_eq!(shop.read("pipes-1.jar"), jar("Pipes", "1"));
    assert!(shop.is_tidy());
}

#[tokio::test]
async fn what_only_the_new_version_needs_comes_along_once() {
    let shop = Shop::new(|shelf| {
        shelf.put("Glass", "7", &[]);
        shelf.put("Library", "5", &[required("Glass")]);
        shelf.put("Api", "1", &[]);
        // Both need the library now, and the API they needed before.
        for title in ["Lamps", "Pipes"] {
            shelf.project(title);
            shelf.version(title, "1", RELEASE, &[required("Api")]);
            let needs = [
                required("Library"),
                required("Api"),
                needs("optional", "Wires"),
            ];
            shelf.version(title, "2", RELEASE, &needs);
        }
        // Its new version needs a mod that is there and off.
        shelf.put_two("Gears", &[required("Oil")]);
        shelf.put("Oil", "1", &[]);
    })
    .await;
    shop.has_the_first(&["Lamps", "Pipes", "Gears"]);
    shop.has("oil-1.jar.disabled", &jar("Oil", "1"));
    let checked = shop.check().await;
    let new: Vec<Vec<&str>> = checked
        .updates
        .iter()
        .map(|one| one.new_deps.iter().map(|new| &*new.title).collect())
        .collect();
    assert_eq!(
        new,
        [vec![], vec!["Library", "Glass"], vec!["Library", "Glass"]]
    );
    assert_eq!(titles(&checked.updates[0].switch_on), ["Oil"]);

    let done = shop.update(checked.updates).await.unwrap();
    assert_eq!((done.updated.len(), done.failed.len()), (3, 0));
    assert_eq!(done.added, ["library-5.jar", "glass-7.jar"]);
    let expected = [
        "gears-2.jar",
        "glass-7.jar",
        "lamps-2.jar",
        "library-5.jar",
        "oil-1.jar",
        "pipes-2.jar",
    ];
    assert_eq!(shop.files(), expected);
}

#[tokio::test]
async fn an_update_that_cant_go_in_takes_what_it_needs_out_again() {
    let shop = Shop::new(|shelf| {
        shelf.put("Library", "5", &[]);
        shelf.put_two("Lamps", &[required("Library")]);
        shelf.put_two("Wires", &[required("Library")]);
    })
    .await;
    shop.has_the_first(&["Lamps", "Wires"]);
    let checked = shop.check().await;
    shop.has("lamps-2.jar.disabled", b"somebody's own");
    let [lamps, wires] = <[Update; 2]>::try_from(checked.updates).unwrap();
    let done = shop.update(vec![lamps]).await.unwrap();
    assert_eq!(
        done.failed[0].error.sentence(),
        "lamps-2.jar.disabled already exists next to lamps-1.jar. Remove one of them first."
    );
    assert!(done.added.is_empty() && done.updated.is_empty());
    assert_eq!(
        shop.files(),
        ["lamps-1.jar", "lamps-2.jar.disabled", "wires-1.jar"]
    );
    // The next one that needs it gets it.
    let done = shop.update(vec![wires]).await.unwrap();
    assert_eq!(
        (&*done.added, done.updated.len()),
        (&["library-5.jar".to_owned()][..], 1)
    );
}

#[tokio::test]
async fn an_update_whose_needs_cant_be_had_isnt_offered() {
    let shop = Shop::new(|shelf| {
        shelf.project("Library");
        shelf.put_two("Lamps", &[required("Library")]);
        shelf.put_two("Wires", &[]);
    })
    .await;
    shop.has_the_first(&["Lamps", "Wires"]);
    assert_eq!(offered(&shop.check().await), ["wires-1.jar: 1 > 2"]);
}

#[tokio::test]
async fn a_cancel_leaves_each_mod_old_or_new() {
    let shop = Shop::new(|shelf| {
        shelf.put_two("Lamps", &[]);
        shelf.put_two("Pipes", &[]);
        // It never comes.
        let answer = ResponseTemplate::new(200).set_body_bytes(shelf.bytes("Pipes", "2"));
        let late = answer.set_delay(Duration::from_secs(3600));
        shelf.files.insert(served("pipes-2.jar"), late);
    })
    .await;
    shop.has_the_first(&["Lamps", "Pipes"]);
    let updates = shop.check().await.updates;
    let (installation, options) = (shop.installation.clone(), shop.options());
    let updater = shop.updater();
    let handle = Handle::current();
    let mut job = updater.apply(installation.clone(), updates.clone(), options, &handle);
    let at_second = job.progress.wait_for(|progress| progress.files_done == 1);
    assert_eq!(at_second.await.unwrap().files_total, 2);
    job.cancel.cancel();
    let done = job.wait().await.unwrap();
    assert_eq!(names(&done), [("lamps-1.jar", "lamps-2.jar")]);
    assert_eq!(done.stopped.unwrap().kind(), ErrorKind::Cancelled);
    assert!(done.failed.is_empty());
    assert_eq!(shop.files(), ["lamps-2.jar", "pipes-1.jar"]);
    assert_eq!(shop.read("pipes-1.jar"), jar("Pipes", "1"));
    assert!(shop.is_tidy());

    // Cancelled before anything was done, the job itself says so.
    let job = updater.apply(installation, updates[1..].to_vec(), shop.options(), &handle);
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(shop.files(), ["lamps-2.jar", "pipes-1.jar"]);
}

#[tokio::test]
async fn an_update_is_taken_from_the_files_cache_the_second_time() {
    let shop = Shop::new(|shelf| shelf.put_two("Lamps", &[])).await;
    shop.has_the_first(&["Lamps"]);
    let updates = shop.check().await.updates;
    shop.update(updates.clone()).await.unwrap();
    fs::remove_file(shop.folder().join("lamps-2.jar")).unwrap();
    shop.has_the_first(&["Lamps"]);
    shop.update(updates).await.unwrap();
    assert_eq!(shop.files(), ["lamps-2.jar"]);
    assert_eq!(shop.requests(FILES).await.len(), 1);
}

#[tokio::test]
async fn updates_need_a_loader_and_modrinth() {
    let shop = Shop::with(None, "1.21.1", |_| {}).await;
    shop.has_the_first(&["Lamps"]);
    let refused = shop.updater().check(&shop.installation).await.unwrap_err();
    let words = "Add a loader to this installation to use mods.";
    assert_eq!(refused.sentence(), words);
    assert_eq!(shop.requests(ANSWERS).await.len(), 0);

    let shop = Shop::new(|shelf| shelf.refuses = Some(503)).await;
    shop.has_the_first(&["Lamps"]);
    let failed = shop.updater().check(&shop.installation).await.unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::ServerDown);
}
