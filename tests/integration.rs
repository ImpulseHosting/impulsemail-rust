use impulsemail::ImpulseMail;
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn sends_email_and_checks_health_against_mock_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        for _ in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if req.starts_with("POST /v1/send ") {
                assert!(req.contains("authorization: Bearer imk_rust") || req.contains("Authorization: Bearer imk_rust"));
                assert!(req.to_ascii_lowercase().contains("idempotency-key: rust-1"));
                ("202 Accepted", r#"{"message_uid":"m_rs_1","accepted":1,"suppressed":[]}"#)
            } else {
                ("200 OK", r#"{"ok":true}"#)
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let client = ImpulseMail::with_options(
        "imk_rust",
        format!("http://{addr}"),
        Duration::from_secs(5),
        true,
    )
    .unwrap();

    let sent = client
        .send_email(
            json!({
                "from": "Acme <hello@example.com>",
                "to": ["ada@example.org"],
                "subject": "Hello Rust",
                "text": "Hi"
            }),
            Some("rust-1"),
        )
        .await
        .unwrap();
    assert_eq!(sent["message_uid"], "m_rs_1");

    let health = client.health().await.unwrap();
    assert_eq!(health["ok"], true);
}
