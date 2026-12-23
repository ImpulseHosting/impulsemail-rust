use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

/// Compute `sha256=<hex>` signature for a raw webhook payload and Unix timestamp.
pub fn sign_webhook(raw_body: &[u8], timestamp: i64, secret: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key size");
    mac.update(format!("{timestamp}.").as_bytes());
    mac.update(raw_body);
    let bytes = mac.finalize().into_bytes();
    format!("sha256={}", hex::encode(bytes))
}

/// Verify an ImpulseMail HMAC-SHA256 webhook signature with replay protection.
pub fn verify_webhook(
    raw_body: &[u8],
    timestamp_header: &str,
    signature_header: &str,
    secret: &str,
    tolerance_seconds: i64,
    now_unix: Option<i64>,
) -> bool {
    if secret.is_empty() || tolerance_seconds <= 0 {
        return false;
    }
    let ts_str = timestamp_header.trim();
    if ts_str.is_empty() || !ts_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let ts: i64 = match ts_str.parse() {
        Ok(v) if v > 0 => v,
        _ => return false,
    };
    let now = now_unix.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    });
    if (now - ts).abs() > tolerance_seconds {
        return false;
    }
    let sig = signature_header.trim();
    if !sig.starts_with("sha256=") || sig.len() != 71 {
        return false;
    }
    let expected = sign_webhook(raw_body, ts, secret);
    expected.as_bytes().ct_eq(sig.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_and_rejects_webhook_signatures() {
        let secret = "whsec_rust";
        let body = br#"{"event_uid":"ev_1"}"#;
        let now = 1_765_000_000_i64;
        let sig = sign_webhook(body, now, secret);

        assert!(verify_webhook(body, &now.to_string(), &sig, secret, 300, Some(now + 10)));
        assert!(!verify_webhook(body, &now.to_string(), &sig, secret, 300, Some(now + 301)));
        assert!(!verify_webhook(b"{}", &now.to_string(), &sig, secret, 300, Some(now)));
        assert!(!verify_webhook(body, &now.to_string(), &sig, "", 300, Some(now)));
    }
}
