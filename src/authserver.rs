//! 認可コードフローの Callback を受け取るローカルサーバー。
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

use log::{debug, warn};
use reqwest::Url;

/// Callback で受け取った内容
#[derive(Debug, PartialEq)]
pub enum Callback {
    Code {
        code: String,
        state: Option<String>,
    },
    /// 認可サーバーが error パラメータを返した（例: ユーザーが拒否した）
    Error(String),
}

pub struct AuthCodeServer {
    port: u16,
    path: String,
}

impl AuthCodeServer {
    pub fn new(port: u16, path: String) -> AuthCodeServer {
        AuthCodeServer { port, path }
    }

    /// Callback のパスへのリクエストが来るまで待つ。別のパス（favicon など）には 404 を返して待ち続ける
    pub fn receive(self) -> Result<Callback, String> {
        let server = TcpListener::bind(("127.0.0.1", self.port))
            .map_err(|e| format!("can not listen on 127.0.0.1:{}: {}", self.port, e))?;
        for stream in server.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    warn!("callback connection failed: {}", e);
                    continue;
                }
            };
            let mut first_line = String::new();
            if let Err(e) = BufReader::new(&stream).read_line(&mut first_line) {
                warn!("can not read callback request: {}", e);
                continue;
            }
            match parse_request_line(&first_line, &self.path) {
                Some(callback) => {
                    let message = match &callback {
                        Callback::Code { .. } => {
                            "Authorization completed. You can close this window."
                        }
                        Callback::Error(_) => "Authorization failed. Check the terminal.",
                    };
                    respond(&mut stream, "200 OK", message);
                    debug!("received callback");
                    return Ok(callback);
                }
                None => respond(&mut stream, "404 Not Found", "Not Found"),
            }
        }
        Err("callback server stopped".to_string())
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let res = format!(
        "HTTP/1.1 {}\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        body.len(),
        body
    );
    if let Err(e) = stream.write_all(res.as_bytes()) {
        warn!("can not write callback response: {}", e);
    }
}

// "GET /callback?code=...&state=... HTTP/1.1" を解析する。期待するパスへの GET でなければ None
fn parse_request_line(line: &str, expected_path: &str) -> Option<Callback> {
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?, parts.next()?);
    if method != "GET" {
        return None;
    }
    let url = Url::parse(&format!("http://localhost{}", target)).ok()?;
    if url.path() != expected_path {
        return None;
    }
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if let Some(error) = param("error") {
        let description = param("error_description").unwrap_or_default();
        return Some(Callback::Error(
            format!("{} {}", error, description).trim().to_string(),
        ));
    }
    Some(Callback::Code {
        code: param("code")?,
        state: param("state"),
    })
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::prelude::*;
    use reqwest::Url;

    proptest! {
        // どんなリクエスト行でも panic しない（ブラウザ以外からも接続されうる）
        #[test]
        fn any_request_line_never_panics(line in "\\PC{0,200}", path in "/\\PC{0,20}") {
            let _ = parse_request_line(&line, &path);
        }

        // code と state は、どんな文字を含んでもエンコード前の値に戻る
        #[test]
        fn code_and_state_round_trip(code in "\\PC{0,40}", state in prop::option::of("\\PC{0,40}")) {
            let mut url = Url::parse("http://localhost/callback").unwrap();
            url.query_pairs_mut().append_pair("code", &code);
            if let Some(state) = &state {
                url.query_pairs_mut().append_pair("state", state);
            }
            let line = format!("GET {}?{} HTTP/1.1", url.path(), url.query().unwrap_or(""));
            prop_assert_eq!(
                parse_request_line(&line, "/callback"),
                Some(Callback::Code { code, state })
            );
        }
    }

    fn code(code: &str, state: Option<&str>) -> Option<Callback> {
        Some(Callback::Code {
            code: code.to_string(),
            state: state.map(str::to_string),
        })
    }

    #[test]
    fn code_and_state_in_any_order() {
        assert_eq!(
            parse_request_line(
                "GET /callback?code=ZZZZ-XXXX&state=st HTTP/1.1",
                "/callback"
            ),
            code("ZZZZ-XXXX", Some("st"))
        );
        assert_eq!(
            parse_request_line("GET /callback?state=st&x=1&code=ZZZZ HTTP/1.1", "/callback"),
            code("ZZZZ", Some("st"))
        );
    }

    #[test]
    fn values_are_percent_decoded() {
        assert_eq!(
            parse_request_line("GET /cb?code=a%2Fb%3D&state=s%2B1 HTTP/1.1", "/cb"),
            code("a/b=", Some("s+1"))
        );
    }

    #[test]
    fn missing_state_is_kept_as_none() {
        assert_eq!(
            parse_request_line("GET /cb?code=c HTTP/1.1", "/cb"),
            code("c", None)
        );
    }

    #[test]
    fn other_paths_and_methods_are_ignored() {
        assert_eq!(parse_request_line("GET /favicon.ico HTTP/1.1", "/cb"), None);
        assert_eq!(
            parse_request_line("GET /other?code=c HTTP/1.1", "/cb"),
            None
        );
        assert_eq!(parse_request_line("POST /cb?code=c HTTP/1.1", "/cb"), None);
        assert_eq!(parse_request_line("", "/cb"), None);
    }

    #[test]
    fn error_parameter_is_reported() {
        assert_eq!(
            parse_request_line(
                "GET /cb?error=access_denied&error_description=user+denied&state=s HTTP/1.1",
                "/cb"
            ),
            Some(Callback::Error("access_denied user denied".to_string()))
        );
    }

    #[test]
    fn serves_404_then_returns_callback() {
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let handle =
            std::thread::spawn(move || AuthCodeServer::new(port, "/cb".to_string()).receive());
        let send = |target: &str| {
            for _ in 0..50 {
                if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
                    write!(s, "GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", target).unwrap();
                    let mut first = String::new();
                    BufReader::new(&s).read_line(&mut first).unwrap();
                    return first;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            panic!("server did not start");
        };
        assert!(send("/favicon.ico").contains("404"));
        assert!(send("/cb?code=c&state=s").contains("200"));
        assert_eq!(handle.join().unwrap(), Ok(code("c", Some("s")).unwrap()));
    }
}
