use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

struct Server {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start(token: fn(usize) -> (u16, String)) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&requests);
        let issued = AtomicUsize::new(0);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut head).unwrap() == 0 {
                        break;
                    }
                }
                let length = head
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, value)| value.trim().parse().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let (status, answer) = if head.starts_with("POST /token ") {
                    token(issued.fetch_add(1, Ordering::SeqCst) + 1)
                } else {
                    (200, "ok".to_string())
                };
                record.lock().unwrap().push(head);
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
        });
        Server { base, requests }
    }

    fn count(&self, prefix: &str) -> usize {
        let requests = self.requests.lock().unwrap();
        requests.iter().filter(|r| r.starts_with(prefix)).count()
    }
}

fn long_lived(n: usize) -> (u16, String) {
    let token = json!({ "access_token": format!("SECRET-A{n}"), "token_type": "bearer", "expires_in": 3600 });
    (200, token.to_string())
}

fn expiring_with_refresh_token(n: usize) -> (u16, String) {
    let token = json!({ "access_token": format!("SECRET-A{n}"), "token_type": "bearer", "expires_in": 1, "refresh_token": "SECRET-R" });
    (200, token.to_string())
}

fn only_the_first(n: usize) -> (u16, String) {
    if n == 1 {
        long_lived(n)
    } else {
        (500, "{}".to_string())
    }
}

struct Home(PathBuf);

impl Home {
    fn new(profile: &str) -> Home {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurl-session-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("config/profiles")).unwrap();
        let file = dir.join("config/profiles/dev.toml");
        fs::write(&file, profile).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        }
        Home(dir)
    }

    fn client_credentials(server: &Server) -> Home {
        Home::new(&format!(
            "grant_type = \"client_credentials\"\nclient_id = \"abc\"\nclient_secret = \"SECRET-S\"\nscopes = \"read\"\nauth_server_token_endpoint = \"{}/token\"\n",
            server.base
        ))
    }

    fn authorization_code(server: &Server) -> Home {
        Home::new(&format!(
            "grant_type = \"authorization_code\"\nclient_id = \"abc\"\nclient_secret = {{ env = \"AURL_TEST_UNSET\" }}\nscopes = \"read\"\nredirect = \"http://127.0.0.1:0/callback\"\nauth_server_auth_endpoint = \"{0}/authorize\"\nauth_server_token_endpoint = \"{0}/token\"\n",
            server.base
        ))
    }

    fn token_file(&self) -> PathBuf {
        self.0.join("state/token/dev.json")
    }

    fn run(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_aurl"))
            .args(args)
            .env("AURL_CONFIG_DIR", self.0.join("config"))
            .env("AURL_STATE_DIR", self.0.join("state"))
            .env_remove("AURL_TEST_UNSET")
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .output()
            .unwrap();
        let run = Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        };
        if args
            .first()
            .is_some_and(|a| ["login", "logout", "status"].contains(a))
        {
            for text in [&run.stdout, &run.stderr] {
                assert!(!text.contains("SECRET-"), "{args:?}: {text}");
            }
        }
        run
    }

    fn status(&self) -> (Option<i32>, Value) {
        let run = self.run(&["status", "dev", "--json"]);
        (run.code, serde_json::from_str(&run.stdout).unwrap())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn request(server: &Server) -> String {
    format!("{}/api", server.base)
}

#[test]
fn status_without_a_token_requests_nothing() {
    let server = Server::start(long_lived);
    let home = Home::client_credentials(&server);

    let (code, status) = home.status();

    assert_eq!(code, Some(0));
    assert_eq!(
        status,
        json!({ "profile": "dev", "grant": "client_credentials", "state": "none", "refresh_token": false, "sign_in_needed": false })
    );
    assert_eq!(server.count("POST /token"), 0);
}

#[test]
fn status_says_when_a_person_must_sign_in_without_reading_secrets() {
    let server = Server::start(long_lived);
    let home = Home::authorization_code(&server);

    let (code, status) = home.status();

    assert_eq!(code, Some(3));
    assert_eq!(status["state"], "none");
    assert_eq!(status["sign_in_needed"], true);
    let plain = home.run(&["status", "dev"]);
    assert_eq!(plain.code, Some(3));
    assert!(plain.stdout.contains("aurl login dev"), "{}", plain.stdout);
}

#[test]
fn a_request_that_needs_a_sign_in_points_to_login() {
    let server = Server::start(long_lived);
    let home = Home::authorization_code(&server);

    let run = home.run(&[
        "-p",
        "dev",
        "--non-interactive",
        "--json",
        &request(&server),
    ]);

    assert_eq!(run.code, Some(3));
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(out["error"]["code"], "auth_required");
    for text in [&out["error"]["message"], &out["error"]["next"]] {
        assert!(text.as_str().unwrap().contains("aurl login dev"), "{text}");
    }
}

#[test]
fn login_caches_a_token_that_requests_use() {
    let server = Server::start(long_lived);
    let home = Home::client_credentials(&server);

    let login = home.run(&["login", "dev", "-v"]);

    assert_eq!(login.code, Some(0), "{}", login.stderr);
    assert!(login.stdout.contains("token: valid"), "{}", login.stdout);
    let (_, status) = home.status();
    assert_eq!(status["state"], "valid");
    let expires_in = status["expires_in"].as_u64().unwrap();
    assert!((3500..=3600).contains(&expires_in), "{expires_in}");

    let sent = home.run(&["-p", "dev", &request(&server)]);

    assert_eq!(sent.code, Some(0), "{}", sent.stderr);
    assert_eq!(server.count("POST /token"), 1);
}

#[test]
fn login_replaces_a_valid_token() {
    let server = Server::start(long_lived);
    let home = Home::client_credentials(&server);

    for _ in 0..2 {
        assert_eq!(home.run(&["login", "-p", "dev"]).code, Some(0));
    }

    assert_eq!(server.count("POST /token"), 2);
    let cached = fs::read_to_string(home.token_file()).unwrap();
    assert!(cached.contains("SECRET-A2"), "{cached}");
}

#[test]
fn a_failed_login_keeps_the_cached_token() {
    let server = Server::start(only_the_first);
    let home = Home::client_credentials(&server);
    assert_eq!(home.run(&["login", "dev"]).code, Some(0));

    let failed = home.run(&["login", "dev", "--json"]);

    assert_eq!(failed.code, Some(1));
    assert!(failed.stdout.contains("oauth_failed"), "{}", failed.stdout);
    assert_eq!(home.status().1["state"], "valid");
}

#[test]
fn status_shows_an_expired_token_that_can_be_refreshed() {
    let server = Server::start(expiring_with_refresh_token);
    let home = Home::client_credentials(&server);
    assert_eq!(home.run(&["login", "dev"]).code, Some(0));

    let (code, status) = home.status();

    assert_eq!(code, Some(0));
    assert_eq!(status["state"], "expired");
    assert_eq!(status["refresh_token"], true);
    assert_eq!(status["sign_in_needed"], false);
    assert!(status.get("expires_in").is_none());
    assert_eq!(server.count("POST /token"), 1);
}

#[test]
fn logout_removes_the_cached_token_even_when_the_profile_is_broken() {
    let server = Server::start(long_lived);
    let home = Home::client_credentials(&server);
    assert_eq!(home.run(&["login", "dev"]).code, Some(0));
    fs::write(home.0.join("config/profiles/dev.toml"), "not toml [").unwrap();

    let logout = home.run(&["logout", "dev", "--json"]);

    assert_eq!(logout.code, Some(0), "{}", logout.stderr);
    let out: Value = serde_json::from_str(&logout.stdout).unwrap();
    assert_eq!(out, json!({ "profile": "dev", "removed": true }));
    assert!(!home.token_file().exists());

    let again = home.run(&["logout", "dev", "--json"]);

    assert_eq!(again.code, Some(0));
    assert!(
        again.stdout.contains("\"removed\":false"),
        "{}",
        again.stdout
    );
}

#[test]
fn an_unknown_or_unsafe_profile_name_is_an_error() {
    let server = Server::start(long_lived);
    let home = Home::client_credentials(&server);
    let outside = home.0.join("state/outside.json");
    fs::create_dir_all(home.0.join("state/token")).unwrap();
    fs::write(&outside, "{}").unwrap();

    for command in ["login", "logout", "status"] {
        for name in ["nope", "../outside"] {
            let run = home.run(&[command, name]);
            assert_eq!(run.code, Some(1), "{command} {name}: {}", run.stderr);
        }
    }
    assert!(outside.exists());
    assert_eq!(server.count("POST /token"), 0);
}

#[test]
fn the_profile_is_given_once() {
    let server = Server::start(long_lived);
    let home = Home::client_credentials(&server);

    let run = home.run(&["status", "dev", "-p", "dev"]);

    assert_eq!(run.code, Some(2), "{}", run.stderr);
}
