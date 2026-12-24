use crate::invite::Invite;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

#[derive(Serialize, Deserialize)]
struct Saved {
    server: String,
    key: String,
}

/// `%LOCALAPPDATA%`, which only this Windows user can read.
fn local() -> PathBuf {
    env::var_os("LOCALAPPDATA").map_or_else(env::temp_dir, PathBuf::from)
}
pub fn file() -> PathBuf {
    local().join("Tyr Coach").join("uploader.json")
}
/// Where Tyr keeps its replays.
pub fn replays() -> PathBuf {
    local().join("Tyr").join("Saved").join("Demos")
}

pub fn load(file: &Path) -> Option<Invite> {
    let saved: Saved = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    Invite::new(&saved.server, &saved.key)
}

pub fn save(file: &Path, invite: &Invite) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let saved = Saved {
        server: invite.server().into(),
        key: invite.key().into(),
    };
    // Rename last, so the file is never half written.
    let part = file.with_extension("part");
    fs::write(&part, serde_json::to_vec(&saved)?)?;
    fs::rename(part, file)
}

pub fn forget(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_and_forgets_an_invite() {
        let folder = env::temp_dir().join(format!("uploader-settings-{}", std::process::id()));
        let file = folder.join("uploader.json");
        assert!(load(&file).is_none());
        let invite = Invite::parse("https://coach.example/#1234-abcd").unwrap();
        save(&file, &invite).unwrap();
        assert_eq!(load(&file), Some(invite));
        // An edited file cannot send the key over plain HTTP.
        fs::write(&file, r#"{"server":"http://a.example","key":"1234-abcd"}"#).unwrap();
        assert!(load(&file).is_none());
        forget(&file).unwrap();
        forget(&file).unwrap();
        assert!(!file.exists());
        fs::remove_dir(folder).unwrap();
    }
}
