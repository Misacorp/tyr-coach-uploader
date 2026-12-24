//! Looks at the folder again and again, away from the tray icon.

use crate::invite::Invite;
use crate::uploader::{Event, Trouble, Uploader};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    NotConnected,
    /// Tyr has not saved a replay yet.
    NoFolder,
    Watching,
    /// The server cannot be reached. The next try comes after this long.
    Waiting(Duration),
    KeyRefused,
}

#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Status(Status),
    Event(Event),
}

/// Runs until the sender of `invites` is gone. Each one replaces the last.
pub fn run(
    folder: PathBuf,
    pause: Duration,
    invites: Receiver<Option<Invite>>,
    mut tell: impl FnMut(News),
) {
    let mut uploader: Option<Uploader> = None;
    let mut delay = pause;
    tell(News::Status(Status::NotConnected));
    loop {
        let next = match &uploader {
            Some(_) => invites.recv_timeout(delay),
            None => invites.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(invite) => {
                uploader = invite.map(|invite| Uploader::new(invite, folder.clone()));
                delay = pause;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(current) = &mut uploader else {
            tell(News::Status(Status::NotConnected));
            continue;
        };
        let status = match current.look(&mut |event| tell(News::Event(event))) {
            Ok(()) => {
                delay = pause;
                Status::Watching
            }
            Err(Trouble::NoFolder) => {
                delay = pause;
                Status::NoFolder
            }
            Err(Trouble::Unavailable) => {
                delay = (delay * 2).min(LONGEST);
                Status::Waiting(delay)
            }
            Err(Trouble::KeyRefused) => {
                uploader = None;
                Status::KeyRefused
            }
        };
        tell(News::Status(status));
    }
}
