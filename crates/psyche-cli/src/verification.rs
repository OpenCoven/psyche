//! Operator interface to the experimental receipt verification workflow.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Subcommand;
use psyche_cli::{EXIT_CHECK_FAILED, EXIT_OK};
use psyche_config::Config;
use psyche_runtime::receipt_verification::{self, VerificationError};

#[derive(Debug, Subcommand)]
pub(super) enum Command {
    /// Register the original operation and its independently trusted issuer policy.
    Submit {
        /// Original canonical Psyche execution request.
        #[arg(long)]
        request: PathBuf,
        /// Expected task, operation references and outcome from the native reader.
        #[arg(long)]
        context: PathBuf,
        /// Operator-controlled OpenSSH allowed-signers policy.
        #[arg(long)]
        allowed_signers: PathBuf,
    },
    /// Verify supplied evidence against the registered operation.
    Supply {
        /// Verification ID printed by submit.
        id: String,
        /// Extracted verify-build-binding executable for this host's pinned kit.
        #[arg(long)]
        verifier: PathBuf,
        /// Exact bytes of the native journal receipt.
        #[arg(long)]
        receipt: Option<PathBuf>,
        /// Detached canonical Psyche-to-Build binding.
        #[arg(long)]
        binding: Option<PathBuf>,
        /// Detached issuer signature over the binding.
        #[arg(long)]
        signature: Option<PathBuf>,
    },
    /// List saved requests in verification ID order.
    List {
        /// Resume after this verification ID (next_after from the preceding page).
        #[arg(long)]
        after: Option<String>,
        /// Maximum number of registrations to show (1–100).
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=100))]
        limit: u16,
    },
    /// Reopen the original registration, ordered observations and current decision.
    History {
        /// Verification ID from submit or list.
        id: String,
    },
    /// Reopen the durable request, latest decision and original receipt digest.
    Show {
        /// Verification ID printed by submit.
        id: String,
    },
}

pub(super) fn run(config: &Config, command: Command) -> ExitCode {
    execute(config, command).unwrap_or_else(|error| {
        eprintln!("{error}");
        EXIT_CHECK_FAILED.into()
    })
}

fn execute(config: &Config, command: Command) -> Result<ExitCode, VerificationError> {
    let is_supply = matches!(command, Command::Supply { .. });
    let report = match command {
        Command::Submit {
            request,
            context,
            allowed_signers,
        } => receipt_verification::submit(config, &request, &context, &allowed_signers),
        Command::Supply {
            id,
            verifier,
            receipt,
            binding,
            signature,
        } => receipt_verification::supply(
            config,
            &id,
            &verifier,
            receipt.as_deref(),
            binding.as_deref(),
            signature.as_deref(),
        ),
        Command::Show { id } => receipt_verification::inspect(config, &id),
        Command::List { after, limit } => {
            let page = receipt_verification::list(config, after.as_deref(), limit)?;
            return Ok(print_json(serde_json::to_string_pretty(&page), EXIT_OK));
        }
        Command::History { id } => {
            let history = receipt_verification::history(config, &id)?;
            return Ok(print_json(serde_json::to_string_pretty(&history), EXIT_OK));
        }
    }?;
    let code = if is_supply && !report.is_verified() {
        EXIT_CHECK_FAILED
    } else {
        EXIT_OK
    };
    Ok(print_json(serde_json::to_string(&report), code))
}

fn print_json(json: serde_json::Result<String>, code: u8) -> ExitCode {
    match json {
        Ok(json) => {
            println!("{json}");
            code.into()
        }
        Err(_) => {
            eprintln!("unable to render verification report");
            EXIT_CHECK_FAILED.into()
        }
    }
}
