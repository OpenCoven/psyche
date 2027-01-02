//! Sequence and packet properties independent of the admission implementation.
use super::*;
use proptest::prelude::*;

#[test]
fn all_answer_use_acknowledgement_and_revocation_orders_follow_the_same_model() {
    let mut permutations = 0;
    let events = [1, 3, 4, 5];
    for a in events {
        for b in events.into_iter().filter(|n| *n != a) {
            for c in events.into_iter().filter(|n| ![a, b].contains(n)) {
                let d = events.into_iter().find(|n| ![a, b, c].contains(n)).unwrap();
                let root = tempfile::tempdir().unwrap();
                let db = &root.path().join("private/state");
                initialize(db, &pins()).unwrap();
                let ps = packets(1);
                send(db, &ps[0]).unwrap();
                let order = [a, b, c, d];
                let mut accepted = vec![0];
                for i in order {
                    let expected = match i {
                        1 if accepted.contains(&5) => Err(Denial::Stale),
                        3 | 4 if !accepted.contains(&1) => Err(Denial::WrongContext),
                        3 if accepted.contains(&5) => Err(Denial::Stale),
                        _ => Ok(()),
                    };
                    let result = send(db, &ps[i]);
                    assert_eq!(
                        result.map(|o| assert!(!o.replay)),
                        expected,
                        "{order:?} event {i}"
                    );
                    if expected.is_ok() {
                        accepted.push(i);
                    }
                }
                let final_state = explanation::inspect(db, &ps[0].approval, &pins()).unwrap();
                assert_eq!(final_state.events.len(), accepted.len());
                assert!(final_state.decision.revoked.is_some());
                for (index, event) in accepted.iter().zip(&final_state.events) {
                    let outcome = admit(db, &raw(&ps[*index]), &pins(), |_| panic!()).unwrap();
                    assert!(outcome.replay);
                    assert_eq!(outcome.original, event.packet);
                    assert_eq!(outcome.recovery, final_state.decision);
                }
                let denied = if accepted.contains(&1) {
                    Denial::Conflict
                } else {
                    Denial::Stale
                };
                assert_eq!(send(db, &ps[2]), Err(denied));
                assert_eq!(
                    counts(db),
                    [
                        1,
                        u64::from(accepted.contains(&1)),
                        u64::from(accepted.contains(&3))
                    ]
                );
                assert_eq!(
                    explanation::inspect(db, &ps[0].approval, &pins()).unwrap(),
                    final_state
                );
                permutations += 1;
            }
        }
    }
    assert_eq!(permutations, 24);
    println!("verified {permutations} orderings with historical replay");
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 96,
        failure_persistence: None,
        .. ProptestConfig::default()
    })]
    #[test]
    fn canonical_packets_do_not_admit_a_one_bit_change(
        index in 0usize..6,
        offset in any::<u16>(),
        bit in 0u8..8,
    ){
        let original=&packets(1)[index];
        let mut wire=raw(original);
        let pos=usize::from(offset)%wire.len();
        wire[pos]^=1<<bit;
        prop_assert!(Packet::decode(&wire,&pins()).is_err());
    }
}
