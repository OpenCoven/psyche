//! Opt-in stdio transform. No implicit runtime enrollment.
fn main() -> std::io::Result<()> {
    psyche_runtime::rehearsal::worker::run()
}
