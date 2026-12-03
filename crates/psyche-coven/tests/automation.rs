#![allow(
    clippy::unwrap_used,
    reason = "fixture construction and child-process assertions in this integration test"
)]
//! Interoperability and negative checks of the same signed vector used by Coven.
use psyche_coven::automation::{Packet, Terminal, Trust};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
fn fixture() -> Value {
    serde_json::from_slice(include_bytes!("fixtures/automation/paired.json")).unwrap()
}
fn now() -> OffsetDateTime {
    OffsetDateTime::parse("2026-09-03T12:01:00Z", &Rfc3339).unwrap()
}
fn trust(pin: &Value) -> Trust {
    serde_json::from_value(json!({"pins":[pin]})).unwrap()
}

#[test]
fn authenticates_both_domains_request_result_and_independent_pin() {
    let f = fixture();
    let receipt = &f["receipt"];
    let t = Terminal::verify(
        &serde_json::to_vec(receipt).unwrap(),
        &trust(&f["pin"]),
        now(),
    )
    .unwrap();
    assert!(t.packet.fresh(now()));
    assert!(!t.packet.fresh(now() + time::Duration::hours(1)));
    t.check_host(&receipt["result"]).unwrap();
    assert!(t.check_host(&Value::Null).is_err());
}
#[test]
fn refuses_wrong_role_key_issuer_revocation_and_signing_window() {
    let f = fixture();
    let raw = serde_json::to_vec(&f["receipt"]["packet"]).unwrap();
    for (field, value) in [
        ("role", json!("owner")),
        ("keyId", json!("key:other")),
        (
            "publicKeyDerHex",
            json!(format!("302a300506032b6570032100{}", "00".repeat(32))),
        ),
        ("producerInstance", json!("other")),
        ("proofRef", json!("proof:other")),
        ("revokedAt", json!("2026-09-03T12:00:00Z")),
        ("validFrom", json!("2026-09-05T00:00:00Z")),
        ("validUntil", json!("2026-09-03T11:59:59Z")),
    ] {
        let mut pin = f["pin"].clone();
        pin[field] = value;
        assert!(
            Packet::verify(&raw, &trust(&pin), now()).is_err(),
            "{field}"
        );
    }
    let t: Trust = serde_json::from_value(json!({"pins":[f["pin"],f["pin"]]})).unwrap();
    assert!(Packet::verify(&raw, &t, now()).is_err());
}
#[test]
fn rejects_duplicates_unknown_fields_and_changed_covered_bytes() {
    let f = fixture();
    let t = trust(&f["pin"]);
    let bytes = serde_json::to_string(&f["receipt"]["packet"]).unwrap();
    for altered in [
        bytes.replace(
            "\"operation\":\"sha256\"",
            "\"operation\":\"sha256\",\"operation\":\"sha256\"",
        ),
        bytes.replace("Hello,", "hello,"),
        bytes.replacen("\"analysis.read\"", "\"analysis.write\"", 1),
    ] {
        assert!(Packet::verify(altered.as_bytes(), &t, now()).is_err());
    }
    for path in [
        "/baseReceipt/outcome/disposition",
        "/result/outputDigest",
        "/receiptEvidence/attemptId",
        "/packet/invocation/audience",
    ] {
        let mut r = f["receipt"].clone();
        *r.pointer_mut(path).unwrap() = json!("other");
        assert!(
            Terminal::verify(&serde_json::to_vec(&r).unwrap(), &t, now()).is_err(),
            "{path}"
        );
    }
    // The terminal time is covered by the base digest, the sidecar's decision time is earlier.
    let mut pin = f["pin"].clone();
    pin["validUntil"] = json!("2026-09-03T12:00:00Z");
    assert!(
        Terminal::verify(
            &serde_json::to_vec(&f["receipt"]).unwrap(),
            &trust(&pin),
            now()
        )
        .is_err()
    );
}
