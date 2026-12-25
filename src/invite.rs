use std::fmt;
use std::net::Ipv4Addr;
use ureq::http::Uri;

/// Where replays go, and the key that proves they may.
#[derive(Clone, PartialEq)]
pub struct Invite {
    server: String,
    key: String,
}

impl Invite {
    /// Reads `https://server/#key`. The key comes after `#`, because browsers
    /// never send that part anywhere.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, key) = text.trim().split_once('#')?;
        Self::new(address, key)
    }

    pub fn new(address: &str, key: &str) -> Option<Self> {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.~".contains(c);
        if !(8..=200).contains(&key.len()) || !key.chars().all(plain) {
            return None;
        }
        let server = server_address(address)?;
        let key = key.to_owned();
        Some(Self { server, key })
    }

    pub fn server(&self) -> &str {
        &self.server
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    /// The server without `https://`, for people.
    pub fn host(&self) -> &str {
        self.server.split_once("://").map_or("", |(_, host)| host)
    }
}

// Never the key.
impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Invite({})", self.server)
    }
}

/// The server of an invite, or nothing when it is not safe.
fn server_address(text: &str) -> Option<String> {
    let uri: Uri = text.parse().ok()?;
    if !safe(&uri) || uri.path() != "/" || uri.query().is_some() {
        return None;
    }
    Some(format!("{}://{}", uri.scheme_str()?, uri.authority()?))
}

/// Whether files may go there. Plain HTTP only inside the own network.
pub(crate) fn safe(uri: &Uri) -> bool {
    let (Some(authority), Some(host)) = (uri.authority(), uri.host()) else {
        return false;
    };
    if host.is_empty() || authority.as_str().contains('@') {
        return false;
    }
    let own = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<Ipv4Addr>()
            .is_ok_and(|ip| ip.is_private() || ip.is_loopback());
    match uri.scheme_str() {
        Some("https") => true,
        Some("http") => own,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "1234-abcd";

    #[test]
    fn reads_an_invite() {
        let invite = Invite::parse(" https://coach.example/#1234-abcd\r\n").unwrap();
        assert_eq!(invite.server(), "https://coach.example");
        assert_eq!(invite.key(), KEY);
        assert_eq!(invite.host(), "coach.example");
        assert!(!format!("{invite:?}").contains(KEY));
    }

    #[test]
    fn plain_http_stays_at_home() {
        for ok in [
            "http://localhost:8787",
            "http://127.0.0.1:8787/",
            "http://10.1.2.3",
            "http://172.16.0.1",
            "http://192.168.1.5:8787",
            "https://8.8.8.8",
        ] {
            assert!(Invite::new(ok, KEY).is_some(), "{ok}");
        }
        for bad in [
            "http://coach.example",
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://192.168.1.5.example.com",
            "http://localhost.example.com",
            "http://127.0.0.1@example.com",
            "https://me:secret@coach.example",
            "https://coach.example/path",
            "https://coach.example/?a=b",
            "ftp://coach.example",
            "coach.example",
            "/",
            "",
        ] {
            assert!(Invite::new(bad, KEY).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_key_cannot_change_the_request() {
        for bad in ["", "short", "has space-1", "line\r\nbreak: 1", "pål-123456"] {
            assert!(Invite::new("https://coach.example", bad).is_none(), "{bad}");
        }
        assert!(Invite::parse("https://coach.example/").is_none());
    }
}
