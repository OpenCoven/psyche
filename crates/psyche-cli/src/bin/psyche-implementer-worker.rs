//! Installed reference implementer worker for the opt-in working-roles profile (#157).
use psyche_runtime::automation::review_worker::{Role, main as run};

fn main() -> std::io::Result<()> {
    run(Role::Implementer)
}
