//! Owner-local replay of the immutable reservation, host result and verified receipt facts.
use super::{Error, Packet};
use psyche_core::{contracts::strict_json, digest::canonical_bytes};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const REQUEST: &str = "psyche.automation.events.request.v1";
pub(super) const PAGE: &str = "psyche.automation.events.page.v1";
pub(super) const MAX_QUERY_BYTES: u64 = 4096;
const MAX_PAGE_BYTES: usize = 8192;
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
pub(super) enum Committed {
    Reservation = 1,
    HostResult = 2,
    VerifiedReceipt = 3,
}

const KINDS: [&str; 3] = ["reserved", "result_available", "receipt_verified"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Query {
    profile: String,
    execution_id: String,
    cursor: Option<Cursor>,
    limit: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Cursor {
    stream_id: String,
    sequence: u64,
    epoch: u64,
}

impl Query {
    pub(super) fn parse(raw: &[u8]) -> Result<Self, Error> {
        let value = strict_json(raw).map_err(|_| Error::EventRequest)?;
        if value.get("cursor").is_none() {
            return Err(Error::EventRequest);
        }
        let query: Self = serde_json::from_value(value).map_err(|_| Error::EventRequest)?;
        if query.profile != REQUEST {
            return Err(Error::EventProfile);
        }
        if !(1..=8).contains(&query.limit)
            || query.execution_id.is_empty()
            || query.execution_id.len() > 200
            || !query.execution_id.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::EventRequest);
        }
        if let Some(cursor) = &query.cursor {
            let hex = cursor
                .stream_id
                .strip_prefix("sha256:")
                .ok_or(Error::EventRequest)?;
            if hex.len() != 64
                || !hex
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || cursor.sequence > MAX_SAFE_INTEGER
                || cursor.epoch > MAX_SAFE_INTEGER
            {
                return Err(Error::EventRequest);
            }
        }
        Ok(query)
    }

    pub(super) fn page(
        &self,
        packet: &Packet,
        execution: &str,
        committed: Committed,
        epoch: u64,
    ) -> Result<Value, Error> {
        let high = committed as usize;
        if self.execution_id != execution {
            return Err(psyche_coven::automation::Error::Conflict.into());
        }
        let (producer, invocation, attempt) = packet.identity()?;
        let stream = json!({"producerInstance":producer, "invocationKey":invocation, "attemptId":attempt,
            "executionId":execution, "requestDigest":packet.request_digest()?});
        let bytes = canonical_bytes(&stream).map_err(|_| Error::Host)?;
        let stream_id = format!("sha256:{:x}", Sha256::digest(bytes));
        let after = match &self.cursor {
            None => 0,
            Some(c) => {
                if c.stream_id != stream_id {
                    return Err(psyche_coven::automation::Error::Conflict.into());
                }
                if c.epoch < epoch {
                    return Err(Error::CursorExpired);
                }
                if c.epoch > epoch {
                    return Err(Error::EventRequest);
                }
                if c.sequence > high as u64 {
                    return Err(Error::CursorAhead);
                }
                c.sequence as usize
            }
        };
        let end = high.min(after + self.limit);
        let events: Vec<_> = (after..end)
            .map(|i| {
                json!({
                    "streamId":stream_id,"sequence":i+1,"kind":KINDS[i]
                })
            })
            .collect();
        let page = json!({"profile":PAGE,"stream":stream,"streamId":stream_id,"after":after,
            "events":events,"cursor":{"streamId":stream_id,"sequence":end,"epoch":epoch},"hasMore":end<high});
        if serde_json::to_vec(&page).map_err(|_| Error::Host)?.len() > MAX_PAGE_BYTES {
            return Err(Error::Host);
        }
        Ok(page)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "fixed event vectors and validation assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn event_queries_require_closed_bounded_wire_types() {
        let golden: Value = serde_json::from_slice(include_bytes!(
            "../../../../profiles/authenticated-automation/events/golden.json"
        ))
        .unwrap();
        let good = &golden["query"];
        assert!(Query::parse(&serde_json::to_vec(good).unwrap()).is_ok());
        for (key, value) in [
            ("limit", json!(0)),
            ("limit", json!(9)),
            ("limit", json!(1.0)),
            ("limit", json!(true)),
            ("limit", json!(-1)),
            ("executionId", json!("foreign\nkey")),
            ("unknown", json!(null)),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(matches!(
                Query::parse(&serde_json::to_vec(&bad).unwrap()),
                Err(Error::EventRequest)
            ));
        }
        let mut missing = good.clone();
        missing.as_object_mut().unwrap().remove("cursor");
        assert!(matches!(
            Query::parse(&serde_json::to_vec(&missing).unwrap()),
            Err(Error::EventRequest)
        ));
        for (key, value) in [
            ("streamId", json!("not-a-digest")),
            ("epoch", json!(-1)),
            ("epoch", json!(true)),
            ("sequence", json!(MAX_SAFE_INTEGER + 1)),
            ("sequence", json!(3.0)),
            ("extra", Value::Null),
        ] {
            let mut bad = good.clone();
            bad["cursor"] = golden["page"]["cursor"].clone();
            bad["cursor"][key] = value;
            assert!(matches!(
                Query::parse(&serde_json::to_vec(&bad).unwrap()),
                Err(Error::EventRequest)
            ));
        }
        let duplicated = serde_json::to_string(good)
            .unwrap()
            .replace("\"cursor\":", "\"cursor\":null,\"cursor\":");
        assert!(matches!(
            Query::parse(duplicated.as_bytes()),
            Err(Error::EventRequest)
        ));
    }
}
