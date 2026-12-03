use psyche_store::{
    Store,
    receipt_verification::{VerificationDecision as D, VerificationEvidence, VerificationInput},
};
use std::{env, fs, path::Path};

fn main() {
    let args: Vec<_> = env::args().collect();
    let dir = Path::new(&args[1]);
    let input = Path::new(&args[2]);
    let outcome = &args[3];
    let get = |name: &str| fs::read(input.join(name)).unwrap();
    let mut store = Store::open(&dir.join("psyche.sqlite3")).unwrap();
    let initial = VerificationInput {
        request: get("request.json"),
        context: get("context.json"),
        allowed_signers: get("allowed_signers"),
    };
    let id = store
        .register_verification(&initial)
        .unwrap()
        .verification_id;
    if outcome != "registration" {
        let mut e = VerificationEvidence {
            receipt: Some(get("receipt.json")),
            binding: Some(get("binding.json")),
            signature: Some(get("binding.sig")),
        };
        store
            .append_verification(&id, &e, D::BindingVerified)
            .unwrap();
        if outcome == "quarantined" {
            e.receipt.as_mut().unwrap().push(b'\n');
            store
                .append_verification(&id, &e, D::ConflictingEvidence)
                .unwrap();
        }
    }
    let summary = store.inspect_verification(&id).unwrap();
    println!(
        "id={} observations={} quarantines={} decision={} original={:?}",
        id,
        summary.observation_count,
        summary.quarantine_count,
        summary.decision.code(),
        summary.original_receipt_digest
    );
    store.checkpoint().unwrap();
}
