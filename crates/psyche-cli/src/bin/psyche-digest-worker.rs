//! Installed SHA-256 worker for the opt-in two-lane profile.
use psyche_runtime::automation::pair_worker::{Role, main as run};

fn main() -> std::io::Result<()> {
    run(Role::Digest)
}
