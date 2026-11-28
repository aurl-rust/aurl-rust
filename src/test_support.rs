//! テスト用の補助。ローカルのモックサーバと、環境のプロキシ設定に左右されない HTTP クライアント。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use reqwest::Client;

/// 空いているポートで待ち受けを始め、`http://127.0.0.1:<port>` を返す
pub fn bind() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let port = listener.local_addr().expect("local addr").port();
    (listener, format!("http://127.0.0.1:{}", port))
}

/// 登録した応答を返すモックサーバをバックグラウンドで動かす。
/// `routes` は (パス, ステータス, 本文)。登録のないパスは 404。
/// 戻り値は、受け取ったリクエスト（ヘッダーを含む生の文字列）の記録
pub fn serve(listener: TcpListener, routes: Vec<(String, u16, String)>) -> Arc<Mutex<Vec<String>>> {
    let received = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&received);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            if let Ok(mut log) = record.lock() {
                log.push(request.clone());
            }
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, body) = routes
                .iter()
                .find(|(p, _, _)| *p == path)
                .map(|(_, s, b)| (*s, b.clone()))
                .unwrap_or((404, "not found".to_string()));
            let response = format!(
                "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                status,
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    received
}

/// 環境のプロキシ設定（`HTTP_PROXY` など）に左右されない HTTP クライアント
pub fn client() -> Client {
    Client::builder()
        .no_proxy()
        .build()
        .expect("build a client")
}
