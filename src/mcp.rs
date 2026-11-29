use std::fmt::Display;

use reqwest::header::HeaderMap;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::redact::is_sensitive_header;

pub const MAX_BODY_BYTES: usize = 256 * 1024;
const LATEST_PROTOCOL: &str = "2025-06-18";
const SUPPORTED_PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const READ_ONLY_METHODS: [&str; 3] = ["GET", "HEAD", "OPTIONS"];
const ALL_METHODS: [&str; 7] = ["GET", "HEAD", "OPTIONS", "POST", "PUT", "PATCH", "DELETE"];
const REDACTED: &str = "<redacted>";

#[derive(Debug, PartialEq)]
pub enum McpError {
    UnrestrictedProfile(String),
    Io(String),
}

impl Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McpError::UnrestrictedProfile(profile) => write!(
                f,
                "The profile {} does not set allowed_hosts. `aurl mcp serve` serves only profiles that limit where the token may go, so that a prompt injected into the agent can not send the token to another host. Add allowed_hosts to the profile",
                profile
            ),
            McpError::Io(s) => write!(f, "{}", s),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RequestCall {
    pub profile: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl RequestCall {
    pub fn parse(
        arguments: &Value,
        profiles: &[String],
        read_only: bool,
    ) -> Result<RequestCall, String> {
        let text = |key: &str| -> Result<Option<&str>, String> {
            match arguments.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.as_str())),
                Some(_) => Err(format!("`{}` must be a string", key)),
            }
        };
        let profile = text("profile")?
            .map(str::to_string)
            .or_else(|| (profiles.len() == 1).then(|| profiles[0].clone()))
            .ok_or_else(|| "`profile` is required".to_string())?;
        if !profiles.contains(&profile) {
            return Err(format!(
                "the profile `{}` is not served. Served profiles: {}",
                profile,
                profiles.join(", ")
            ));
        }
        let method = text("method")?.unwrap_or("GET").to_ascii_uppercase();
        let allowed: &[&str] = if read_only {
            &READ_ONLY_METHODS
        } else {
            &ALL_METHODS
        };
        if !allowed.contains(&method.as_str()) {
            return Err(format!(
                "the method {} is not allowed. Allowed methods: {}",
                method,
                allowed.join(", ")
            ));
        }
        let url = text("url")?
            .filter(|url| !url.is_empty())
            .ok_or_else(|| "`url` is required".to_string())?
            .to_string();
        let mut headers = Vec::new();
        match arguments.get("headers") {
            None | Some(Value::Null) => {}
            Some(Value::Object(map)) => {
                for (name, value) in map {
                    let value = value
                        .as_str()
                        .ok_or_else(|| "every header value must be a string".to_string())?;
                    if name.is_empty()
                        || name.contains([':', '\r', '\n'])
                        || value.contains(['\r', '\n'])
                    {
                        return Err("a header name or value is not valid".to_string());
                    }
                    headers.push((name.clone(), value.to_string()));
                }
            }
            Some(_) => return Err("`headers` must be an object of strings".to_string()),
        }
        Ok(RequestCall {
            profile,
            method,
            url,
            headers,
            body: text("body")?.map(str::to_string),
        })
    }

    pub fn argv(&self, timeout_secs: u64) -> Vec<String> {
        let mut argv = vec![
            "aurl".to_string(),
            format!("--profile={}", self.profile),
            format!("--request={}", self.method),
            "--non-interactive".to_string(),
            format!("--timeout={}", timeout_secs),
        ];
        for (name, value) in &self.headers {
            argv.push(format!("--header={}: {}", name, value));
        }
        if let Some(body) = &self.body {
            argv.push(format!("--data={}", body));
        }
        argv.push("--".to_string());
        argv.push(self.url.clone());
        argv
    }
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub headers: Map<String, Value>,
    pub body: String,
    pub truncated: bool,
    pub token: &'static str,
}

pub fn redacted_headers(headers: &HeaderMap) -> Map<String, Value> {
    let mut out = Map::new();
    for name in headers.keys() {
        let values: Vec<Value> = headers
            .get_all(name)
            .iter()
            .map(|value| {
                if is_sensitive_header(name) {
                    Value::String(REDACTED.to_string())
                } else {
                    Value::String(String::from_utf8_lossy(value.as_bytes()).into_owned())
                }
            })
            .collect();
        out.insert(name.to_string(), Value::Array(values));
    }
    out
}

impl Reply {
    fn text(&self) -> String {
        json!({
            "status": self.status,
            "headers": self.headers,
            "body": self.body,
            "truncated": self.truncated,
            "token": self.token,
        })
        .to_string()
    }
}

pub trait Backend {
    async fn request(&self, call: RequestCall) -> Result<Reply, String>;
}

pub struct Server {
    pub profiles: Vec<String>,
    pub read_only: bool,
}

fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

impl Server {
    fn tool(&self) -> Value {
        let methods: &[&str] = if self.read_only {
            &READ_ONLY_METHODS
        } else {
            &ALL_METHODS
        };
        json!({
            "name": "request",
            "description": "Send an HTTP request to an API that needs an OAuth2 access token. aurl adds the token itself and never shows it. The profile limits which hosts the token may be sent to. Sensitive response headers are hidden and the body is cut at 256 KiB (`truncated`). If the result says a person must sign in, ask the user to run `aurl login <profile>`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "profile": { "type": "string", "enum": self.profiles, "description": "The profile to use" },
                    "method": { "type": "string", "enum": methods, "default": "GET" },
                    "url": { "type": "string", "description": "Absolute URL" },
                    "headers": { "type": "object", "additionalProperties": { "type": "string" } },
                    "body": { "type": "string", "description": "Request body" }
                },
                "required": ["url"]
            }
        })
    }

    pub async fn handle(&self, message: Value, backend: &impl Backend) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str);
        let (Some(id), Some(method)) = (id, method) else {
            return None;
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => {
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = requested
                    .filter(|v| SUPPORTED_PROTOCOLS.contains(v))
                    .unwrap_or(LATEST_PROTOCOL);
                success(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "aurl", "version": crate::version::number() },
                    }),
                )
            }
            "ping" => success(id, json!({})),
            "tools/list" => success(id, json!({ "tools": [self.tool()] })),
            "tools/call" => {
                if params.get("name").and_then(Value::as_str) != Some("request") {
                    return Some(failure(id, -32602, "unknown tool"));
                }
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let result = match RequestCall::parse(&arguments, &self.profiles, self.read_only) {
                    Err(message) => tool_result(message, true),
                    Ok(call) => match backend.request(call).await {
                        Ok(reply) => tool_result(reply.text(), false),
                        Err(message) => tool_result(message, true),
                    },
                };
                success(id, result)
            }
            _ => failure(id, -32601, "method not found"),
        })
    }

    pub async fn serve(
        &self,
        input: impl tokio::io::AsyncBufRead + Unpin,
        mut output: impl AsyncWrite + Unpin,
        backend: &impl Backend,
    ) -> Result<(), McpError> {
        let io = |e: std::io::Error| McpError::Io(format!("MCP transport: {}", e));
        let mut lines = input.lines();
        while let Some(line) = lines.next_line().await.map_err(io)? {
            if line.trim().is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Value>(&line) {
                Ok(message) => self.handle(message, backend).await,
                Err(_) => Some(failure(Value::Null, -32700, "parse error")),
            };
            if let Some(response) = response {
                output
                    .write_all(format!("{}\n", response).as_bytes())
                    .await
                    .map_err(io)?;
                output.flush().await.map_err(io)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use reqwest::header::HeaderValue;

    struct Echo;

    impl Backend for Echo {
        async fn request(&self, call: RequestCall) -> Result<Reply, String> {
            Ok(Reply {
                status: 200,
                headers: Map::new(),
                body: format!("{} {}", call.method, call.url),
                truncated: false,
                token: "cache",
            })
        }
    }

    fn server(read_only: bool) -> Server {
        Server {
            profiles: vec!["dev".to_string(), "prod".to_string()],
            read_only,
        }
    }

    async fn call(server: &Server, message: Value) -> Value {
        server.handle(message, &Echo).await.expect("a response")
    }

    #[tokio::test]
    async fn initialize_picks_a_protocol_version_both_sides_know() {
        let s = server(false);
        let reply = call(
            &s,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}),
        )
        .await;
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(reply["result"]["serverInfo"]["name"], "aurl");
        let reply = call(
            &s,
            json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}),
        )
        .await;
        assert_eq!(reply["result"]["protocolVersion"], LATEST_PROTOCOL);
    }

    #[tokio::test]
    async fn notifications_get_no_response_and_unknown_methods_an_error() {
        let s = server(false);
        assert!(
            s.handle(
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                &Echo
            )
            .await
            .is_none()
        );
        let reply = call(
            &s,
            json!({"jsonrpc":"2.0","id":3,"method":"resources/list"}),
        )
        .await;
        assert_eq!(reply["error"]["code"], -32601);
        let reply = call(&s, json!({"jsonrpc":"2.0","id":4,"method":"ping"})).await;
        assert_eq!(reply["result"], json!({}));
    }

    #[tokio::test]
    async fn the_tool_lists_only_the_served_profiles_and_methods() {
        let listed = call(
            &server(true),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        )
        .await;
        let tool = &listed["result"]["tools"][0];
        assert_eq!(tool["name"], "request");
        assert_eq!(
            tool["inputSchema"]["properties"]["profile"]["enum"],
            json!(["dev", "prod"])
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["method"]["enum"],
            json!(["GET", "HEAD", "OPTIONS"])
        );
    }

    #[tokio::test]
    async fn a_call_runs_through_the_backend_and_bad_arguments_are_tool_errors() {
        let s = server(false);
        let ok = call(
            &s,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"request","arguments":{"profile":"dev","url":"https://api.example.com/me","method":"post"}}}),
        )
        .await;
        assert_eq!(ok["result"]["isError"], false);
        let text = ok["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("POST https://api.example.com/me"), "{}", text);
        let bad = call(
            &s,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"request","arguments":{"profile":"other","url":"https://x"}}}),
        )
        .await;
        assert_eq!(bad["result"]["isError"], true);
        let unknown = call(
            &s,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"exec","arguments":{}}}),
        )
        .await;
        assert_eq!(unknown["error"]["code"], -32602);
    }

    #[test]
    fn arguments_are_checked_before_anything_is_sent() {
        let profiles = vec!["dev".to_string()];
        let parse = |args: Value, read_only| RequestCall::parse(&args, &profiles, read_only);
        let call = parse(json!({"url": "https://x/y"}), false).unwrap();
        assert_eq!(
            (call.profile.as_str(), call.method.as_str()),
            ("dev", "GET")
        );
        assert!(parse(json!({"url": "https://x", "method": "DELETE"}), true).is_err());
        assert!(parse(json!({"url": "https://x", "method": "TRACE"}), false).is_err());
        assert!(parse(json!({"method": "GET"}), false).is_err());
        assert!(parse(json!({"url": "https://x", "headers": {"a\nb": "c"}}), false).is_err());
        assert!(
            parse(
                json!({"url": "https://x", "headers": {"a": "c\r\nx: y"}}),
                false
            )
            .is_err()
        );
        assert!(parse(json!({"url": "https://x", "headers": ["a"]}), false).is_err());
        assert!(parse(json!({"url": 5}), false).is_err());
        let two = vec!["a".to_string(), "b".to_string()];
        assert!(RequestCall::parse(&json!({"url": "https://x"}), &two, false).is_err());
    }

    #[test]
    fn the_command_line_keeps_values_that_look_like_options_as_values() {
        let call = RequestCall {
            profile: "dev".to_string(),
            method: "POST".to_string(),
            url: "https://api.example.com/x".to_string(),
            headers: vec![("X-A".to_string(), "-1".to_string())],
            body: Some("-d --help".to_string()),
        };
        let argv = call.argv(30);
        let opts = <crate::options::Opts as clap::Parser>::try_parse_from(&argv).unwrap();
        assert_eq!(opts.url, "https://api.example.com/x");
        assert_eq!(opts.data.as_deref(), Some("-d --help"));
        assert_eq!(opts.header, vec!["X-A: -1".to_string()]);
        assert!(opts.non_interactive);
    }

    #[test]
    fn sensitive_response_headers_are_hidden() {
        let mut headers = HeaderMap::new();
        headers.insert("set-cookie", HeaderValue::from_static("sid=SECRET-C"));
        headers.insert("x-auth-token", HeaderValue::from_static("SECRET-X"));
        headers.insert("content-type", HeaderValue::from_static("text/plain"));
        let text = Value::Object(redacted_headers(&headers)).to_string();
        assert!(!text.contains("SECRET-"), "{}", text);
        assert!(text.contains("text/plain"), "{}", text);
    }

    #[tokio::test]
    async fn the_loop_answers_each_line_and_survives_garbage() {
        let s = server(false);
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\nnot json\n\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
        let mut output = Vec::new();
        s.serve(input.as_bytes(), &mut output, &Echo).await.unwrap();
        let lines: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1]["error"]["code"], -32700);
        assert_eq!(lines[2]["id"], 2);
    }
}
