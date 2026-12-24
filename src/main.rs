// Release builds open no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod tray;

#[cfg(windows)]
fn main() {
    tray::main();
}

/// Other systems have no tray icon here. This is for trying out the uploader.
#[cfg(not(windows))]
fn main() {
    use std::{env, path::PathBuf, process::exit, sync::mpsc::channel, time::Duration};
    use tyr_coach_uploader::{invite::Invite, worker};

    let mut words = env::args().skip(1);
    let (Some(folder), Some(invite)) = (words.next(), words.next()) else {
        eprintln!("Usage: tyr-coach-uploader <replay folder> <invite>");
        exit(1);
    };
    let Some(invite) = Invite::parse(&invite) else {
        eprintln!("This is not an invite. It looks like https://server/#key");
        exit(1);
    };
    let (invites, inbox) = channel();
    let _ = invites.send(Some(invite));
    worker::run(
        PathBuf::from(folder),
        Duration::from_secs(5),
        inbox,
        |news| println!("{news:?}"),
    );
}
