//! Local historical inspection, without exposing parser or storage diagnostics.
use psyche_cli::{EXIT_OK, EXIT_UNAVAILABLE};
use psyche_runtime::finite::{Unavailable, readback::MAX_BYTES};
use std::{
    io::{self, Read},
    process::ExitCode,
};

pub(super) fn unavailable() -> ExitCode {
    println!(r#"{{"status":"unavailable"}}"#);
    ExitCode::from(EXIT_UNAVAILABLE)
}

pub(super) fn run(
    inspect: impl FnOnce(&[u8]) -> Result<serde_json::Value, Unavailable>,
) -> ExitCode {
    let mut bytes = Vec::new();
    if io::stdin()
        .lock()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return unavailable();
    }
    match inspect(&bytes) {
        Ok(value) => {
            println!("{value}");
            ExitCode::from(EXIT_OK)
        }
        Err(_) => unavailable(),
    }
}
