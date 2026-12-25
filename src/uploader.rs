use crate::invite::{Invite, safe};
use crate::replay::{self, State};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io};
use ureq::Agent;
use ureq::http::Uri;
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

/// Where the server wants one file, and what storage has to be told with it.
#[derive(Deserialize)]
struct Place {
    url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
}

enum Answer {
    Known,
    /// The server keeps files itself.
    Here,
    Elsewhere(Place),
    Refused(u16),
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
        let status = match self.ask(&hash, bytes.len())? {
            Answer::Known => 200,
            Answer::Refused(status) => status,
            Answer::Elsewhere(place) => self.store(&place, &bytes)?,
            Answer::Here => match self.request(&hash, None)? {
                404 => self.request(&hash, Some(&bytes))?,
                status => status,
            },
        };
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

    /// Asks whether the server wants this content, and where.
    fn ask(&self, hash: &str, size: usize) -> Result<Answer, Trouble> {
        let mut answer = self
            .agent
            .post(format!(
                "{}/replays/{hash}?size={size}",
                self.invite.server()
            ))
            .header("authorization", format!("Bearer {}", self.invite.key()))
            .config()
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .send_empty()
            .map_err(|_| Trouble::Unavailable)?;
        match checked(answer.status().as_u16())? {
            200 => answer
                .body_mut()
                .with_config()
                .limit(20_000)
                .read_to_vec()
                .ok()
                .and_then(|text| serde_json::from_slice(&text).ok())
                .map(Answer::Elsewhere)
                .ok_or(Trouble::Unavailable),
            204 => Ok(Answer::Known),
            // Such as the receiver on the computer of the owner.
            404 | 405 => Ok(Answer::Here),
            status => Ok(Answer::Refused(status)),
        }
    }

    /// Sends the file to storage, which never gets the key.
    fn store(&self, place: &Place, bytes: &[u8]) -> Result<u16, Trouble> {
        if !place.url.parse().is_ok_and(|uri: Uri| safe(&uri)) {
            return Err(Trouble::Unavailable);
        }
        let mut request = self.agent.put(&place.url);
        for (name, value) in &place.headers {
            // The server decides about its storage, and about nothing else.
            if name == "if-none-match" || name.starts_with("x-amz-") {
                request = request.header(name, value);
            }
        }
        let answer = request
            .config()
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .send(bytes)
            .map_err(|_| Trouble::Unavailable)?;
        match answer.status().as_u16() {
            200..=299 => Ok(201),
            // It is there already.
            412 => Ok(200),
            // Most likely too late. The next try gets a new address.
            _ => Err(Trouble::Unavailable),
        }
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
        checked(answer.map_err(|_| Trouble::Unavailable)?.status().as_u16())
    }
}

/// Sorts out the answers after which no file can be settled.
fn checked(status: u16) -> Result<u16, Trouble> {
    match status {
        401 | 403 => Err(Trouble::KeyRefused),
        300..=399 | 429 | 500.. => Err(Trouble::Unavailable),
        status => Ok(status),
    }
}

fn read_steady(path: &Path, look: Look) -> Option<Vec<u8>> {
    let bytes = fs::read(path).ok()?;
    let after = look_of(&fs::metadata(path).ok()?).ok()?;
    (after == look && bytes.len() as u64 == look.0).then_some(bytes)
}
