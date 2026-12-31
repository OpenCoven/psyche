//! Optional in-process bridge for adapters that may block. The caller owns
//! the bounded queue and signer lifecycle. No worker or transport is started.
//! Deadlines cover the wait for proofs, not SQLite work or reply delivery.

use super::{Denial, Outcome, Pins, Recovery, Result};
use std::{
    path::Path,
    sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    time::{Duration, Instant},
};

/// The signer can decline or report stale authority. Only the reader can
/// diagnose storage failure or corrupt evidence.
#[derive(Debug)]
pub enum Refusal {
    Policy,
    Stale,
}

type Reply<const N: usize> = std::result::Result<[[u8; 64]; N], Refusal>;

/// A one-use challenge. N is two for eligibility, one for discovery.
/// A dropped receiver means the signer must discard any late response.
pub struct Challenge<const N: usize> {
    pub message: Vec<u8>,
    pub deadline: Instant,
    reply: SyncSender<Reply<N>>,
}

impl<const N: usize> std::fmt::Debug for Challenge<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Challenge")
            .field("required", &N)
            .finish_non_exhaustive()
    }
}

impl<const N: usize> Challenge<N> {
    /// Delivery to the waiting caller never establishes durable admission.
    pub fn respond(self, proofs: Reply<N>) -> bool {
        Instant::now() < self.deadline && self.reply.try_send(proofs).is_ok()
    }
}

fn request<const N: usize>(
    signer: &SyncSender<Challenge<N>>,
    deadline: Instant,
    message: &[u8],
) -> Result<[[u8; 64]; N]> {
    let deadline = deadline.min(Instant::now() + Duration::from_secs(30));
    if Instant::now() >= deadline {
        return Err(Denial::SignerTimeout);
    }
    let (reply, result) = sync_channel(1);
    signer
        .try_send(Challenge {
            message: message.to_vec(),
            deadline,
            reply,
        })
        .map_err(|_| Denial::SignerUnavailable)?;
    let received = result.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    if Instant::now() >= deadline {
        return Err(Denial::SignerTimeout);
    }
    received
        .map_err(|error| match error {
            RecvTimeoutError::Timeout => Denial::SignerTimeout,
            RecvTimeoutError::Disconnected => Denial::SignerUnavailable,
        })?
        .map_err(|refusal| match refusal {
            Refusal::Policy => Denial::Policy,
            Refusal::Stale => Denial::Stale,
        })
}

/// Nonblocking enqueue, at most 30 seconds waiting for fresh Threads and
/// Coven signatures. Historical replay never contacts the signer.
pub fn admit(
    path: &Path,
    raw: &[u8],
    pins: &Pins,
    signer: &SyncSender<Challenge<2>>,
    deadline: Instant,
) -> Result<Outcome> {
    super::admit(path, raw, pins, |message| {
        Ok(request(signer, deadline, message)?.map(Vec::from).to_vec())
    })
}

/// Require a new Threads proof even when the store has no approvals.
pub fn discover(
    path: &Path,
    pins: &Pins,
    signer: &SyncSender<Challenge<1>>,
    deadline: Instant,
) -> Result<Vec<Recovery>> {
    super::discover(path, pins, |message| {
        let [signature] = request(signer, deadline, message)?;
        Ok(signature.to_vec())
    })
}
