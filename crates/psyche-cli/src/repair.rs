//! Stdin and one bounded JSON response. Exit zero means an observation was
//! readable, never permission to apply a repair.
use psyche_runtime::repair;
use std::{
    io::{self, Read},
    process::ExitCode,
};

pub(super) fn run(config: &psyche_config::Config, record: bool) -> ExitCode {
    let mut input = Vec::new();
    if io::stdin()
        .lock()
        .take(repair::MAX_BYTES as u64 + 1)
        .read_to_end(&mut input)
        .is_err()
    {
        return super::finite::unavailable();
    }
    match repair::run(config, &input, record) {
        Ok(view) => {
            println!("{view}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            println!("{}", serde_json::json!({"status":reason}));
            ExitCode::from(psyche_cli::EXIT_CHECK_FAILED)
        }
    }
}
