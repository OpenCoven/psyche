//! Historical supervision must never create, recover or duplicate an owner reservation.
#![allow(clippy::unwrap_used)]
use psyche_core::digest::Sha256Digest as Hash;
use psyche_store::automation::{
    self, Association, Error,
    rehearsal::{self, Seal},
};
use std::path::Path;

const BODY: &[u8] = br#"{"profile":"fixture","value":1}"#;
const TERMINAL: &[u8] = b"original terminal";
const DB: &str = "automation-rehearsal.sqlite3";

fn association(key: &str) -> Association<'_> {
    Association {
        producer: "producer",
        invocation: key,
        attempt: "first",
        packet: b"checker packet",
        pin: b"original pin",
    }
}
fn digest(value: &[u8]) -> Hash {
    Hash::from_raw_bytes(value)
}
fn reserve(dir: &Path, a: &Association<'_>) -> String {
    automation::reserve(dir, a, b"permit", |_| true)
        .unwrap()
        .execution
}
fn outcome() -> Seal {
    Seal {
        terminal: digest(TERMINAL),
        fingerprint: digest(b"retained attempt"),
    }
}
#[test]
fn a_missing_or_closed_parent_never_creates_supervision() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let key = rehearsal::invocation(BODY).unwrap();
    let a = association(&key);
    let record = |id: &str| {
        rehearsal::record(
            &dir,
            id,
            &a,
            &digest(b"binding"),
            &digest(b"host attempt"),
            BODY,
        )
    };
    assert!(rehearsal::lookup(&dir, "missing", &a).unwrap().is_none());
    assert!(record("missing").is_err());
    assert!(!dir.exists());
    let id = reserve(&dir, &a);
    assert!(record("unknown").is_err());
    assert!(
        rehearsal::record(
            &dir,
            &id,
            &a,
            &digest(b"binding"),
            &digest(b"host attempt"),
            b"{}"
        )
        .is_err()
    );
    assert!(rehearsal::seal(&dir, &id, &a, &outcome()).is_err());
    automation::retain(&dir, &a, &id, TERMINAL).unwrap();
    assert!(record(&id).is_err());
    assert!(rehearsal::seal(&dir, &id, &a, &outcome()).is_err());
    assert!(!dir.join(DB).exists());
    assert!(rehearsal::lookup(&dir, &id, &a).unwrap().is_none());
    assert_eq!(
        automation::lookup(&dir, &a)
            .unwrap()
            .unwrap()
            .receipt
            .as_deref(),
        Some(TERMINAL)
    );
}

#[test]
fn an_exact_early_sample_survives_reopen_and_only_its_own_terminal_seals_it() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().canonicalize().unwrap().join("data");
    let key = rehearsal::invocation(BODY).unwrap();
    let a = association(&key);
    let id = reserve(&dir, &a);
    let binding = digest(b"binding");
    let read = || rehearsal::lookup(&dir, &id, &a).unwrap().unwrap();
    let host = digest(b"host attempt");
    let append = || rehearsal::record(&dir, &id, &a, &binding, &host, BODY);
    append().unwrap();
    append().unwrap();
    assert_eq!(read().body, BODY);
    assert_eq!(read().embodiment, binding);
    assert!(read().seal.is_none());
    assert!(rehearsal::seal(&dir, &id, &a, &outcome()).is_err());
    assert!(rehearsal::record(&dir, &id, &a, &digest(b"other"), &host, BODY).is_err());
    assert!(rehearsal::record(&dir, &id, &a, &binding, &digest(b"other"), BODY).is_err());
    assert_eq!(read().attempt, host);
    let changed = br#"{"profile":"fixture","value":2}"#;
    let alternate = rehearsal::invocation(changed).unwrap();
    let second = Association {
        packet: b"second checker packet",
        attempt: "second",
        ..association(&alternate)
    };
    let another = reserve(&dir, &second);
    assert!(rehearsal::record(&dir, &another, &second, &binding, &host, changed).is_err());
    assert!(
        rehearsal::lookup(&dir, &another, &second)
            .unwrap()
            .is_none()
    );
    for changed in [
        Association {
            pin: b"rotated",
            ..association(&key)
        },
        Association {
            packet: b"changed",
            ..association(&key)
        },
        Association {
            attempt: "different",
            ..association(&key)
        },
        Association {
            producer: "other",
            ..association(&key)
        },
        Association {
            invocation: "other",
            ..association(&key)
        },
    ] {
        assert!(rehearsal::record(&dir, &id, &changed, &binding, &host, BODY).is_err());
        assert!(rehearsal::lookup(&dir, &id, &changed).is_err());
    }
    automation::retain(&dir, &a, &id, TERMINAL).unwrap();
    assert!(append().is_err());
    assert!(read().seal.is_none());
    let wrong = Seal {
        terminal: digest(b"other"),
        ..outcome()
    };
    assert!(rehearsal::seal(&dir, &id, &a, &wrong).is_err());
    for _ in 0..2 {
        rehearsal::seal(&dir, &id, &a, &outcome()).unwrap();
        assert_eq!(read().seal, Some(outcome()));
    }
    let different = Seal {
        fingerprint: digest(b"different"),
        ..outcome()
    };
    assert!(rehearsal::seal(&dir, &id, &a, &different).is_err());
    assert_eq!(read().seal, Some(outcome()));
    let db = rusqlite::Connection::open(dir.join(DB)).unwrap();
    for s in [
        "DELETE FROM captures",
        "UPDATE captures SET body=x'00'",
        "DELETE FROM seals",
        "UPDATE seals SET terminal='wrong'",
    ] {
        assert!(db.execute(s, []).is_err());
    }
    db.execute_batch("PRAGMA user_version=2;").unwrap();
    assert!(matches!(
        rehearsal::lookup(&dir, &id, &a),
        Err(Error::Storage)
    ));
    assert!(rehearsal::seal(&dir, &id, &a, &outcome()).is_err());
    assert_eq!(
        automation::lookup(&dir, &a)
            .unwrap()
            .unwrap()
            .receipt
            .as_deref(),
        Some(TERMINAL)
    );
}
#[test]
fn sample_commitments_require_bounded_canonical_json() {
    for bad in [
        &b""[..],
        b"null",
        b"[]",
        b"{}",
        br#"{"a":1,"a":2}"#,
        br#"{"a": 1}"#,
        br#"not json"#,
        &vec![b'a'; 4097],
    ] {
        assert!(rehearsal::invocation(bad).is_err());
    }
    assert_eq!(
        rehearsal::invocation(BODY).unwrap(),
        format!("dispatch:rehearsal:{}", digest(BODY).as_str())
    );
}
