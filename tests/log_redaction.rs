use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const SECRET: &str = "SECRET-";
const TOKEN: &str = r#"{"access_token":"SECRET-T","token_type":"bearer","expires_in":3600,"refresh_token":"SECRET-R","id_token":"SECRET-I"}"#;
const REQUEST_SECRETS: [&str; 8] = [
    "-H",
    "Authorization: Bearer SECRET-H",
    "-H",
    "X-Api-Key: SECRET-K",
    "-d",
    "password=SECRET-D",
    "--auth-header-template",
    "x-custom-auth=SECRET-A $token",
];

struct Route {
    path: &'static str,
    status: u16,
    headers: &'static str,
    body: &'static str,
}

const fn route(path: &'static str, status: u16, body: &'static str) -> Route {
    Route {
        path,
        status,
        headers: "Set-Cookie: sid=SECRET-C\r\nX-Auth-Token: SECRET-X\r\n",
        body,
    }
}

struct Server {
    base: String,
    received: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start(routes: Vec<Route>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let received = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&received);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = read_request(&stream);
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .and_then(|target| target.split('?').next())
                    .unwrap_or("/")
                    .to_string();
                let refresh = request
                    .contains("grant_type=refresh_token")
                    .then(|| format!("{path}#refresh"));
                record.lock().unwrap().push(request);
                let matching = |key: &str| routes.iter().find(|r| r.path == key);
                let (status, headers, body) = refresh
                    .and_then(|key| matching(&key))
                    .or_else(|| matching(&path))
                    .map(|r| (r.status, r.headers, r.body))
                    .unwrap_or((404, "", "not found"));
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        Server { base, received }
    }

    fn requests(&self) -> Vec<String> {
        self.received.lock().unwrap().clone()
    }
}

fn read_request(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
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
    head + &String::from_utf8_lossy(&body)
}

struct Home(PathBuf);

impl Home {
    fn new(profile: &str) -> Home {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurl-log-redaction-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("config/profiles")).unwrap();
        fs::write(dir.join("config/profiles/dev.toml"), profile).unwrap();
        Home(dir)
    }

    fn client_credentials(token_endpoint: &str) -> Home {
        Home::new(&format!(
            "grant_type = \"client_credentials\"\nclient_id = \"abc\"\nclient_secret = \"SECRET-S\"\nscopes = \"read\"\nauth_server_token_endpoint = \"{token_endpoint}\"\n"
        ))
    }

    fn password(token_endpoint: &str) -> Home {
        Home::new(&format!(
            "grant_type = \"password\"\nclient_id = \"abc\"\nclient_secret = \"SECRET-S\"\nusername = \"user\"\npassword = {{ env = \"AURL_TEST_PASSWORD\" }}\nscopes = \"read\"\nauth_server_token_endpoint = \"{token_endpoint}\"\n"
        ))
    }

    fn device(base: &str) -> Home {
        Home::new(&format!(
            "grant_type = \"device_code\"\nclient_id = \"abc\"\nclient_secret = \"SECRET-S\"\nscopes = \"read\"\nauth_server_device_endpoint = \"{base}/device\"\nauth_server_token_endpoint = \"{base}/token\"\n"
        ))
    }

    fn run(&self, args: &[&str]) -> Run {
        let mut all = vec!["-p", "dev", "--timeout", "5"];
        all.extend_from_slice(args);
        self.run_raw(&all)
    }

    fn run_mcp(&self, args: &[&str], lines: &[String]) -> Run {
        use std::process::Stdio;
        let mut child = Command::new(env!("CARGO_BIN_EXE_aurl"))
            .args(args)
            .env("AURL_CONFIG_DIR", self.0.join("config"))
            .env("AURL_STATE_DIR", self.0.join("state"))
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for line in lines {
            writeln!(stdin, "{line}").unwrap();
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn run_raw(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_aurl"))
            .args(args)
            .env("AURL_CONFIG_DIR", self.0.join("config"))
            .env("AURL_STATE_DIR", self.0.join("state"))
            .env("AURL_TEST_PASSWORD", "SECRET-P")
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

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn assert_no_secret(&self, expected_code: i32) {
        assert_eq!(self.code, Some(expected_code), "{}", self.stderr);
        assert!(!self.stderr.contains(SECRET), "stderr:\n{}", self.stderr);
        assert!(!self.stdout.contains(SECRET), "stdout:\n{}", self.stdout);
    }
}

fn verbose(url: &str) -> Vec<&str> {
    let mut args = vec!["-v"];
    args.extend(REQUEST_SECRETS);
    args.push(url);
    args
}

fn assert_values_were_sent(request: &str) {
    let missing: Vec<&str> = ["SECRET-H", "SECRET-K", "SECRET-D", "SECRET-Q", "SECRET-T"]
        .into_iter()
        .filter(|value| !request.contains(value))
        .collect();
    assert!(missing.is_empty(), "not sent: {missing:?}");
}

fn api_url(base: &str) -> String {
    format!("{base}/api?access_token=SECRET-Q")
}

#[test]
fn client_credentials_logs_no_secret() {
    let server = Server::start(vec![route("/token", 200, TOKEN), route("/api", 200, "ok")]);
    let home = Home::client_credentials(&format!("{}/token", server.base));

    let run = home.run(&verbose(&api_url(&server.base)));

    run.assert_no_secret(0);
    assert_eq!(run.stdout, "ok\n");
    assert_values_were_sent(&server.requests()[1]);
    for expected in ["200", "/api?access_token=<redacted>", "set-cookie"] {
        assert!(run.stderr.contains(expected), "{}", run.stderr);
    }

    home.run(&verbose(&api_url(&server.base)))
        .assert_no_secret(0);
    assert_eq!(server.requests().len(), 3);
}

const DEVICE: &str = r#"{"device_code":"SECRET-DC","user_code":"ABCD-1234","verification_uri":"https://idp.example.com/activate","expires_in":30,"interval":1}"#;

#[test]
fn device_code_grant_logs_no_secret() {
    let server = Server::start(vec![
        route("/device", 200, DEVICE),
        route("/token", 200, TOKEN),
        route("/api", 200, "ok"),
    ]);
    let home = Home::device(&server.base);

    let run = home.run(&verbose(&api_url(&server.base)));

    run.assert_no_secret(0);
    assert_eq!(run.stdout, "ok\n");
    assert!(run.stderr.contains("ABCD-1234"), "{}", run.stderr);
    assert!(
        server.requests()[1].contains("device_code=SECRET-DC"),
        "{}",
        server.requests()[1]
    );
}

#[test]
fn password_grant_logs_no_secret() {
    let server = Server::start(vec![route("/token", 200, TOKEN), route("/api", 200, "ok")]);
    let home = Home::password(&format!("{}/token", server.base));

    let run = home.run(&verbose(&api_url(&server.base)));

    run.assert_no_secret(0);
    assert!(server.requests()[0].contains("password=SECRET-P"));
}

#[test]
fn retry_after_401_logs_no_secret() {
    let server = Server::start(vec![
        route("/token", 200, TOKEN),
        route("/api", 401, "denied"),
    ]);
    let home = Home::client_credentials(&format!("{}/token", server.base));

    let run = home.run(&verbose(&api_url(&server.base)));

    run.assert_no_secret(22);
    assert_eq!(server.requests().len(), 4);
}

#[test]
fn followed_redirect_logs_no_secret() {
    let server = Server::start(vec![
        route("/token", 200, TOKEN),
        Route {
            path: "/api",
            status: 302,
            headers: "Location: /next?code=SECRET-L\r\n",
            body: "",
        },
        route("/next", 200, "ok"),
    ]);
    let home = Home::client_credentials(&format!("{}/token", server.base));

    let run = home.run(&verbose(&api_url(&server.base)));

    run.assert_no_secret(0);
    assert!(server.requests()[2].contains("SECRET-L"));
}

#[test]
fn redirect_that_is_not_followed_logs_no_secret() {
    let server = Server::start(vec![
        route("/token", 200, TOKEN),
        Route {
            path: "/api",
            status: 302,
            headers: "Location: http://user:SECRET-U@localhost:9/next?code=SECRET-L\r\n",
            body: "",
        },
    ]);
    let home = Home::client_credentials(&format!("{}/token", server.base));

    let run = home.run(&verbose(&api_url(&server.base)));

    run.assert_no_secret(0);
    assert!(
        run.stderr.contains("/next?code=<redacted>"),
        "{}",
        run.stderr
    );
}

#[test]
fn failed_token_request_logs_no_secret() {
    let server = Server::start(vec![route("/token", 400, TOKEN)]);
    let home = Home::password(&format!("{}/token?client_assertion=SECRET-E", server.base));

    for extra in [&[][..], &["-v"][..]] {
        let url = api_url(&server.base);
        let mut args = extra.to_vec();
        args.push(&url);
        let run = home.run(&args);
        run.assert_no_secret(1);
        assert!(
            run.stderr.contains("/token?client_assertion=<redacted>"),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn failed_api_request_logs_no_secret() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::client_credentials(&format!("{}/token", server.base));
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);

    for url in [
        format!("http://127.0.0.1:{port}/api?access_token=SECRET-Q"),
        format!("http://user:SECRET-U@127.0.0.1:{port}/api?access_token=SECRET-Q"),
        "ftp://127.0.0.1/api?access_token=SECRET-Q".to_string(),
        "localhost:1/api?access_token=SECRET-Q".to_string(),
        "user:SECRET-U@localhost/api".to_string(),
        "127.0.0.1/api?access_token=SECRET-Q".to_string(),
    ] {
        home.run(&[&url]).assert_no_secret(1);
        home.run(&verbose(&url)).assert_no_secret(1);
    }
}

#[test]
fn renewing_with_a_refresh_token_logs_no_secret() {
    const SHORT_LIVED: &str = r#"{"access_token":"SECRET-T","token_type":"bearer","expires_in":1,"refresh_token":"SECRET-R"}"#;
    for (status, body, expected_code, token_requests) in [
        (200, SHORT_LIVED, 0, 2),
        (400, r#"{"error":"invalid_grant","hint":"SECRET-E"}"#, 0, 3),
        (500, "SECRET-E", 1, 2),
    ] {
        let server = Server::start(vec![
            route("/token", 200, SHORT_LIVED),
            route("/token#refresh", status, body),
            route("/api", 200, "ok"),
        ]);
        let home = Home::client_credentials(&format!("{}/token", server.base));
        let url = api_url(&server.base);
        home.run(&verbose(&url)).assert_no_secret(0);

        home.run(&verbose(&url)).assert_no_secret(expected_code);

        let sent: Vec<String> = server
            .requests()
            .into_iter()
            .filter(|r| r.starts_with("POST /token "))
            .collect();
        assert_eq!(sent.len(), token_requests, "{status}");
        assert!(sent[1].contains("refresh_token=SECRET-R"), "{status}");
    }
}

#[cfg(unix)]
#[test]
fn a_secret_command_logs_no_secret() {
    let server = Server::start(vec![route("/token", 200, TOKEN), route("/api", 200, "ok")]);
    let url = api_url(&server.base);
    for (password, expected_code) in [
        (r#"["printf", "%s", "SECRET-P"]"#, 0),
        (r#"["sh", "-c", "echo SECRET-P; exit 3", "SECRET-ARG"]"#, 1),
        (r#"["printf", "SECRET-P\nSECRET-P"]"#, 1),
        (r#"["aurl-no-such-program", "SECRET-ARG"]"#, 1),
    ] {
        let home = Home::new(&format!(
            "grant_type = \"password\"\nclient_id = \"abc\"\nusername = \"user\"\npassword = {{ cmd = {password} }}\nscopes = \"read\"\nauth_server_token_endpoint = \"{}/token\"\n",
            server.base
        ));

        let mut args = if expected_code == 0 {
            vec![]
        } else {
            vec!["--json"]
        };
        args.extend(verbose(&url));

        home.run(&args).assert_no_secret(expected_code);
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].contains("password=SECRET-P"));
}

#[test]
fn refused_host_logs_no_secret() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::client_credentials(&format!("{}/token", server.base));
    let profile = home.0.join("config/profiles/dev.toml");
    let text = fs::read_to_string(&profile).unwrap();
    fs::write(
        &profile,
        format!("{text}allowed_hosts = [\"api.example.com\"]\n"),
    )
    .unwrap();

    for url in [
        "https://user:SECRET-U@other.example.com/api?access_token=SECRET-Q",
        "http://user:SECRET-U@api.example.com/api?access_token=SECRET-Q",
        "api.example.com/api?access_token=SECRET-Q",
    ] {
        let mut args = vec!["--json"];
        args.extend(verbose(url));
        let run = home.run(&args);
        run.assert_no_secret(1);
        assert!(run.stdout.contains("host_not_allowed"), "{}", run.stdout);
    }
    assert!(server.requests().is_empty());
}

#[test]
fn rejected_options_do_not_echo_their_values() {
    let home = Home::client_credentials("http://127.0.0.1:9/token");
    let url = "http://127.0.0.1:9/api?access_token=SECRET-Q";

    for option in [
        ["-H", "Authorization Bearer SECRET-H"],
        ["-H", "Authorization Bearer SECRET-H: x"],
        ["-H", "X-Api-Key: SECRET-K\nSECRET-K"],
        ["--auth-header-template", "x-api-key: SECRET-A"],
        ["--auth-header-template", "x-api-key=SECRET-A"],
        ["--auth-header-template", "bad SECRET-A=$token"],
    ] {
        for extra in [&[][..], &["-v"][..]] {
            let mut args = extra.to_vec();
            args.extend(option);
            args.push(url);
            home.run(&args).assert_no_secret(1);
        }
    }
}

#[test]
fn a_json_error_on_stdout_shows_no_secret() {
    let server = Server::start(vec![route("/token", 400, TOKEN)]);
    let home = Home::password(&format!("{}/token?client_assertion=SECRET-E", server.base));
    let url = api_url(&server.base);

    let mut args = vec!["--json"];
    args.extend(verbose(&url));
    let run = home.run(&args);

    run.assert_no_secret(1);
    assert!(
        run.stdout.contains("/token?client_assertion=<redacted>"),
        "{}",
        run.stdout
    );
}

#[test]
fn curl_snippet_still_contains_the_request_as_is() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::client_credentials(&format!("{}/token", server.base));
    let url = api_url(&server.base);

    let run = home.run(&["-v", "--output", "curl", "-d", "password=SECRET-D", &url]);

    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains(SECRET), "stderr:\n{}", run.stderr);
    for expected in ["Bearer SECRET-T", "password=SECRET-D", url.as_str()] {
        assert!(run.stdout.contains(expected), "{}", run.stdout);
    }
}

#[test]
fn a_redacted_curl_snippet_shows_no_secret() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::client_credentials(&format!("{}/token", server.base));
    let url = api_url(&server.base);
    let mut args = vec!["--output", "curl", "--redact"];
    args.extend(REQUEST_SECRETS);
    args.push(&url);

    let run = home.run(&args);

    run.assert_no_secret(0);
    assert!(run.stdout.starts_with("curl -X GET"), "{}", run.stdout);
    assert!(run.stdout.contains("<redacted>"), "{}", run.stdout);
}

#[test]
fn exec_hands_the_token_to_the_command_and_nowhere_else() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::client_credentials(&format!("{}/token", server.base));

    let run = home.run_raw(&[
        "exec",
        "dev",
        "--timeout",
        "5",
        "--",
        "sh",
        "-c",
        r#"printf '%s' "${#AURL_ACCESS_TOKEN}"; exit 7"#,
    ]);

    assert_eq!(run.code, Some(7), "{}", run.stderr);
    assert_eq!(run.stdout, "8");
    assert!(!run.stderr.contains(SECRET), "stderr:\n{}", run.stderr);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn exec_refuses_a_profile_with_allowed_hosts() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::new(&format!(
        "grant_type = \"client_credentials\"\nclient_id = \"abc\"\nclient_secret = \"SECRET-S\"\nscopes = \"read\"\nauth_server_token_endpoint = \"{}/token\"\nallowed_hosts = [\"api.example.com\"]\n",
        server.base
    ));

    let run = home.run_raw(&["exec", "dev", "--", "true"]);

    run.assert_no_secret(1);
    assert!(run.stderr.contains("allowed_hosts"), "{}", run.stderr);
    assert!(server.requests().is_empty(), "no token is requested");
}

fn restricted_profile(base: &str) -> Home {
    Home::new(&format!(
        "grant_type = \"client_credentials\"\nclient_id = \"abc\"\nclient_secret = \"SECRET-S\"\nscopes = \"read\"\nauth_server_token_endpoint = \"{base}/token\"\nallowed_hosts = [\"127.0.0.1\"]\n"
    ))
}

fn mcp_call(id: u32, url: &str) -> String {
    serde_json_line(id, url)
}

fn serde_json_line(id: u32, url: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"request","arguments":{{"url":"{url}","headers":{{"X-Api-Key":"SECRET-K"}}}}}}}}"#
    )
}

#[test]
fn the_mcp_server_sends_requests_without_showing_the_token_or_sensitive_headers() {
    let server = Server::start(vec![route("/token", 200, TOKEN), route("/api", 200, "ok")]);
    let home = restricted_profile(&server.base);
    let other_host = server.base.replace("127.0.0.1", "localhost");

    let run = home.run_mcp(
        &["mcp", "serve", "-p", "dev", "--timeout", "5"],
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#.to_string(),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_string(),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#.to_string(),
            mcp_call(3, &format!("{}/api", server.base)),
            mcp_call(4, &format!("{other_host}/api")),
        ],
    );

    run.assert_no_secret(0);
    let responses: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(responses.len(), 4, "{}", run.stdout);
    assert!(responses[0].contains("\"serverInfo\""), "{}", responses[0]);
    assert!(responses[1].contains("\"request\""), "{}", responses[1]);
    assert!(
        responses[2].contains("\\\"status\\\":200"),
        "{}",
        responses[2]
    );
    assert!(
        responses[2].contains("\\\"body\\\":\\\"ok\\\""),
        "{}",
        responses[2]
    );
    assert!(responses[2].contains("<redacted>"), "{}", responses[2]);
    assert!(
        responses[3].contains("\"isError\":true"),
        "{}",
        responses[3]
    );
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        2,
        "the second call sends nothing: {requests:?}"
    );
    assert!(requests[1].contains("Bearer SECRET-T"), "{}", requests[1]);
    assert!(requests[1].contains("SECRET-K"), "{}", requests[1]);
}

#[test]
fn the_mcp_server_refuses_a_profile_without_allowed_hosts() {
    let server = Server::start(vec![route("/token", 200, TOKEN)]);
    let home = Home::client_credentials(&format!("{}/token", server.base));

    let run = home.run_mcp(&["mcp", "serve", "-p", "dev"], &[]);

    run.assert_no_secret(1);
    assert!(run.stderr.contains("allowed_hosts"), "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(server.requests().is_empty());
}
