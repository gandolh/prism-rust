//! `logs::init` works on the whole process, so this file holds one test.

use std::fs;
use std::thread;

use prism_rust_core::logs;
use prism_rust_core::paths::DataPaths;
use tracing::level_filters::LevelFilter;

#[test]
fn init_logs_to_a_file_keeps_seven_and_records_panics() {
    let folder = tempfile::tempdir().unwrap();
    let paths = DataPaths::current(Some(folder.path().to_owned())).unwrap();
    paths.ensure().unwrap();
    for day in 1..=8 {
        let old = format!("prism-rust.2020-01-0{day}.log");
        fs::write(paths.logs().join(old), "old").unwrap();
    }

    let guard = logs::init(&paths, LevelFilter::OFF);
    tracing::info!("a line for the file");
    tracing::debug!("a line below info");
    thread::spawn(|| panic!("the test's own panic"))
        .join()
        .unwrap_err();
    drop(guard);

    let mut names: Vec<String> = fs::read_dir(paths.logs())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 7, "{names:?}");

    let today = fs::read_to_string(paths.logs().join(&names[6])).unwrap();
    assert!(today.contains("a line for the file"), "{today}");
    assert!(!today.contains("a line below info"), "{today}");
    assert!(today.contains("the test's own panic"), "{today}");
}
