//! Local operator transport for the bounded authenticated automation profile.
use clap::Subcommand;
use psyche_config::Config;
use psyche_runtime::automation::{self, Operation};
use serde_json::json;
use std::{path::PathBuf, process::ExitCode};

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Reopen an existing mapping or negotiate fresh execution with the live producer.
    Adopt {
        #[arg(long)]
        packet: PathBuf,
        /// Request a one-use producer permit over standard input and output for a new execution,
        /// and one more for each worker assignment of a pair.
        #[arg(long)]
        live: bool,
    },
    /// Look up the original execution and any verified receipt without dispatching.
    Lookup {
        #[arg(long)]
        packet: PathBuf,
    },
    /// Inspect a deterministic review by original execution and signed text digest.
    ReviewInspect {
        #[arg(long)]
        packet: PathBuf,
        #[arg(long)]
        execution_id: String,
        #[arg(long)]
        proposal_digest: String,
    },
    /// Read a bounded page of redacted events for the existing authenticated execution.
    Events {
        #[arg(long)]
        packet: PathBuf,
        #[arg(long)]
        query: PathBuf,
    },
    /// Verify and retain a terminal receipt packet against the local execution.
    Verify {
        #[arg(long)]
        receipt: PathBuf,
    },
    /// Count entries observed by the digest host.
    HostCount,
    /// Advertise the installed two-lane worker pins and their observed entry counts.
    PairHostCount {
        /// Pair profile to advertise. Omit for the original two-lane profile.
        #[arg(long)]
        profile: Option<String>,
    },
    /// Admit one protected request or owner approval for a verified pair.
    ProtectedStep {
        #[arg(long)]
        packet: PathBuf,
    },
    /// Recover the pending or applied outcome from its original signed request.
    ProtectedLookup {
        #[arg(long)]
        packet: PathBuf,
    },
    /// Reserve potential protected issuance before a producer signs an approval.
    ProtectedReserveApproval {
        #[arg(long)]
        packet: PathBuf,
    },
    /// Record a signed no-effect expiry or owner withdrawal on its original request.
    ProtectedClose {
        #[arg(long)]
        packet: PathBuf,
    },
    /// Count committed fixture markers in the protected ledger.
    ProtectedCount,
}
pub(crate) fn run(config: &Config, command: Command) -> ExitCode {
    let (op, live) = match &command {
        Command::Adopt { packet, live } => (Operation::Adopt(packet), *live),
        Command::Lookup { packet } => (Operation::Lookup(packet), false),
        Command::ReviewInspect {
            packet,
            execution_id,
            proposal_digest,
        } => (
            Operation::ReviewInspect {
                packet,
                execution_id,
                proposal_digest,
            },
            false,
        ),
        Command::Events { packet, query } => (Operation::Events(packet, query), false),
        Command::Verify { receipt } => (Operation::Verify(receipt), false),
        Command::HostCount => (Operation::HostCount, false),
        Command::ProtectedStep { packet } => (Operation::ProtectedStep(packet), false),
        Command::ProtectedLookup { packet } => (Operation::ProtectedLookup(packet), false),
        Command::ProtectedClose { packet } => (Operation::ProtectedClose(packet), false),
        Command::ProtectedReserveApproval { packet } => {
            (Operation::ProtectedReserveApproval(packet), false)
        }
        Command::ProtectedCount => (Operation::ProtectedCount, false),
        Command::PairHostCount { profile } => (Operation::PairHostCount(profile.as_deref()), false),
    };
    let result = automation::run(
        config,
        op,
        live.then_some(automation::LiveExchange { ask, listen }),
    );
    let (report, code) = match result {
        // A terminated worker is not a result: it exits like an unresolved execution.
        Ok(report)
            if report["status"] != "indeterminate" && report["status"] != "worker_terminated" =>
        {
            (report, psyche_cli::EXIT_OK)
        }
        Ok(report) => (report, psyche_cli::EXIT_UNAVAILABLE),
        Err(code) => (
            json!({"status":code.to_string()}),
            psyche_cli::EXIT_CHECK_FAILED,
        ),
    };
    println!("{report}");
    ExitCode::from(code)
}

/// Lines from the live producer, read by one long-lived thread for the whole process. Pipe
/// reads can remain blocked if the peer stalls; the one-shot process exits on its bounded
/// waits, and no stored authority survives an unfinished exchange. `None` marks the end of
/// usable input: end of file, a read error or an overlong line.
fn producer() -> &'static std::sync::Mutex<std::sync::mpsc::Receiver<Option<Vec<u8>>>> {
    use std::io::{self, BufRead, Read};
    use std::sync::{Mutex, OnceLock, mpsc};
    static LINES: OnceLock<Mutex<mpsc::Receiver<Option<Vec<u8>>>>> = OnceLock::new();
    LINES.get_or_init(|| {
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut stdin = io::stdin().lock();
            loop {
                let mut frame = Vec::new();
                let read = (&mut stdin).take(8193).read_until(b'\n', &mut frame);
                let complete = read.is_ok() && frame.len() <= 8192 && frame.last() == Some(&b'\n');
                if send.send(complete.then_some(frame)).is_err() || !complete {
                    return;
                }
            }
        });
        Mutex::new(receive)
    })
}

fn ask(challenge: &serde_json::Value) -> Result<Vec<u8>, automation::Error> {
    use std::io::{self, Write};
    use std::time::Duration;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{challenge}")
        .and_then(|()| stdout.flush())
        .map_err(|_| automation::Error::Exchange)?;
    drop(stdout);
    let lines = producer().lock().map_err(|_| automation::Error::Exchange)?;
    lines
        .recv_timeout(Duration::from_secs(10))
        .ok()
        .flatten()
        .ok_or(automation::Error::Exchange)
}

fn listen() -> automation::Listen {
    use std::sync::mpsc::TryRecvError;
    let Ok(lines) = producer().lock() else {
        return automation::Listen::Closed;
    };
    match lines.try_recv() {
        Ok(Some(line)) => automation::Listen::Line(line),
        Ok(None) | Err(TryRecvError::Disconnected) => automation::Listen::Closed,
        Err(TryRecvError::Empty) => automation::Listen::Quiet,
    }
}
