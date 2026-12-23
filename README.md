# ImpulseMail Rust SDK (`impulsemail`)

Official async Rust SDK for the **ImpulseMail v1 HTTP API** (all 73 endpoints) and constant-time HMAC-SHA256 webhook verification.

## Install

```toml
[dependencies]
impulsemail = "0.3"
serde_json = "1"
tokio = { version = "1", features = ["full"] }
```

## Quickstart

```rust
use impulsemail::ImpulseMail;
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = ImpulseMail::from_env()?;
    let res = client.send_email(json!({
        "from": "Acme <hello@yourdomain.com>",
        "to": ["ada@example.org"],
        "subject": "Welcome",
        "html": "<h1>Hello Ada!</h1>",
        "text": "Hello Ada!",
        "stream": "transactional",
        "list_unsubscribe": false
    }), Some("welcome-ada")).await?;

    println!("message_uid: {}", res["message_uid"]);
    Ok(())
}
```

## License

MIT — Practical Objects, LLC dba Impulse Hosting
