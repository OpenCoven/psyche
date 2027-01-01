#[test]
fn cross_revision_records() {
    let db = std::path::PathBuf::from(std::env::var_os("INTEROP_DB").unwrap());
    let p = packets(1);
    let q = proposal(1);
    let mode = std::env::var("INTEROP_MODE").unwrap();
    let view = || recover(&db, &p[0].approval, &pins());
    match mode.as_str() {
        "plain" | "delayed" | "pending" => {
            initialize(&db, &pins()).unwrap();
            send(&db, &p[0]).unwrap();
            send(&db, &p[1]).unwrap();
            if mode != "pending" {
                send(&db, &dated(&q, p[3].fact.clone(), p[0].at + 10)).unwrap();
                let delta = if mode == "plain" { 11 } else { 5 };
                send(&db, &dated(&q, p[4].fact.clone(), p[0].at + delta)).unwrap();
                send(&db, &p[5]).unwrap();
            }
        }
        "finish" => {
            assert!(send(&db, &p[1]).unwrap().replay);
            assert!(!send(&db, &p[3]).unwrap().replay);
            assert!(send(&db, &p[3]).unwrap().replay);
            assert_eq!(counts(&db), [1, 1, 1]);
        }
        "stale" => {
            assert_eq!(view(), Err(Denial::Stale));
            assert_eq!(send(&db, &p[3]), Err(Denial::Stale));
            assert_eq!(counts(&db), [1, 1, 1]);
            println!("legacy read and admission refused delayed ordering as Stale");
            return;
        }
        "read" => {}
        _ => panic!(),
    }
    let recovered = view().unwrap();
    assert_eq!(recovered.decision, Some(Approved));
    assert!(recovered.authorized_actions.is_empty());
    println!("history={}", serde_json::to_string(&recovered).unwrap());
}
