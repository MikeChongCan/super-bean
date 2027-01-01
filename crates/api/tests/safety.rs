use superbean_api::{Cell, Error, Load, Request, Step, load_text};
use superbean_plugin::Body;
use superbean_types::{MAX_VALUE_DEPTH, MetaSite, Value};

#[test]
fn safe_3_queries_and_printing_use_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let ledger = load_text(include_str!(
                "../../../tests/ledgers/safety/SAFE-3-good.bean"
            ))
            .unwrap();
            assert!(
                ledger
                    .print()
                    .unwrap()
                    .contains("Assets:Region:Branch:Desk")
            );
            let today = "2000-01-03";
            let query = format!("select {}1{} from #", "(".repeat(20), ")".repeat(20));
            assert_eq!(
                ledger.query(&query, today, false).unwrap().rows[0][0],
                Cell::Integer { value: "1".into() }
            );
            let query = format!("select {}1 from #", "1+".repeat(90));
            assert_eq!(
                ledger.query(&query, today, false).unwrap().rows[0][0],
                Cell::Integer { value: "91".into() }
            );
            let query = format!(
                "/* {} */ select true in (select true from #), 'it''s {}' from #",
                "select not ".repeat(1000),
                "select not ".repeat(1000)
            );
            assert_eq!(
                ledger.query(&query, today, false).unwrap().rows[0][0],
                Cell::Bool { value: true }
            );

            for query in [
                format!("select {}1{} from #", "(".repeat(2000), ")".repeat(2000)),
                format!("select {}1 from #", "1+".repeat(2000)),
                format!("select {}1 from #", "-".repeat(2000)),
                format!("select {}true from #", "not ".repeat(2000)),
                format!(
                    "{}select 1 from #{}",
                    "select * from (".repeat(2000),
                    ")".repeat(2000)
                ),
                format!("{}select 1 from #", "select 1 in ".repeat(2000)),
            ] {
                assert!(matches!(
                    ledger.query(&query, today, false),
                    Err(Error::Query(_))
                ));
            }
            let query = format!(
                "{}select true from #{}",
                "select true in (".repeat(4),
                (")".to_owned() + &" or false".repeat(90)).repeat(4)
            );
            assert!(matches!(
                ledger.query(&query, today, false),
                Err(Error::Query(reason)) if reason.contains("stack limit")
            ));
            assert!(ledger.query("select 1 from #", today, false).is_ok());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn safe_3_plugin_metadata_round_trips_and_prints_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let mut load = Load::new(Request::new("/one.bean", ["/"]));
            let Step::File(id, _) = load.step().unwrap() else {
                panic!("expected file request");
            };
            load.file(
                id,
                Ok(b"plugin \"test\"\n2000-01-01 open Assets:A\n"
                    .to_vec()
                    .into()),
            )
            .unwrap();
            let Step::Plugin(frame) = load.step().unwrap() else {
                panic!("expected plugin request");
            };
            let mut message = superbean_api::decode(&frame).unwrap();
            let Body::Run(request) = message.body else {
                panic!("expected run message");
            };
            let mut state = request.state;
            let inner = Value::Opaque {
                handle: 1,
                text: "deep leaf".into(),
            };
            let nested = (0..MAX_VALUE_DEPTH).fold(inner, |value, _| Value::List(vec![value]));
            state.entries[0]
                .meta
                .insert(MetaSite::Directive, "nested", nested)
                .unwrap();
            message.body = Body::Success(Box::new(state));
            load.plugin(&superbean_api::encode(&message).unwrap())
                .unwrap();
            let Step::Done(ledger) = load.step().unwrap() else {
                panic!("expected snapshot");
            };
            assert!(ledger.errors(0, 5).is_empty());
            assert_eq!(ledger.directives(0, 1).unwrap()[0].metadata.len(), 1);
            assert!(ledger.print().unwrap().contains("deep leaf"));
            assert!(
                ledger
                    .context("/one.bean", 2)
                    .unwrap()
                    .contains("deep leaf")
            );
            assert!(
                ledger
                    .query("select meta from #entries", "2000-01-02", false)
                    .unwrap()
                    .text
                    .contains("deep leaf")
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
