use superbean_engine::{Load, Request, Step, load_string};
use superbean_plugin::Body;
use superbean_types::{Entry, ErrorCode, MetaSite, Source, Value};

#[test]
fn safe_3_plugin_state_with_oversized_accounts_or_metadata_is_rejected() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            for (reason, account) in [
                ("account", Some(format!("Assets{}", ":A".repeat(256)))),
                ("account", Some(format!("Assets:{}", "A".repeat(4090)))),
                ("metadata", None),
            ] {
                let mut load = Load::new(Request::new("/main", ["/"]));
                let Step::NeedFile { id, .. } = load.step() else {
                    panic!("expected source request");
                };
                let source = b"plugin \"first\"\nplugin \"second\"\n2000-01-01 open Assets:A\n";
                load.resume_file(id, Ok(source.to_vec().into())).unwrap();
                let Step::NeedPlugin { mut message } = load.step() else {
                    panic!("expected first plugin");
                };
                let Body::Run(request) = message.body else {
                    panic!("expected plugin request");
                };
                let mut state = request.state;
                let entry = &mut state.entries[0];
                entry.source = Source::plugin("first", 42);
                if let Some(oversized) = account {
                    let Entry::Open { account, .. } = &mut entry.entry else {
                        panic!("expected open");
                    };
                    *account = oversized.into();
                } else {
                    let oversized =
                        (0..20_000).fold(Value::Null, |value, _| Value::List(vec![value]));
                    entry
                        .meta
                        .insert(MetaSite::Directive, "nested", oversized)
                        .unwrap();
                }
                message.body = Body::Success(Box::new(state));
                load.resume_plugin(message).unwrap();

                let Step::NeedPlugin { mut message } = load.step() else {
                    panic!("expected second plugin");
                };
                let Body::Run(request) = message.body else {
                    panic!("expected plugin request");
                };
                assert_eq!(request.state.entries[0].source, Source::file("/main", 3));
                assert!(request.state.entries[0].meta.iter().next().is_none());
                assert_eq!(request.state.diagnostics.len(), 1);
                let error = &request.state.diagnostics[0];
                assert_eq!(error.code, ErrorCode::Plugin);
                assert_eq!(error.source, Source::plugin("first", 42));
                assert!(error.message.contains(reason));
                message.body = Body::Success(Box::new(request.state));
                load.resume_plugin(message).unwrap();
                let Step::Done(snapshot) = load.step() else {
                    panic!("expected completed snapshot");
                };
                assert_eq!(snapshot.entries().len(), 1);
                assert_eq!(snapshot.errors().len(), 1);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn safe_3_native_plugin_configuration_is_bounded_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let data = "2000-01-01 open Assets:A\n2000-01-01 open Equity:A\n2000-01-02 *\n  Assets:A 1 USD\n  Equity:A\n";
            for depth in [20, 127, 20_000] {
                let regex = format!("{}Assets:A{}", "(".repeat(depth), ")".repeat(depth));
                let snapshot = load_string(&format!(
                    "plugin \"beancount.plugins.onecommodity\" \"{regex}\"\n{data}"
                ))
                .unwrap();
                assert_eq!(snapshot.errors().is_empty(), depth != 20_000);
                assert_eq!(snapshot.entries().len(), 3);
            }
            for depth in [20, 64, 65, 20_000] {
                let config = format!("{}None{}", "[".repeat(depth), "]".repeat(depth));
                let snapshot = load_string(&format!(
                    "plugin \"beancount.plugins.commodity_attr\" \"{config}\"\n{data}"
                ))
                .unwrap();
                assert_eq!(snapshot.errors().len(), 1);
                assert_eq!(
                    snapshot.errors()[0].class(),
                    if depth <= 64 { "ConfigError" } else { "LoadError" }
                );
                assert_eq!(snapshot.entries().len(), 3);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn safe_3_native_plugin_cannot_commit_an_oversized_generated_account() {
    let config = format!("Equity{}", ":A".repeat(255));
    let input = format!(
        "plugin \"beancount.plugins.currency_accounts\" \"{config}\"\n\
         2000-01-01 open Assets:A\n\
         2000-01-01 open Assets:B\n\
         2000-01-02 *\n  Assets:A 1 EUR @ 2 USD\n  Assets:B -2 USD\n"
    );
    let snapshot = load_string(&input).unwrap();
    assert_eq!(snapshot.entries().len(), 3);
    assert_eq!(snapshot.errors().len(), 1);
    assert_eq!(snapshot.errors()[0].code, ErrorCode::Plugin);
    assert!(snapshot.errors()[0].message.contains("account exceeds"));
}
