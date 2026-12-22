//! `psyche` — the operator-facing command line.
//!
//! Argument parsing and dispatch only; the work lives in the `psyche_cli`
//! library, which `psyched` links too.
//!
//! Nothing here reaches the network or reads a credential: every subcommand in
//! this slice is local, so `psyche doctor` is usable on a machine that has never
//! been given a Telegram token. See [`psyche_cli::doctor`] for the rules
//! governing what may be printed.

use std::path::PathBuf;
use std::process::ExitCode;

mod automation;
mod finite;
mod repair;
mod verification;

use clap::{Parser, Subcommand};
// From the `psyche_cli` library target, which `psyched` also links. See that
// crate root for why the daemon path and the log subscriber are shared rather
// than reimplemented per binary.
use psyche_cli::{
    EXIT_CHECK_FAILED, EXIT_CONFIG, EXIT_OK, EXIT_UNAVAILABLE, daemon, doctor, logging, status,
};

#[derive(Debug, Parser)]
#[command(name = "psyche", version, about = "Psyche familiar runtime")]
struct Cli {
    /// Configuration file. Resolution order: --config, $PSYCHE_CONFIG,
    /// ./psyche.toml.
    ///
    /// Accepted on either side of the subcommand.
    ///
    /// The default is relative to the working directory, which a systemd system
    /// unit leaves at `/`. Set $PSYCHE_CONFIG or pass --config in a unit file or
    /// a container, or the path resolves to /psyche.toml.
    //
    // Doc comment above is operator-facing and reaches `--help` verbatim, so the
    // rationale lives down here instead:
    //
    // `global` collapses what were four identical per-subcommand declarations
    // and the four-arm match that existed only to pull the value back out of
    // them, and makes `psyche --config X status` parse — it reads as the natural
    // order and used to be a usage error. Backwards compatible either way.
    //
    // Deliberately no XDG or `/etc` lookup: deferred to the packaging work, not
    // rejected.
    #[arg(
        long,
        global = true,
        env = "PSYCHE_CONFIG",
        default_value = "psyche.toml"
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Retain one signed observation of a closed repair exercise from stdin.
    RepairRecord,
    /// Inspect an independently pinned historical repair tip on stdin.
    RepairInspect,
    /// Inspect historical finite terms against ordered fingerprints from stdin.
    FiniteInspect,
    /// Compare two sealed historical rehearsal attempts pinned on stdin.
    RehearsalInspect,
    /// Adopt or verify one owner-local authenticated Coven automation.
    Automation {
        #[command(subcommand)]
        command: automation::Command,
    },
    /// Submit and inspect experimental Build receipt verification requests.
    Verification {
        #[command(subcommand)]
        command: verification::Command,
    },
    /// Start the daemon in the foreground. Equivalent to running `psyched`.
    Start {
        /// Start, then immediately shut down. Used by tests and smoke checks so
        /// the full lifecycle runs without needing a signal.
        #[arg(long)]
        shutdown_after_start: bool,
    },
    /// Not implemented in this build: there is no daemon IPC yet.
    ///
    /// The help text says so because the command cannot do it. It used to
    /// promise a graceful shutdown and exit 0 having done nothing, which is what
    /// `psyche stop && deploy` reads as success.
    Stop,
    /// Report daemon state. This build cannot observe one — there is no daemon
    /// IPC — so it reports why instead.
    Status {
        /// Emit a `psyche.status.v1` document on stdout instead of a line of
        /// prose.
        #[arg(long)]
        json: bool,
    },
    /// Run local, credential-free environment checks.
    Doctor {
        /// Emit a `psyche.doctor.v1` document on stdout instead of one line per
        /// check.
        ///
        /// The line format is what an operator would otherwise `grep`, and a
        /// format that gets grepped is frozen whether or not anyone decided to
        /// freeze it.
        #[arg(long)]
        json: bool,
    },
}

/// Loads the configuration, runs every check against whatever came back, prints
/// the report, and returns the code that describes it.
///
/// The load result is passed into [`doctor::run`] rather than unwrapped here:
/// a configuration that will not load is the case `doctor` most exists for, and
/// the command has to have something to say about it beyond one raw error.
///
/// Three outcomes, three codes. `EXIT_CONFIG` means the file is wrong;
/// `EXIT_CHECK_FAILED` means the file was fine and something it describes is
/// not. An operator scripting this could not previously tell them apart.
fn doctor_command(path: &std::path::Path, json: bool) -> ExitCode {
    let loaded = psyche_config::load_path(path);
    let checks = doctor::run(path, loaded.as_ref());

    // stdout: the report *is* this command's output, and `doctor > report.txt`
    // has to capture all of it. The failure reason travels inside the `config`
    // check rather than being duplicated onto stderr.
    print!(
        "{}",
        if json {
            doctor::render_json(&checks) + "\n"
        } else {
            doctor::render_text(&checks)
        }
    );

    if loaded.is_err() {
        ExitCode::from(EXIT_CONFIG)
    } else if doctor::failures(&checks) > 0 {
        ExitCode::from(EXIT_CHECK_FAILED)
    } else {
        ExitCode::from(EXIT_OK)
    }
}

/// `unwrap`/`expect` are denied outside tests, so every failure path here
/// returns a named exit code after rendering the error with `Display`. The codes
/// are defined and documented in [`psyche_cli`]; nothing here invents one.
///
/// `Display`, never `{:?}`: `psyche_config::ConfigError` reduces every
/// deserializer error to a payload-free message at one place inside that crate,
/// and holds no `toml::de::Error` — whose own `Debug` would carry the entire
/// configuration file, secrets included.
///
/// `#[tokio::main]` on the whole binary rather than an executor built inside the
/// `Start` arm, so `psyche start` and `psyched` run the daemon on an identically
/// configured one. Two independently built executors are the same drift risk
/// that makes `daemon.rs` and `logging.rs` shared files. The cost is that
/// `doctor` and `status` construct an executor they never use.
#[tokio::main]
async fn main() -> ExitCode {
    logging::install();
    let cli = Cli::parse();

    let path = cli.config;

    // `doctor` is dispatched *before* the load, and is the only subcommand that
    // is. Loading first short-circuited it on exactly the input it exists to
    // explain: `psyche doctor --config /nope.toml` printed one raw `ConfigError`
    // and exited with zero checks run, which also left the `config` check
    // vacuous — it could only ever report `ok`.
    //
    // Taken out of `cli.command` here rather than matched again below, so the
    // match that follows has no `Doctor` arm to write. A dead arm returning a
    // code nothing can observe is the same kind of defect as a command that
    // reports a state it did not measure.
    let command = match cli.command {
        Command::Doctor { json } => return doctor_command(&path, json),
        other => other,
    };

    let config = match psyche_config::load_path(&path) {
        Ok(c) => c,
        Err(_)
            if matches!(
                command,
                Command::FiniteInspect
                    | Command::RehearsalInspect
                    | Command::RepairInspect
                    | Command::RepairRecord
            ) =>
        {
            return finite::unavailable();
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(EXIT_CONFIG);
        }
    };

    // The path is argv, not configuration content. `?config` is deliberately not
    // recorded: `Config`'s `Debug` redacts today, but this crate does not print
    // structs it does not own.
    if !matches!(
        command,
        Command::FiniteInspect
            | Command::RehearsalInspect
            | Command::RepairInspect
            | Command::RepairRecord
    ) {
        tracing::debug!(path = %path.display(), "configuration loaded");
    }

    match command {
        Command::RepairRecord => repair::run(&config, true),
        Command::RepairInspect => repair::run(&config, false),
        Command::FiniteInspect => finite::run(|input| {
            psyche_runtime::finite::readback::inspect(
                &config.data_dir.join("psyche.sqlite3"),
                input,
            )
        }),
        Command::RehearsalInspect => {
            finite::run(|input| psyche_runtime::rehearsal::readback::inspect(&config, input))
        }
        Command::Automation { command } => automation::run(&config, command),
        Command::Verification { command } => verification::run(&config, command),
        // Returned by the match above, which is the only way `command` is
        // bound. Exhaustiveness still demands the arm; `unreachable!` is the
        // honest thing to put in it, and it names the reason so the next reader
        // does not try to write a test that reaches here.
        Command::Doctor { .. } => {
            unreachable!("doctor is dispatched before the configuration load")
        }
        Command::Status { json } => {
            // Nothing was observed, and this build has no way to observe
            // anything: `status` runs in a different process from the daemon and
            // there is no IPC. Which is why it reports a *reason* rather than a
            // state — see `psyche_cli::status` for why the caveat is structural.
            let observation = status::Observation::Unobserved(status::Unobserved::NoIpc);
            print!(
                "{}",
                if json {
                    status::render_json(&observation) + "\n"
                } else {
                    status::render_text(&observation)
                }
            );
            ExitCode::from(EXIT_OK)
        }
        Command::Start {
            shutdown_after_start,
            ..
        } => daemon::run(config, shutdown_after_start).await,
        Command::Stop => {
            // Non-zero, because nothing was stopped. The previous form printed
            // "no running daemon to stop" and exited 0, which a rolling restart
            // scripted as `psyche stop && deploy` reads as "the old daemon is
            // gone". It is not gone; this build has no way to ask it.
            eprintln!("stop is not implemented in this build (no daemon IPC)");
            ExitCode::from(EXIT_UNAVAILABLE)
        }
    }
}
