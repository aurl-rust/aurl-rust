use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use reqwest::Client;
use reqwest::redirect::Policy;

use crate::request::Clients;

pub type ReceivedRequests = Arc<Mutex<Vec<String>>>;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(label: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!(
            "aurl-test-{}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed),
            label
        ));
        let _ = fs::remove_dir_all(&dir);
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn bind() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let port = listener.local_addr().expect("local addr").port();
    (listener, format!("http://127.0.0.1:{}", port))
}

pub struct Reply {
    status: u16,
    location: Option<String>,
    body: String,
}

impl Reply {
    pub fn ok(body: &str) -> Reply {
        Reply {
            status: 200,
            location: None,
            body: body.to_string(),
        }
    }

    pub fn with_status(status: u16, body: &str) -> Reply {
        Reply {
            status,
            location: None,
            body: body.to_string(),
        }
    }

    pub fn status(status: u16) -> Reply {
        Reply {
            status,
            location: None,
            body: String::new(),
        }
    }

    pub fn redirect(status: u16, location: &str) -> Reply {
        Reply {
            status,
            location: Some(location.to_string()),
            body: String::new(),
        }
    }
}

pub fn serve(listener: TcpListener, routes: Vec<(String, u16, String)>) -> ReceivedRequests {
    serve_with(listener, move |request| {
        let path = request.split_whitespace().nth(1).unwrap_or("/");
        let (status, body) = routes
            .iter()
            .find(|(p, _, _)| p == path)
            .map(|(_, s, b)| (*s, b.clone()))
            .unwrap_or((404, "not found".to_string()));
        Reply {
            status,
            location: None,
            body,
        }
    })
}

pub fn serve_with(
    listener: TcpListener,
    answer: impl Fn(&str) -> Reply + Send + 'static,
) -> ReceivedRequests {
    let received = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&received);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let request = read_request(&mut stream);
            if let Ok(mut log) = record.lock() {
                log.push(request.clone());
            }
            let reply = answer(&request);
            let location = reply
                .location
                .map(|l| format!("Location: {}\r\n", l))
                .unwrap_or_default();
            let response = format!(
                "HTTP/1.1 {} X\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.status,
                location,
                reply.body.len(),
                reply.body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    received
}

fn read_request(stream: &mut impl Read) -> String {
    let mut received = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        received.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&received);
        let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse().ok())
                .unwrap_or(0);
            body.len() >= length
        });
        if n == 0 || complete {
            return text.into_owned();
        }
    }
}

pub fn client() -> Client {
    Client::builder()
        .no_proxy()
        .build()
        .expect("build a client")
}

pub fn clients() -> Clients {
    Clients {
        internal: client(),
        api: Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .expect("build a client"),
    }
}
