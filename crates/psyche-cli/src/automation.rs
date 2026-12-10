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
    let result = automation::run(config, op, live.then_some(exchange));
    let (report, code) = match result {
        Ok(report) if report["status"] != "indeterminate" => (report, psyche_cli::EXIT_OK),
        Ok(report) => (report, psyche_cli::EXIT_UNAVAILABLE),
        Err(code) => (
            json!({"status":code.to_string()}),
            psyche_cli::EXIT_CHECK_FAILED,
        ),
    };
    println!("{report}");
    ExitCode::from(code)
}

fn exchange(challenge: &serde_json::Value) -> Result<Vec<u8>, automation::Error> {
    use std::io::{self, BufRead, Read, Write};
    use std::{sync::mpsc, thread, time::Duration};
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{challenge}")
        .and_then(|()| stdout.flush())
        .map_err(|_| automation::Error::Exchange)?;
    drop(stdout);
    // Pipe reads can remain blocked if the peer stalls. The one-shot process has one bounded
    // reader and exits on timeout. No stored authority survives the unfinished exchange.
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut frame = Vec::new();
        let read = io::stdin().lock().take(8193).read_until(b'\n', &mut frame);
        let complete = read.is_ok() && frame.len() <= 8192 && frame.last() == Some(&b'\n');
        let _ = send.send(complete.then_some(frame));
    });
    receive
        .recv_timeout(Duration::from_secs(10))
        .ok()
        .flatten()
        .ok_or(automation::Error::Exchange)
}
