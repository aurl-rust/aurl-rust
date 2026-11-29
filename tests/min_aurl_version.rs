use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;

const RUNNING: &str = env!("CARGO_PKG_VERSION");
const TOO_OLD: &str = "requires aurl 999.0.0 or later (running ";

struct Server {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let metadata = format!(
            r#"{{"issuer":"{base}","token_endpoint":"{base}/token","authorization_endpoint":"{base}/authorize","grant_types_supported":["authorization_code","client_credentials"],"code_challenge_methods_supported":["S256"],"scopes_supported":["openid"]}}"#
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&requests);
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
                let answer = if head.starts_with("GET /.well-known/") {
                    metadata.clone()
                } else if head.starts_with("POST /token ") {
                    r#"{"access_token":"tok","token_type":"bearer","expires_in":3600}"#.to_string()
                } else {
                    "ok".to_string()
                };
                record.lock().unwrap().push(head);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
        });
        Server { base, requests }
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

struct Home(PathBuf);

impl Home {
    fn new(profile: &str) -> Home {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurl-min-version-{}-{}",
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

    fn profile(&self) -> String {
        fs::read_to_string(self.0.join("config/profiles/dev.toml")).unwrap()
    }

    fn marker(&self) -> PathBuf {
        self.0.join("secret-read")
    }

    fn run(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_aurl"))
            .args(args)
            .env("AURL_CONFIG_DIR", self.0.join("config"))
            .env("AURL_STATE_DIR", self.0.join("state"))
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost")
            .output()
            .unwrap();
        Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn profile(base: &str, min_aurl_version: &str, extra: &str) -> String {
    format!(
        "min_aurl_version = \"{min_aurl_version}\"\nauth_server = \"{base}\"\ngrant_type = \"client_credentials\"\nclient_id = \"abc\"\n{extra}\n"
    )
}

fn unreadable_rest(home_marker: &str) -> [String; 2] {
    [
        "client_secret = { vault = { path = \"x\" } }".to_string(),
        format!(
            "scopes = [\"a\", \"b\"]\nclient_secret = {{ cmd = [\"sh\", \"-c\", \"echo x > '{home_marker}'; echo s\"] }}"
        ),
    ]
}

fn with_unreadable_rest(server: &Server, check: impl Fn(&Home, &str)) {
    let probe = Home::new("");
    let marker = probe.marker().display().to_string();
    for extra in unreadable_rest(&marker) {
        let home = Home::new(&profile(&server.base, "999.0.0", &extra));
        let before = home.profile();
        let label = extra.lines().next().unwrap().to_string();
        check(&home, &label);
        assert_eq!(home.profile(), before, "{}", label);
        assert!(!probe.marker().exists(), "a secret was read: {}", label);
    }
    assert_eq!(server.count(), 0);
}

fn json_error(run: &Run) -> Value {
    serde_json::from_str::<Value>(&run.stdout).unwrap()["error"].clone()
}

#[test]
fn a_request_is_refused_with_the_version_before_any_other_key_is_read() {
    let server = Server::start();
    with_unreadable_rest(&server, |home, label| {
        let url = format!("{}/api", server.base);
        let run = home.run(&["-p", "dev", "--timeout", "5", &url]);
        assert_eq!(run.code, Some(1), "{}: {:?}", label, run);
        assert!(run.stderr.contains(TOO_OLD), "{}: {:?}", label, run);

        let run = home.run(&["-p", "dev", "--timeout", "5", "--json", &url]);
        assert_eq!(run.code, Some(1), "{}: {:?}", label, run);
        let error = json_error(&run);
        assert_eq!(error["code"], "aurl_too_old", "{}: {:?}", label, run);
        assert!(error["message"].as_str().unwrap().contains(TOO_OLD));
        assert!(
            error["next"].as_str().unwrap().contains("999.0.0"),
            "{}: {:?}",
            label,
            run
        );
    });
}

#[test]
fn validate_is_refused_with_the_version_before_any_other_key_is_read() {
    let server = Server::start();
    with_unreadable_rest(&server, |home, label| {
        let run = home.run(&["profile", "validate", "dev", "--timeout", "5"]);
        assert_eq!(run.code, Some(1), "{}: {:?}", label, run);
        assert!(run.stderr.contains(TOO_OLD), "{}: {:?}", label, run);
    });
}

#[test]
fn doctor_fails_the_version_check_and_stops_even_when_other_keys_can_not_be_read() {
    let server = Server::start();
    with_unreadable_rest(&server, |home, label| {
        let run = home.run(&["profile", "doctor", "dev", "--timeout", "5"]);
        assert_eq!(run.code, Some(1), "{}: {:?}", label, run);
        let failed: Vec<&str> = run
            .stdout
            .lines()
            .filter(|l| l.starts_with("[fail]"))
            .collect();
        assert_eq!(failed.len(), 1, "{}: {:?}", label, run);
        assert!(
            failed[0].starts_with("[fail] aurl version: ") && failed[0].contains(TOO_OLD),
            "{}: {:?}",
            label,
            run
        );
        assert!(!run.stdout.contains("endpoints"), "{}: {:?}", label, run);
    });
}

#[test]
fn show_says_the_profile_is_unsupported_even_when_other_keys_can_not_be_read() {
    let server = Server::start();
    with_unreadable_rest(&server, |home, label| {
        let run = home.run(&["profile", "show", "dev"]);
        assert_eq!(run.code, Some(0), "{}: {:?}", label, run);
        assert!(
            run.stdout.contains("min_aurl_version = \"999.0.0\""),
            "{}: {:?}",
            label,
            run
        );
        assert!(
            run.stdout
                .lines()
                .any(|l| l.starts_with("# unsupported: ") && l.contains(TOO_OLD)),
            "{}: {:?}",
            label,
            run
        );

        let run = home.run(&["profile", "show", "dev", "--json"]);
        assert_eq!(run.code, Some(0), "{}: {:?}", label, run);
        let shown: Value = serde_json::from_str(&run.stdout).unwrap();
        assert_eq!(shown["settings"]["min_aurl_version"], "999.0.0");
        assert!(shown["unsupported"].as_str().unwrap().contains(TOO_OLD));
    });
}

#[test]
fn init_does_not_rewrite_a_profile_for_a_newer_aurl_nor_fetch_the_metadata() {
    let server = Server::start();
    with_unreadable_rest(&server, |home, label| {
        let args = [
            "init",
            "--auth-server",
            &server.base,
            "--client-id",
            "new",
            "-p",
            "dev",
            "--timeout",
            "5",
        ];
        let run = home.run(&args);
        assert_eq!(run.code, Some(1), "{}: {:?}", label, run);
        assert!(run.stderr.contains(TOO_OLD), "{}: {:?}", label, run);
    });
    let home = Home::new(&profile(&server.base, "999.0.0", "scopes = \"read\""));
    let before = home.profile();
    let run = home.run(&["init", "--auth-server", &server.base, "-p", "dev"]);
    assert_eq!(run.code, Some(1), "{:?}", run);
    assert!(run.stderr.contains(TOO_OLD), "{:?}", run);
    assert_eq!(home.profile(), before);
    assert_eq!(server.count(), 0);
}

#[test]
fn logout_and_list_do_not_read_the_version() {
    let server = Server::start();
    with_unreadable_rest(&server, |home, label| {
        let run = home.run(&["logout", "dev"]);
        assert_eq!(run.code, Some(0), "{}: {:?}", label, run);
        let run = home.run(&["profile", "list"]);
        assert_eq!(run.code, Some(0), "{}: {:?}", label, run);
        assert_eq!(run.stdout.trim(), "dev");
    });
}

#[test]
fn a_profile_that_the_running_aurl_meets_is_used_as_before() {
    let server = Server::start();
    let home = Home::new(&profile(
        &server.base,
        RUNNING,
        "client_secret = \"s\"\nscopes = \"read\"",
    ));
    let url = format!("{}/api", server.base);

    let run = home.run(&["-p", "dev", "--timeout", "5", &url]);
    assert_eq!(run.code, Some(0), "{:?}", run);
    assert_eq!(run.stdout.trim(), "ok");

    let run = home.run(&["profile", "validate", "dev"]);
    assert_eq!(run.code, Some(0), "{:?}", run);
    let run = home.run(&["profile", "show", "dev"]);
    assert_eq!(run.code, Some(0), "{:?}", run);
    assert!(!run.stdout.contains("unsupported"), "{:?}", run);
    let run = home.run(&["profile", "doctor", "dev", "--timeout", "5"]);
    assert!(run.stdout.contains("[ok] aurl version: "), "{:?}", run);
    assert!(!run.stdout.contains("[fail]"), "{:?}", run);

    let run = home.run(&[
        "init",
        "--auth-server",
        &server.base,
        "--scopes",
        "openid",
        "-p",
        "dev",
    ]);
    assert_eq!(run.code, Some(0), "{:?}", run);
    let text = home.profile();
    assert!(text.contains(&format!("min_aurl_version = \"{RUNNING}\"")));
    assert!(text.contains("scopes = \"openid\""), "{}", text);
}

#[test]
fn a_met_version_does_not_hide_an_unreadable_key() {
    let server = Server::start();
    let home = Home::new(&profile(
        &server.base,
        RUNNING,
        "client_secret = { vault = { path = \"x\" } }",
    ));
    for args in [
        &["profile", "show", "dev"][..],
        &["profile", "validate", "dev"][..],
    ] {
        let run = home.run(args);
        assert_eq!(run.code, Some(1), "{:?}: {:?}", args, run);
        assert!(
            run.stderr.contains("unsupported source `vault`"),
            "{:?}: {:?}",
            args,
            run
        );
    }
    let run = home.run(&["profile", "doctor", "dev"]);
    assert!(
        run.stdout.contains("[fail] profile: ") && run.stdout.contains("`vault`"),
        "{:?}",
        run
    );
    assert_eq!(server.count(), 0);
}
