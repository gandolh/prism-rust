//! The engine against real servers on this computer and real folders. `wiremock` answers whole
//! replies; `serve` is for the ones that stall, break off or have to be counted.

use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use tokio::runtime::Handle;
use wiremock::matchers::{header, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::build_info::user_agent;
use crate::endpoints::Endpoints;
use crate::net::client::ClientOptions;
use crate::task::{JobHandle, spawn_job};

// From sha1sum and sha512sum.
const HELLO: &str = "hello, world";
const HELLO_SHA1: &str = "b7e23ec29af22b0b4e41da31e868d57226121c84";
const HELLO_SHA512: &str = "8710339dcb6814d0d9d2290ef422285c9322b7163951f9a0ca8f883d3305286f\
                            44139aa374848e4174f5aada663027e4548637b6d19894aec4fb6c46a139fbf9";
/// "0123456789" 200 times.
const DIGITS_2000_SHA1: &str = "720c5a94d556522165d131c9fd0f258f3d6ab8ce";
/// "0123456789" 60,000 times.
const DIGITS_600000_SHA1: &str = "5dfbca024661970e55cb5641606c2ec29e8c2309";

fn digits(len: usize) -> Vec<u8> {
    b"0123456789".iter().copied().cycle().take(len).collect()
}

/// A data folder, and beside it the folder the files go to.
struct Folders {
    dir: tempfile::TempDir,
    paths: DataPaths,
}

impl Folders {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataPaths::current(Some(dir.path().join("data"))).unwrap();
        paths.ensure().unwrap();
        fs::create_dir(dir.path().join("files")).unwrap();
        Self { dir, paths }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join("files").join(name)
    }

    fn part(&self, hash: &str) -> PathBuf {
        self.paths.cache_partial().join(format!("{hash}.part"))
    }

    /// Everything in the folder the files go to.
    fn names(&self) -> Vec<String> {
        names_in(&self.dir.path().join("files"))
    }

    /// Four files at once, waits of 5 ms, and a partial download for anything over 1,000 bytes.
    fn options(&self) -> DownloadOptions {
        DownloadOptions {
            retry_delays: vec![Duration::from_millis(5); 3],
            resume_threshold: 1000,
            ..DownloadOptions::new(&self.paths, 4)
        }
    }

    fn start(
        &self,
        client: Client,
        items: Vec<DownloadItem>,
        options: DownloadOptions,
    ) -> JobHandle<DownloadReport> {
        spawn_job(&Handle::current(), |ctx| async move {
            download(&client, items, &options, &ctx).await
        })
    }

    async fn run(
        &self,
        server: &str,
        items: Vec<DownloadItem>,
    ) -> (Result<DownloadReport, Error>, Progress) {
        end_of(self.start(client(server), items, self.options())).await
    }
}

async fn end_of(job: JobHandle<DownloadReport>) -> (Result<DownloadReport, Error>, Progress) {
    let progress = job.progress.clone();
    let result = job.wait().await;
    let last = *progress.borrow();
    (result, last)
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn client(server: &str) -> Client {
    client_with(server, ClientOptions::default())
}

fn client_with(server: &str, options: ClientOptions) -> Client {
    let endpoints = Endpoints::mock(server).unwrap();
    Client::new(endpoints, &user_agent(None), options).unwrap()
}

/// A file on piston-data, which the mock serves.
fn url(name: &str) -> Url {
    Url::parse("https://piston-data.mojang.com/")
        .unwrap()
        .join(name)
        .unwrap()
}

fn served(name: &str) -> String {
    format!("/piston-data.mojang.com/{name}")
}

fn sha1(hex: &str) -> Hash {
    let hash = Hash::from_hex(hex).unwrap();
    assert!(matches!(hash, Hash::Sha1(_)));
    hash
}

fn hello(dest: PathBuf) -> DownloadItem {
    DownloadItem::new(vec![url("hello")], dest)
        .size(12)
        .hash(sha1(HELLO_SHA1))
}

fn big(dest: PathBuf) -> DownloadItem {
    DownloadItem::new(vec![url("big")], dest)
        .size(2000)
        .hash(sha1(DIGITS_2000_SHA1))
}

/// More than the engine gathers in memory before it writes.
fn huge(dest: PathBuf) -> DownloadItem {
    DownloadItem::new(vec![url("huge")], dest)
        .size(600_000)
        .hash(sha1(DIGITS_600000_SHA1))
}

async fn mount(server: &MockServer, name: &str, times: u64, response: ResponseTemplate) {
    Mock::given(path(served(name)))
        .respond_with(response)
        .up_to_n_times(times)
        .expect(times)
        .mount(server)
        .await;
}

fn ok(body: impl Into<Vec<u8>>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_bytes(body)
}

/// Answers every connection on its own thread. `answer` gets the connection's number, from 0, and
/// the request's head.
fn serve(answer: impl Fn(usize, &str, &mut TcpStream) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answer = Arc::new(answer);
    thread::spawn(move || {
        for (number, stream) in listener.incoming().enumerate() {
            let answer = Arc::clone(&answer);
            thread::spawn(move || {
                let mut stream = stream.unwrap();
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 {
                    head.push(byte[0]);
                }
                answer(number, &String::from_utf8(head).unwrap(), &mut stream);
            });
        }
    });
    base
}

fn send(stream: &mut TcpStream, status: &str, len: usize, body: &[u8]) {
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
    // The client may be gone: a cancelled job hangs up.
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body));
}

/// Longer than any test runs, for a server that says nothing more.
fn stall() {
    thread::sleep(Duration::from_secs(30));
}

#[tokio::test]
async fn a_server_error_is_followed_by_another_try() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ResponseTemplate::new(500)).await;
    mount(&server, "hello", 1, ok(HELLO)).await;

    let dest = folders.file("new/folder/hello.txt");
    let (result, progress) = folders.run(&server.uri(), vec![hello(dest.clone())]).await;
    let report = DownloadReport {
        files_checked: 1,
        files_downloaded: 1,
        bytes_downloaded: 12,
    };
    assert_eq!(result.unwrap(), report);
    let finished = Progress {
        stage: Stage::Downloading,
        files_done: 1,
        files_total: 1,
        bytes_done: 12,
        bytes_total: 12,
    };
    assert_eq!(progress, finished);
    assert_eq!(fs::read_to_string(&dest).unwrap(), HELLO);
    assert_eq!(names_in(dest.parent().unwrap()), ["hello.txt"]);
}

#[tokio::test]
async fn a_damaged_file_is_downloaded_once_more() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok("hello, wurld")).await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let dest = folders.file("hello.txt");
    let (result, progress) = folders.run(&server.uri(), vec![hello(dest.clone())]).await;
    assert_eq!(result.unwrap().bytes_downloaded, 24);
    assert_eq!((progress.bytes_done, progress.bytes_total), (12, 12));
    assert_eq!(fs::read_to_string(&dest).unwrap(), HELLO);
}

#[tokio::test]
async fn a_file_that_stays_damaged_leaves_nothing() {
    // Below and above the size that gets a partial download; the third is longer than it should be.
    for (item, wrong) in [
        (hello as fn(PathBuf) -> DownloadItem, digits(12)),
        (big, vec![b'x'; 2000]),
        (big, digits(2010)),
    ] {
        let folders = Folders::new();
        let server = MockServer::start().await;
        let wanted = item(folders.file("file"));
        let name = wanted.urls[0].path().trim_start_matches('/').to_owned();
        mount(&server, &name, 2, ok(wrong)).await;
        let (result, _) = folders.run(&server.uri(), vec![wanted]).await;
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Corrupted);
        assert_eq!(folders.names(), [""; 0]);
        let partial = folders.paths.cache_partial();
        assert!(!partial.exists() || names_in(&partial).is_empty());
    }
}

#[tokio::test]
async fn a_body_that_stalls_or_breaks_off_is_asked_for_again() {
    let folders = Folders::new();
    let server = serve(|number, _, stream| match number {
        0 => {
            send(stream, "200 OK", 12, b"hello");
            stall();
        }
        1 => send(stream, "200 OK", 12, b"hello, w"),
        _ => send(stream, "200 OK", 12, HELLO.as_bytes()),
    });
    let short = ClientOptions {
        read_timeout: Duration::from_millis(200),
        ..ClientOptions::default()
    };
    let dest = folders.file("hello.txt");
    let items = vec![hello(dest.clone())];
    let job = folders.start(client_with(&server, short), items, folders.options());
    let (result, progress) = end_of(job).await;
    // 5 and 8 bytes in the tries that failed.
    assert_eq!(result.unwrap().bytes_downloaded, 25);
    assert_eq!(progress.bytes_done, 12);
    assert_eq!(fs::read_to_string(&dest).unwrap(), HELLO);
    assert_eq!(folders.names(), ["hello.txt"]);
}

#[tokio::test]
async fn a_partial_download_goes_on_where_it_stopped() {
    let folders = Folders::new();
    let part = folders.part(DIGITS_2000_SHA1);
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, digits(1200)).unwrap();
    let server = MockServer::start().await;
    Mock::given(path(served("big")))
        .and(header("range", "bytes=1200-"))
        .respond_with(ResponseTemplate::new(206).set_body_bytes(digits(800)))
        .expect(1)
        .mount(&server)
        .await;

    let dest = folders.file("big");
    let (result, progress) = folders.run(&server.uri(), vec![big(dest.clone())]).await;
    assert_eq!(result.unwrap().bytes_downloaded, 800);
    assert_eq!((progress.bytes_done, progress.bytes_total), (2000, 2000));
    assert_eq!(fs::read(&dest).unwrap(), digits(2000));
    assert!(!part.exists());
}

#[tokio::test]
async fn a_server_that_ignores_the_range_starts_the_file_over() {
    for refuses in [false, true] {
        let folders = Folders::new();
        let part = folders.part(DIGITS_2000_SHA1);
        fs::create_dir_all(part.parent().unwrap()).unwrap();
        fs::write(&part, digits(1200)).unwrap();
        let server = MockServer::start().await;
        let refusal = ResponseTemplate::new(416);
        Mock::given(header("range", "bytes=1200-"))
            .respond_with(if refuses { refusal } else { ok(digits(2000)) })
            .expect(1)
            .mount(&server)
            .await;
        if refuses {
            Mock::given(path(served("big")))
                .respond_with(ok(digits(2000)))
                .expect(1)
                .with_priority(6)
                .mount(&server)
                .await;
        }

        let dest = folders.file("big");
        let (result, progress) = folders.run(&server.uri(), vec![big(dest.clone())]).await;
        assert_eq!(result.unwrap().bytes_downloaded, 2000);
        assert_eq!((progress.bytes_done, progress.bytes_total), (2000, 2000));
        assert_eq!(fs::read(&dest).unwrap(), digits(2000));
    }
}

#[tokio::test]
async fn a_partial_download_that_cannot_be_the_start_is_thrown_away() {
    let same_size_but_wrong = vec![b'x'; 2000];
    let too_long = digits(2001);
    for (held, asks_for_the_rest) in [
        (vec![b'x'; 1200], true),
        (same_size_but_wrong, false),
        (too_long, false),
    ] {
        let folders = Folders::new();
        let part = folders.part(DIGITS_2000_SHA1);
        fs::create_dir_all(part.parent().unwrap()).unwrap();
        fs::write(&part, held).unwrap();
        let server = MockServer::start().await;
        Mock::given(header("range", "bytes=1200-"))
            .respond_with(ResponseTemplate::new(206).set_body_bytes(digits(800)))
            .expect(u64::from(asks_for_the_rest))
            .mount(&server)
            .await;
        Mock::given(path(served("big")))
            .respond_with(ok(digits(2000)))
            .expect(1)
            .with_priority(6)
            .mount(&server)
            .await;

        let dest = folders.file("big");
        let (result, _) = folders.run(&server.uri(), vec![big(dest.clone())]).await;
        result.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), digits(2000));
        assert!(!part.exists());
    }
}

#[tokio::test]
async fn a_partial_download_that_is_whole_needs_no_request() {
    let folders = Folders::new();
    let part = folders.part(DIGITS_2000_SHA1);
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, digits(2000)).unwrap();
    let server = MockServer::start().await;
    let dest = folders.file("big");
    let (result, _) = folders.run(&server.uri(), vec![big(dest.clone())]).await;
    assert_eq!(result.unwrap().bytes_downloaded, 0);
    assert_eq!(fs::read(&dest).unwrap(), digits(2000));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_server_that_asks_for_a_second_gets_it() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    let busy = ResponseTemplate::new(429).insert_header("retry-after", "1");
    mount(&server, "hello", 1, busy).await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let started = Instant::now();
    let dest = folders.file("hello.txt");
    let (result, _) = folders.run(&server.uri(), vec![hello(dest)]).await;
    result.unwrap();
    // Our own wait would have been 5 ms.
    assert!(started.elapsed() >= Duration::from_secs(1));
}

#[tokio::test]
async fn a_url_without_the_file_gives_way_to_the_next() {
    for status in [404, 403] {
        let folders = Folders::new();
        let server = MockServer::start().await;
        mount(&server, "gone", 1, ResponseTemplate::new(status)).await;
        mount(&server, "hello", 1, ok(HELLO)).await;
        let dest = folders.file("hello.txt");
        let mut item = hello(dest.clone());
        item.urls.insert(0, url("gone"));
        let (result, _) = folders.run(&server.uri(), vec![item]).await;
        result.unwrap();
        assert_eq!(fs::read_to_string(&dest).unwrap(), HELLO);
    }
}

#[tokio::test]
async fn a_failure_stops_the_rest_and_keeps_what_is_finished() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    mount(&server, "gone", 1, ResponseTemplate::new(404)).await;
    let one_at_a_time = DownloadOptions {
        concurrency: 1,
        ..folders.options()
    };
    let items = vec![
        hello(folders.file("hello.txt")),
        DownloadItem::new(vec![url("gone")], folders.file("gone.txt")),
        DownloadItem::new(vec![url("never")], folders.file("never.txt")),
    ];
    let job = folders.start(client(&server.uri()), items, one_at_a_time);
    let err = job.wait().await.unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ServerDown);
    assert!(err.to_string().contains("/gone answered 404"), "{err}");
    assert_eq!(folders.names(), ["hello.txt"]);
    // The third was never asked for.
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_in_the_middle_leaves_nothing_behind() {
    let folders = Folders::new();
    let server = serve(|_, _, stream| {
        send(stream, "200 OK", 600_000, &digits(400_000));
        stall();
    });
    // Three in flight, two waiting for their turn, and no partial downloads.
    let options = DownloadOptions {
        concurrency: 3,
        resume_threshold: u64::MAX,
        ..folders.options()
    };
    let items = (0..5)
        .map(|number| huge(folders.file(&number.to_string())))
        .collect();
    let mut job = folders.start(client(&server), items, options);
    job.progress
        .wait_for(|progress| progress.bytes_done == 1_200_000)
        .await
        .unwrap();
    // The first 256 KiB of each are on the disk by now, or about to be.
    while folders.names().len() < 3 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    job.cancel.cancel();
    let cancelled = Instant::now();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(folders.names(), [""; 0]);
    assert!(cancelled.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_big_file_goes_on_after_a_cancel() {
    let folders = Folders::new();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heads = Arc::clone(&asked);
    let server = serve(move |number, head, stream| {
        let from = head
            .lines()
            .find_map(|line| line.strip_prefix("range: bytes="))
            .map(|range| range.trim_end_matches('-').parse::<usize>().unwrap());
        heads.lock().unwrap().push(from);
        let body = digits(600_000);
        match (number, from) {
            (0, None) => {
                send(stream, "200 OK", 600_000, &body[..400_000]);
                stall();
            }
            (_, Some(from)) => {
                let rest = &body[from..];
                send(stream, "206 Partial Content", rest.len(), rest);
            }
            (_, None) => send(stream, "200 OK", 600_000, &body),
        }
    });
    let dest = folders.file("big");
    let item = huge(dest.clone());

    let mut job = folders.start(client(&server), vec![item.clone()], folders.options());
    job.progress
        .wait_for(|progress| progress.bytes_done == 400_000)
        .await
        .unwrap();
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(folders.names(), [""; 0]);
    let part = folders.part(DIGITS_600000_SHA1);
    let held = fs::metadata(&part).unwrap().len();
    assert!((262_144..=400_000).contains(&held), "{held} bytes kept");

    let (result, _) = folders.run(&server, vec![item]).await;
    assert_eq!(result.unwrap().bytes_downloaded, 600_000 - held);
    let held = usize::try_from(held).unwrap();
    assert_eq!(*asked.lock().unwrap(), [None, Some(held)]);
    assert_eq!(fs::read(&dest).unwrap(), digits(600_000));
    assert!(!part.exists());
}

#[tokio::test]
async fn quick_trusts_an_unchanged_file_and_full_reads_it() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 3, ok(HELLO)).await;
    let dest = folders.file("hello.txt");
    let run = async |verify| {
        let options = DownloadOptions {
            verify,
            ..folders.options()
        };
        let items = vec![hello(dest.clone())];
        let job = folders.start(client(&server.uri()), items, options);
        let report = job.wait().await.unwrap();
        assert_eq!(report.files_checked, 1);
        report.files_downloaded
    };
    assert_eq!(run(Verify::Quick).await, 1);
    assert_eq!(run(Verify::Quick).await, 0);

    // Damaged, with the same size.
    let modified = fs::metadata(&dest).unwrap().modified().unwrap();
    let damage = |modified| {
        fs::write(&dest, "hello, wurld").unwrap();
        let file = File::options().write(true).open(&dest).unwrap();
        file.set_modified(modified).unwrap();
    };
    damage(modified + Duration::from_secs(1));
    assert_eq!(run(Verify::Quick).await, 1);

    // Damaged behind the index's back: the time is what it was.
    damage(fs::metadata(&dest).unwrap().modified().unwrap());
    assert_eq!(run(Verify::Quick).await, 0);
    assert_eq!(run(Verify::Full).await, 1);
    assert_eq!(fs::read_to_string(&dest).unwrap(), HELLO);
}

#[tokio::test]
async fn a_new_hash_for_the_same_file_is_not_taken_for_the_old_one() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    mount(&server, "hello", 1, ok("hello, wurld")).await;
    let dest = folders.file("hello.txt");
    let updated = hello(dest.clone()).hash(sha1("83d9482635fafb600516bbc84848d41fc6ef9352"));
    for item in [hello(dest.clone()), updated] {
        let (result, _) = folders.run(&server.uri(), vec![item]).await;
        assert_eq!(result.unwrap().files_downloaded, 1);
    }
    assert_eq!(fs::read_to_string(&dest).unwrap(), "hello, wurld");
}

#[tokio::test]
async fn a_file_already_there_is_kept_when_it_is_right() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let (right, wrong) = (folders.file("right.txt"), folders.file("wrong.txt"));
    fs::write(&right, HELLO).unwrap();
    fs::write(&wrong, "hello, wurld").unwrap();
    let items = vec![
        DownloadItem::new(vec![url("hello")], &right).hash(Hash::from_hex(HELLO_SHA512)),
        hello(wrong.clone()),
    ];
    let (result, _) = folders.run(&server.uri(), items).await;
    let report = DownloadReport {
        files_checked: 2,
        files_downloaded: 1,
        bytes_downloaded: 12,
    };
    assert_eq!(result.unwrap(), report);
    assert_eq!(fs::read_to_string(&wrong).unwrap(), HELLO);
}

#[tokio::test]
async fn a_file_without_a_hash_is_taken_as_it_comes_and_fetched_again_by_full() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "old.jar", 2, ok("old forge")).await;
    let dest = folders.file("old.jar");
    let item = DownloadItem::new(vec![url("old.jar")], &dest);
    let (result, progress) = folders.run(&server.uri(), vec![item.clone()]).await;
    assert_eq!(result.unwrap().files_downloaded, 1);
    // The size came from the server.
    assert_eq!((progress.bytes_done, progress.bytes_total), (9, 9));
    let (result, _) = folders.run(&server.uri(), vec![item.clone()]).await;
    assert_eq!(result.unwrap().files_downloaded, 0);

    let full = DownloadOptions {
        verify: Verify::Full,
        ..folders.options()
    };
    let job = folders.start(client(&server.uri()), vec![item], full);
    assert_eq!(job.wait().await.unwrap().files_downloaded, 1);
    assert_eq!(fs::read_to_string(&dest).unwrap(), "old forge");
}

#[tokio::test]
async fn no_more_files_than_the_setting_are_in_flight() {
    let folders = Folders::new();
    let (now, most) = (AtomicUsize::new(0), Arc::new(AtomicUsize::new(0)));
    let seen = Arc::clone(&most);
    let server = serve(move |_, _, stream| {
        seen.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(50));
        // Before the answer: the client may ask for the next file as soon as it has this one.
        now.fetch_sub(1, Ordering::SeqCst);
        send(stream, "200 OK", 12, HELLO.as_bytes());
    });
    let options = DownloadOptions {
        concurrency: 3,
        ..folders.options()
    };
    let items = (0..12)
        .map(|number| hello(folders.file(&format!("{number:02}.txt"))))
        .collect();
    let job = folders.start(client(&server), items, options);
    assert_eq!(job.wait().await.unwrap().files_downloaded, 12);
    assert_eq!(most.load(Ordering::SeqCst), 3);
    assert_eq!(folders.names().len(), 12);
}

#[tokio::test]
async fn one_destination_is_downloaded_once_and_has_one_hash() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let dest = folders.file("hello.txt");
    let twice = vec![hello(dest.clone()), hello(dest.clone())];
    let (result, _) = folders.run(&server.uri(), twice).await;
    assert_eq!(result.unwrap().files_checked, 1);

    let clash = vec![
        hello(dest.clone()),
        hello(dest).hash(sha1(DIGITS_2000_SHA1)),
    ];
    let (result, _) = folders.run(&server.uri(), clash).await;
    assert_eq!(result.unwrap_err().kind(), ErrorKind::Other);
}

#[tokio::test]
async fn two_big_files_with_the_same_bytes_do_not_share_a_partial_download() {
    let folders = Folders::new();
    // Both downloads run at the same time: each answer waits for the other's request.
    let both = std::sync::Barrier::new(2);
    let server = serve(move |_, _, stream| {
        both.wait();
        send(stream, "200 OK", 2000, &digits(2000));
    });
    let items = vec![big(folders.file("one")), big(folders.file("two"))];
    let (result, _) = folders.run(&server, items).await;
    assert_eq!(result.unwrap().bytes_downloaded, 4000);
    for name in ["one", "two"] {
        assert_eq!(fs::read(folders.file(name)).unwrap(), digits(2000));
    }
}

#[tokio::test]
async fn partial_downloads_go_after_a_week() {
    let folders = Folders::new();
    let partial = folders.paths.cache_partial();
    fs::create_dir_all(&partial).unwrap();
    for (name, days) in [("old.part", 8), ("recent.part", 6)] {
        let file = File::create(partial.join(name)).unwrap();
        let age = Duration::from_secs(days * 24 * 60 * 60);
        file.set_modified(SystemTime::now() - age).unwrap();
    }
    let (result, _) = folders.run("http://127.0.0.1:1", Vec::new()).await;
    assert_eq!(result.unwrap(), DownloadReport::default());
    assert_eq!(names_in(&partial), ["recent.part"]);
}

/// `/dev/shm` is memory, so its files can't be renamed to a folder on the disk.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_partial_download_on_another_disk_is_copied_into_place() {
    let mut folders = Folders::new();
    let cache = tempfile::tempdir_in("/dev/shm").unwrap();
    folders.paths.cache = cache.path().to_owned();
    let server = MockServer::start().await;
    mount(&server, "big", 1, ok(digits(2000))).await;
    let dest = folders.file("big");
    let (result, _) = folders.run(&server.uri(), vec![big(dest.clone())]).await;
    result.unwrap();
    assert_eq!(fs::read(&dest).unwrap(), digits(2000));
    assert_eq!(folders.names(), ["big"]);
    assert!(names_in(&folders.paths.cache_partial()).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn an_executable_file_gets_its_mode_even_when_it_was_there() {
    use std::os::unix::fs::PermissionsExt;

    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let dest = folders.file("java");
    let mode = || fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
    let item = hello(dest.clone()).executable(true);
    let (result, _) = folders.run(&server.uri(), vec![item.clone()]).await;
    assert_eq!(result.unwrap().files_downloaded, 1);
    assert_eq!(mode(), 0o755);

    fs::set_permissions(&dest, fs::Permissions::from_mode(0o600)).unwrap();
    let (result, _) = folders.run(&server.uri(), vec![item]).await;
    assert_eq!(result.unwrap().files_downloaded, 0);
    assert_eq!(mode(), 0o755);
}

/// The file as every installation that wants it asks for it.
fn shared(dest: PathBuf) -> DownloadItem {
    let hash = Hash::from_hex(HELLO_SHA512).unwrap();
    hello(dest).hash(hash).use_files_cache(true)
}

#[tokio::test]
async fn a_file_that_two_places_want_is_downloaded_once() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let (first, second) = (folders.file("first.jar"), folders.file("second.jar"));
    let (result, _) = folders
        .run(&server.uri(), vec![shared(first.clone())])
        .await;
    assert_eq!(result.unwrap().files_downloaded, 1);
    let kept = format!("sha512/87/{HELLO_SHA512}");
    let kept = folders.paths.cache_files().join(kept);
    assert_eq!(fs::read_to_string(&kept).unwrap(), HELLO);

    // The first is gone by then: the file isn't its installation's.
    fs::remove_file(&first).unwrap();
    let (result, progress) = folders
        .run(&server.uri(), vec![shared(second.clone())])
        .await;
    assert_eq!(result.unwrap().bytes_downloaded, 0);
    assert_eq!((progress.files_done, progress.files_total), (1, 1));
    assert_eq!((progress.bytes_done, progress.bytes_total), (12, 12));
    assert_eq!(fs::read_to_string(&second).unwrap(), HELLO);
    assert_eq!(folders.names(), ["second.jar"]);
}

#[tokio::test]
async fn a_cached_file_that_changed_is_downloaded_again() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 2, ok(HELLO)).await;
    let (first, second) = (folders.file("first.jar"), folders.file("second.jar"));
    let (result, _) = folders.run(&server.uri(), vec![shared(first)]).await;
    result.unwrap();
    let kept = folders.paths.cache_files().join("sha512/87");
    fs::write(kept.join(HELLO_SHA512), "hello, wurld").unwrap();
    let (result, _) = folders
        .run(&server.uri(), vec![shared(second.clone())])
        .await;
    assert_eq!(result.unwrap().files_downloaded, 1);
    assert_eq!(fs::read_to_string(&second).unwrap(), HELLO);
    let mended = fs::read_to_string(kept.join(HELLO_SHA512)).unwrap();
    assert_eq!(mended, HELLO);
}

#[tokio::test]
async fn only_whole_files_that_ask_for_it_are_kept() {
    let folders = Folders::new();
    let server = MockServer::start().await;
    mount(&server, "hello", 1, ok(HELLO)).await;
    let (result, _) = folders
        .run(&server.uri(), vec![hello(folders.file("library.jar"))])
        .await;
    result.unwrap();
    mount(&server, "hello", 2, ok("hello, wurld")).await;
    let damaged = shared(folders.file("mod.jar"));
    let (result, _) = folders.run(&server.uri(), vec![damaged]).await;
    assert_eq!(result.unwrap_err().kind(), ErrorKind::Corrupted);
    let cache = folders.paths.cache_files();
    assert!(!cache.exists() || names_in(&cache).is_empty());
}

#[tokio::test]
async fn a_cancelled_download_keeps_nothing_for_others() {
    let folders = Folders::new();
    let server = serve(|_, _, stream| {
        send(stream, "200 OK", 600_000, &digits(400_000));
        stall();
    });
    let item = huge(folders.file("mod.jar")).use_files_cache(true);
    let mut job = folders.start(client(&server), vec![item], folders.options());
    job.progress
        .wait_for(|progress| progress.bytes_done == 400_000)
        .await
        .unwrap();
    job.cancel.cancel();
    assert_eq!(job.wait().await.unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(folders.names(), [""; 0]);
    let cache = folders.paths.cache_files();
    assert!(!cache.exists() || names_in(&cache).is_empty());
}
