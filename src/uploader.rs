use crate::invite::Invite;
use crate::replay::{self, State};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

#[derive(Debug)]
pub enum Trouble {
    /// The server does not accept this key. Trying again cannot help.
    KeyRefused,
    /// Worth another try later.
    Unavailable,
    /// The replay folder is not there yet.
    NoFolder,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Uploaded(String),
    Known(String),
    NotAccepted(String, u16),
    NotAReplay(String),
}

/// How a file looks from outside: its size and when it last changed.
type Look = (u64, SystemTime);
fn look_of(seen: &Metadata) -> io::Result<Look> {
    Ok((seen.len(), seen.modified()?))
}

pub struct Uploader {
    invite: Invite,
    folder: PathBuf,
    agent: Agent,
    before: HashMap<OsString, Look>,
    /// Files that need nothing more, as they looked then.
    settled: HashMap<OsString, Look>,
    /// Contents the server has.
    there: HashSet<String>,
}

impl Uploader {
    pub fn new(invite: Invite, folder: PathBuf) -> Self {
        // The certificates and TLS of Windows itself.
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            // The key must never follow a redirect to somewhere else.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(20)))
            .user_agent(concat!("tyr-coach-uploader/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            invite,
            folder,
            agent,
            before: HashMap::new(),
            settled: HashMap::new(),
            there: HashSet::new(),
        }
    }

    /// Uploads what is complete and did not change since the last look.
    pub fn look(&mut self, say: &mut dyn FnMut(Event)) -> Result<(), Trouble> {
        let mut now = HashMap::new();
        for entry in fs::read_dir(&self.folder).map_err(|_| Trouble::NoFolder)? {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let replay = path
                .extension()
                .is_some_and(|end| end.eq_ignore_ascii_case("replay"));
            let Ok(seen) = fs::metadata(&path) else {
                continue;
            };
            if let (true, true, Ok(look)) = (replay, seen.is_file(), look_of(&seen)) {
                now.insert(entry.file_name(), look);
            }
        }
        self.settled
            .retain(|name, look| now.get(name) == Some(look));
        let mut steady: Vec<_> = now
            .iter()
            .filter(|(name, look)| self.before.get(*name) == Some(*look))
            .filter(|(name, _)| !self.settled.contains_key(*name))
            .map(|(name, look)| (name.clone(), *look))
            .collect();
        self.before = now;
        // The oldest is the next one the game deletes.
        steady.sort_by_key(|(_, (_, changed))| *changed);
        for (name, look) in steady {
            if self.settle(&name, look, say)? {
                self.settled.insert(name, look);
            }
        }
        Ok(())
    }

    /// False when the file has to be looked at again.
    fn settle(
        &mut self,
        name: &OsString,
        look: Look,
        say: &mut dyn FnMut(Event),
    ) -> Result<bool, Trouble> {
        let label = name.to_string_lossy().into_owned();
        if look.0 > replay::BYTE_LIMIT {
            say(Event::NotAReplay(label));
            return Ok(true);
        }
        // Moved, still locked by the game, or another match by now.
        let Some(bytes) = read_steady(&self.folder.join(name), look) else {
            return Ok(false);
        };
        match replay::state(&bytes) {
            State::Live => return Ok(true),
            State::Other => {
                say(Event::NotAReplay(label));
                return Ok(true);
            }
            State::Done => {}
        }
        let hash: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if self.there.contains(&hash) {
            return Ok(true);
        }
        let mut status = self.request(&hash, None)?;
        if status == 404 {
            status = self.request(&hash, Some(&bytes))?;
        }
        match status {
            201 => say(Event::Uploaded(label)),
            200 => say(Event::Known(label)),
            _ => {
                say(Event::NotAccepted(label, status));
                return Ok(true);
            }
        }
        self.there.insert(hash);
        Ok(true)
    }

    /// Asks whether the server knows this content, or sends it.
    fn request(&self, hash: &str, body: Option<&[u8]>) -> Result<u16, Trouble> {
        let url = format!("{}/replays/{hash}", self.invite.server());
        let key = format!("Bearer {}", self.invite.key());
        let answer = match body {
            None => self
                .agent
                .head(url)
                .header("authorization", key)
                .config()
                .timeout_global(Some(Duration::from_secs(20)))
                .build()
                .call(),
            Some(bytes) => self
                .agent
                .put(url)
                .header("authorization", key)
                .config()
                .timeout_global(Some(Duration::from_secs(300)))
                .build()
                .send(bytes),
        };
        match answer.map_err(|_| Trouble::Unavailable)?.status().as_u16() {
            401 | 403 => Err(Trouble::KeyRefused),
            300..=399 | 429 | 500.. => Err(Trouble::Unavailable),
            status => Ok(status),
        }
    }
}

fn read_steady(path: &Path, look: Look) -> Option<Vec<u8>> {
    let bytes = fs::read(path).ok()?;
    let after = look_of(&fs::metadata(path).ok()?).ok()?;
    (after == look && bytes.len() as u64 == look.0).then_some(bytes)
}
