//! Runs the uploader against a real server on this computer. All replays are made up.

#[path = "../examples/receiver.rs"]
mod receiver;

use receiver::{Seen, serve};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use std::{env, fs, process, thread};
use tyr_coach_uploader::invite::Invite;
use tyr_coach_uploader::uploader::{Event, Trouble, Uploader};
use tyr_coach_uploader::worker::{self, News, Status};

const KEY: &str = "test-key-1";

fn replay(content: &[u8], live: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [0x1ca2_e27f_u32, 7, 0, 0, 0, 0, 0, live] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(content);
    bytes
}

struct Home {
    folder: PathBuf,
    server: String,
    seen: Arc<Mutex<Seen>>,
}
impl Home {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = env::temp_dir().join(format!("uploader-test-{}-{count}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Seen::default()));
        serve(listener, KEY, seen.clone());
        Self {
            folder,
            server,
            seen,
        }
    }
    /// Files that were written later are newer, also on coarse clocks.
    fn put(&self, name: &str, bytes: &[u8], age: u64) {
        let path = self.folder.join(name);
        fs::write(&path, bytes).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }
    fn uploader(&self, key: &str) -> Uploader {
        Uploader::new(Invite::new(&self.server, key).unwrap(), self.folder.clone())
    }
    fn requests(&self) -> Vec<(String, u16)> {
        std::mem::take(&mut self.seen.lock().unwrap().requests)
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn look(uploader: &mut Uploader) -> Result<Vec<Event>, Trouble> {
    let mut events = Vec::new();
    uploader.look(&mut |event| events.push(event))?;
    Ok(events)
}
fn asked(list: &[(&str, u16)]) -> Vec<(String, u16)> {
    list.iter().map(|(m, s)| (m.to_string(), *s)).collect()
}

#[test]
fn sends_each_match_once_and_the_oldest_first() {
    let home = Home::new();
    home.put("TyrReplay1.replay", &replay(b"new", 0), 10);
    home.put("TyrReplay2.REPLAY", &replay(b"old", 0), 90);
    home.put("notes.txt", b"private", 90);
    let mut uploader = home.uploader(KEY);
    // The first look only remembers how the files are.
    assert_eq!(look(&mut uploader).unwrap(), []);
    assert_eq!(home.requests(), []);
    assert_eq!(
        look(&mut uploader).unwrap(),
        [
            Event::Uploaded("TyrReplay2.REPLAY".into()),
            Event::Uploaded("TyrReplay1.replay".into())
        ]
    );
    assert_eq!(home.seen.lock().unwrap().saved.len(), 2);
    home.requests();
    look(&mut uploader).unwrap();
    assert_eq!(home.requests(), []);

    // The game moves matches to other names. Same content, nothing to send.
    home.put("TyrReplay3.replay", &replay(b"old", 0), 5);
    // The game reuses a name for another match.
    home.put("TyrReplay1.replay", &replay(b"newest", 0), 1);
    look(&mut uploader).unwrap();
    assert_eq!(
        look(&mut uploader).unwrap(),
        [Event::Uploaded("TyrReplay1.replay".into())]
    );
    assert_eq!(
        home.requests(),
        asked(&[("POST", 405), ("HEAD", 404), ("PUT", 201)])
    );

    // After a restart it asks, but sends nothing again.
    let mut again = home.uploader(KEY);
    look(&mut again).unwrap();
    look(&mut again).unwrap();
    assert_eq!(
        home.requests(),
        asked(&[("POST", 405), ("HEAD", 200), ("POST", 405), ("HEAD", 200)])
    );
}

#[test]
fn a_file_goes_to_storage_without_the_key() {
    let (home, other) = (Home::new(), Home::new());
    home.seen.lock().unwrap().storage = Some(other.server.clone());
    let one = replay(b"one", 0);
    home.put("a.replay", &one, 20);
    let mut uploader = home.uploader(KEY);
    look(&mut uploader).unwrap();
    assert_eq!(
        look(&mut uploader).unwrap(),
        [Event::Uploaded("a.replay".into())]
    );
    assert_eq!(home.requests(), asked(&[("POST", 200)]));
    // Storage answers 403 to any key, also to one the server asks for.
    assert_eq!(other.requests(), asked(&[("PUT", 200)]));
    assert_eq!(other.seen.lock().unwrap().saved.values().next(), Some(&one));

    // Storage has it, and the server does not know that yet.
    let mut again = home.uploader(KEY);
    look(&mut again).unwrap();
    assert_eq!(look(&mut again).unwrap(), [Event::Known("a.replay".into())]);
    assert_eq!(home.requests(), asked(&[("POST", 200)]));
    // The server knows it.
    let saved = other.seen.lock().unwrap().saved.clone();
    home.seen.lock().unwrap().saved = saved;
    let mut third = home.uploader(KEY);
    look(&mut third).unwrap();
    assert_eq!(look(&mut third).unwrap(), [Event::Known("a.replay".into())]);
    assert_eq!(home.requests(), asked(&[("POST", 204)]));
}

#[test]
fn trouble_in_storage_is_tried_again() {
    let (home, other) = (Home::new(), Home::new());
    home.put("a.replay", &replay(b"one", 0), 20);
    let mut uploader = home.uploader(KEY);
    look(&mut uploader).unwrap();
    // Places where no file may go.
    for bad in [
        "http://storage.example",
        "https://me@storage.example",
        "ftp://127.0.0.1",
        "",
        "\"",
    ] {
        home.seen.lock().unwrap().storage = Some(bad.into());
        assert!(matches!(look(&mut uploader), Err(Trouble::Unavailable)));
    }
    home.seen.lock().unwrap().storage = Some(other.server.clone());
    // An address that is too old gives 403. The key is still fine.
    for status in [302, 400, 403, 500, 503] {
        other.seen.lock().unwrap().always = Some((status, home.server.clone()));
        assert!(matches!(look(&mut uploader), Err(Trouble::Unavailable)));
    }
    other.seen.lock().unwrap().always = None;
    assert_eq!(look(&mut uploader).unwrap().len(), 1);
}

#[test]
fn waits_for_a_match_to_end() {
    let home = Home::new();
    let mut uploader = home.uploader(KEY);
    home.put("a.replay", &replay(b"half", 1), 20);
    for _ in 0..3 {
        assert_eq!(look(&mut uploader).unwrap(), []);
    }
    home.put("a.replay", &replay(b"half and more", 0), 10);
    assert_eq!(look(&mut uploader).unwrap(), []);
    assert_eq!(
        look(&mut uploader).unwrap(),
        [Event::Uploaded("a.replay".into())]
    );
}

#[test]
fn other_files_never_leave_the_computer() {
    let home = Home::new();
    home.put("a.replay", b"my diary", 20);
    let large = fs::File::create(home.folder.join("b.replay")).unwrap();
    large.set_len(64 * 1024 * 1024 + 1).unwrap();
    let mut uploader = home.uploader(KEY);
    look(&mut uploader).unwrap();
    assert_eq!(look(&mut uploader).unwrap().len(), 2);
    assert_eq!(look(&mut uploader).unwrap(), []);
    assert_eq!(home.requests(), []);
}

#[test]
fn a_wrong_key_stops_and_a_broken_server_is_tried_again() {
    let home = Home::new();
    home.put("a.replay", &replay(b"one", 0), 20);
    let mut wrong = home.uploader("wrong-key-1");
    look(&mut wrong).unwrap();
    assert!(matches!(look(&mut wrong), Err(Trouble::KeyRefused)));

    let mut uploader = home.uploader(KEY);
    look(&mut uploader).unwrap();
    for status in [500, 503, 429] {
        home.seen.lock().unwrap().always = Some((status, String::new()));
        assert!(matches!(look(&mut uploader), Err(Trouble::Unavailable)));
    }
    home.seen.lock().unwrap().always = None;
    assert_eq!(look(&mut uploader).unwrap().len(), 1);
}

#[test]
fn the_key_never_follows_a_redirect() {
    let (home, other) = (Home::new(), Home::new());
    home.put("a.replay", &replay(b"one", 0), 20);
    let mut uploader = home.uploader(KEY);
    look(&mut uploader).unwrap();
    for status in [301, 302, 307, 308] {
        home.seen.lock().unwrap().always = Some((status, other.server.clone() + "/"));
        assert!(matches!(look(&mut uploader), Err(Trouble::Unavailable)));
    }
    assert_eq!(other.requests(), []);
}

#[test]
fn a_refused_replay_is_not_sent_again() {
    let home = Home::new();
    home.put("a.replay", &replay(b"one", 0), 20);
    home.seen.lock().unwrap().always = Some((422, String::new()));
    let mut uploader = home.uploader(KEY);
    look(&mut uploader).unwrap();
    assert_eq!(
        look(&mut uploader).unwrap(),
        [Event::NotAccepted("a.replay".into(), 422)]
    );
    home.requests();
    look(&mut uploader).unwrap();
    assert_eq!(home.requests(), []);
}

#[test]
fn the_worker_waits_for_an_invite_a_folder_and_a_new_key() {
    let home = Home::new();
    let folder = home.folder.join("later");
    let (invites, inbox) = channel();
    let (out, news) = channel();
    let wait = Duration::from_millis(20);
    let place = folder.clone();
    let worker = thread::spawn(move || {
        worker::run(place, wait, inbox, |item| {
            let _ = out.send(item);
        })
    });
    let until = |wanted: News| {
        while news.recv_timeout(Duration::from_secs(20)).expect("news") != wanted {}
    };
    until(News::Status(Status::NotConnected));
    invites
        .send(Invite::new(&home.server, "wrong-key-1"))
        .unwrap();
    until(News::Status(Status::NoFolder));
    fs::create_dir(&folder).unwrap();
    until(News::Status(Status::Watching));
    fs::write(folder.join("a.replay"), replay(b"one", 0)).unwrap();
    until(News::Status(Status::KeyRefused));
    invites.send(Invite::new(&home.server, KEY)).unwrap();
    until(News::Event(Event::Uploaded("a.replay".into())));
    invites.send(None).unwrap();
    until(News::Status(Status::NotConnected));
    drop(invites);
    worker.join().unwrap();
}
