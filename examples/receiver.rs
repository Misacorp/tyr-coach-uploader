//! The smallest server that understands the uploader. For tests only: it keeps
//! everything in memory and knows one key.
//!
//! `cargo run --example receiver -- 8787 1234-abcd`

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Default)]
pub struct Seen {
    pub saved: HashMap<String, Vec<u8>>,
    /// Method and answer, in order.
    pub requests: Vec<(String, u16)>,
    /// Answer every request with this instead, and where to go.
    pub always: Option<(u16, String)>,
}

pub fn serve(listener: TcpListener, key: &str, seen: Arc<Mutex<Seen>>) {
    let key = format!("Bearer {key}");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = answer(stream, &key, &seen);
        }
    });
}

fn answer(mut stream: TcpStream, key: &str, seen: &Mutex<Seen>) -> std::io::Result<()> {
    let mut from = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    from.read_line(&mut line)?;
    let mut words = line.split(' ');
    let method = words.next().unwrap_or("").to_owned();
    let hash = words
        .next()
        .and_then(|path| path.strip_prefix("/replays/"))
        .unwrap_or("")
        .to_owned();
    let (mut size, mut given) = (0, String::new());
    loop {
        let mut line = String::new();
        from.read_line(&mut line)?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => size = value.parse().unwrap_or(0),
            "authorization" => given = value.to_owned(),
            _ => {}
        }
    }
    let mut body = vec![0; size];
    from.read_exact(&mut body)?;

    let mut seen = seen.lock().unwrap();
    let mut location = String::new();
    let known = seen.saved.contains_key(&hash);
    let status = if let Some((status, to)) = &seen.always {
        location = format!("location: {to}\r\n");
        *status
    } else if given != key {
        401
    } else if known {
        200
    } else if method == "HEAD" {
        404
    } else if format!("{:x}", Sha256::digest(&body)) != hash {
        400
    } else {
        seen.saved.insert(hash, body);
        201
    };
    seen.requests.push((method, status));
    write!(
        stream,
        "HTTP/1.1 {status} Answer\r\n{location}content-length: 0\r\nconnection: close\r\n\r\n"
    )
}

#[allow(dead_code)]
fn main() {
    let mut words = std::env::args().skip(1);
    let (Some(port), Some(key)) = (words.next(), words.next()) else {
        eprintln!("Usage: receiver <port> <key>");
        std::process::exit(1);
    };
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("a free port");
    let seen = Arc::new(Mutex::new(Seen::default()));
    serve(listener, &key, seen.clone());
    let mut shown = 0;
    loop {
        thread::sleep(std::time::Duration::from_millis(200));
        let seen = seen.lock().unwrap();
        for (method, status) in &seen.requests[shown..] {
            println!("{method} {status}");
        }
        shown = seen.requests.len();
    }
}
