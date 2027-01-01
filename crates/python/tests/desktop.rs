use std::{path::PathBuf, time::Duration};
use superbean_engine::{Memory, Request, load};
use superbean_python::Runner;

fn runner() -> Runner {
    Runner::new(
        env!("CARGO_BIN_EXE_superbean-worker"),
        vec![],
        Duration::from_secs(3),
    )
}
#[test]
fn py_2_raise_preserves_in_place_mutation() {
    for case in ["good", "bad"] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/ledgers/python")
            .canonicalize()
            .unwrap();
        let path = root.join(format!("PY-2-{case}.bean"));
        let file = path.to_str().unwrap().to_owned();
        let result = load(
            Request::new(&file, ["/"]),
            &Memory([(file, std::fs::read(path).unwrap())].into()),
            Some(&runner()),
        )
        .unwrap();
        assert_eq!(result.entries().len(), 2, "{:?}", result.errors());
        assert_eq!(result.errors().len(), usize::from(case == "bad"));
        for entry in result.entries() {
            assert!(entry.meta.iter().any(|(key, value)| key == "changed"
                && value == &superbean_types::Value::String("yes".into())));
        }
        if let Some(error) = result.errors().first() {
            assert_eq!(error.class(), "LoadError");
            assert_eq!(error.source, superbean_types::Source::plugin("<load>", 0));
        }
    }
}

fn run(r: &Runner, plugins: &str, source: &str) -> superbean_engine::Snapshot {
    let mut request = Request::new("/main.bean", ["/"]);
    request.plugin_files.push(superbean_plugin::File {
        path: "custom.py".into(),
        data: source.as_bytes().to_vec(),
    });
    load(
        request,
        &Memory(
            [
                (
                    "/main.bean".into(),
                    format!("{plugins}\n2001-01-01 open Assets:A\n").into_bytes(),
                ),
                (
                    "/allowed.bean".into(),
                    b"2001-01-01 open Assets:Nested\n".to_vec(),
                ),
                (
                    "/nested/child.bean".into(),
                    b"2001-01-01 open Assets:Child\n".to_vec(),
                ),
            ]
            .into(),
        ),
        Some(r),
    )
    .unwrap()
}

#[test]
fn pipe_5_opaque_handles_and_module_state() {
    let r = runner();
    let s = run(
        &r,
        "plugin \"custom\"\nplugin \"custom\" \"\"",
        r#"
import decimal, sys, os
from collections import namedtuple
CustomError = namedtuple("CustomError","source message entry")
token = object()
__plugins__ = ["process"]
def process(entries, options, *args):
    if not args:
        assert decimal.getcontext().prec == 28
        decimal.getcontext().prec = 8
        entries[0].meta['token'] = token
        print('out')
        print('err', file=sys.stderr)
        os.write(1, b'direct')
        return entries, []
    assert args == ('',) and decimal.getcontext().prec == 8
    assert entries[0].meta['token'] is token
    return entries, (CustomError(e.meta,'marker',e) for e in entries)
"#,
    );
    assert_eq!(s.errors().len(), 1, "{:?}", s.errors());
    assert_eq!(s.errors()[0].class(), "CustomError", "{:?}", s.errors());
    let text = String::from_utf8(r.take_output()).unwrap();
    assert!(
        ["out", "err", "direct"].iter().all(|v| text.contains(v)),
        "{text}"
    );
}
#[test]
fn pipe_7_recover_from_timeout_exit_and_invalid_results() {
    let r = Runner::new(
        env!("CARGO_BIN_EXE_superbean-worker"),
        vec![],
        Duration::from_secs(2),
    );
    let s = run(
        &r,
        &[
            "save",
            "hang",
            "exit",
            "abort",
            "surrogate",
            "invalid",
            "iterator",
            "check",
        ]
        .map(|c| format!("plugin \"custom\" \"{c}\""))
        .join("\n"),
        r#"
import os,sys
__plugins__ = ["process"]
def process(entries, options, action):
    if action == 'save': entries[0].meta['saved'] = 'commit'
    if action == 'hang':
        entries.clear()
        while True: pass
    if action == 'exit': sys.exit(2)
    if action == 'abort': os._exit(3)
    if action == 'surrogate': raise ValueError('\udcff')
    if action == 'invalid': return None
    if action == 'iterator': return iter(entries), []
    if action == 'check':
        assert entries[0].meta['saved'] == 'commit'
        entries.append(entries[0]._replace(account='Assets:B'))
    return entries, []
"#,
    );
    assert_eq!(s.entries().len(), 2, "{:?}", s.errors());
    assert_eq!(s.errors().len(), 6, "{:?}", s.errors());
    assert!(s.errors()[0].message.contains("timed out"));
    assert!(
        s.errors()[3].message.contains("\\udcff"),
        "{:?}",
        s.errors()
    );
}

#[test]
fn bridge_callbacks_use_virtual_files() {
    let s = run(
        &runner(),
        "plugin \"custom\"",
        r#"
from beancount import loader
from beancount.parser import parser, booking
from beancount.ops import validation
__plugins__ = ['process']
def process(entries, options):
    nested, errors, _ = loader.load_file('/allowed.bean')
    assert not errors and nested[0].account == 'Assets:Nested', errors
    more, errors, _ = loader.load_string('include "/nested/*.bean"\n')
    assert not errors and more[0].account == 'Assets:Child', errors
    parsed, errors, opts = parser.parse_string('2001-02-03 open Assets:X\n')
    assert not errors, errors
    booked, errors = booking.book(parsed, opts)
    assert not errors, errors
    assert not validation.validate_open_close(booked, opts)
    return entries + nested + more + booked, []
"#,
    );
    assert!(s.errors().is_empty(), "{:?}", s.errors());
    assert_eq!(s.entries().len(), 4);
}

#[test]
#[ignore = "release performance acceptance, run separately"]
fn desktop_release_p95_events() {
    use std::time::Instant;
    use superbean_plugin::{Body, File, Message, PluginRunner, PluginState};
    let mut samples = [Vec::new(), Vec::new()];
    let base = superbean_engine::load_string("2000-01-01 event \"test\" \"value\"\n").unwrap();
    let mut entries = vec![base.entries()[0].clone(); 10_000];
    for (i, e) in entries.iter_mut().enumerate() {
        e.source.line = i as i64 + 1;
    }
    for load in 1..=20 {
        let r = runner();
        for (i, input) in [&entries[..1], entries.as_slice()].into_iter().enumerate() {
            let start = Instant::now();
            let state = PluginState {
                entries: input.to_vec(),
                options: base.options().clone(),
                diagnostics: vec![],
            };
            let req = superbean_plugin::Request {
                module: "noop".into(),
                config: None,
                files: vec![File {
                    path: "noop.py".into(),
                    data: b"__plugins__=['noop']\ndef noop(entries, options): return entries, []\n"
                        .to_vec(),
                }],
                state,
            };
            r.send(Message {
                load,
                call: i as u64 + 1,
                body: Body::Run(Box::new(req)),
            })
            .unwrap();
            let msg = r.poll(Duration::from_secs(3)).unwrap().unwrap();
            let Body::Success(state) = msg.body else {
                panic!("{:?}", msg.body)
            };
            assert!(state.diagnostics.is_empty());
            assert_eq!(state.entries, input);
            samples[i].push(start.elapsed().as_micros());
        }
    }
    for (name, mut set) in ["first", "10k"].into_iter().zip(samples) {
        set.sort();
        println!("{name} P95 {} us, samples {set:?}", set[18]);
        assert!(set[18] < 500_000);
    }
}

#[test]
#[ignore = "release performance acceptance, run separately"]
fn desktop_release_p95() {
    use std::time::Instant;
    use superbean_plugin::File;

    let run = |count, with_plugin| {
        let mut text = "2000-01-01 open Assets:A USD\n2000-01-01 open Equity:B USD\n".to_owned();
        text.push_str(
            &"2000-01-02 * \"Test\"\n  Assets:A 1.00 USD\n  Equity:B -1.00 USD\n".repeat(count),
        );
        let mut req = Request::new("/main.bean", ["/"]);
        if with_plugin {
            req.prestart_python = true;
            text.insert_str(0, "plugin \"mark\"\n");
            req.plugin_files.push(File {
                path: "mark.py".into(),
                data: include_bytes!(
                    "../../../packages/apple/Sample/Resources/Plugins/sample_plugin.py"
                )
                .to_vec(),
            });
        }
        let memory = Memory([("/main.bean".into(), text.into_bytes())].into());
        let runner = runner();
        let start = Instant::now();
        let snapshot = load(
            req,
            &memory,
            with_plugin.then_some(&runner as &dyn superbean_plugin::PluginRunner),
        )
        .unwrap();
        let elapsed = start.elapsed().as_micros();
        let output = runner.take_output();
        assert!(
            snapshot.errors().is_empty(),
            "{:?}: {:?}",
            snapshot.errors(),
            String::from_utf8_lossy(&output)
        );
        let marked = snapshot.entries().iter().filter(|entry| {
            matches!(&entry.entry, superbean_types::Entry::Transaction(txn) if txn.narration == "Test · Python")
        }).count();
        assert_eq!(marked, if with_plugin { count } else { 0 });
        elapsed
    };
    for (label, count, with_plugin, limit) in [
        ("first Python load", 1, true, 500_000),
        ("10,000 transactions", 10_000, false, 200_000),
        ("10,000 transactions with Python", 10_000, true, 500_000),
    ] {
        let mut samples: Vec<_> = (0..20).map(|_| run(count, with_plugin)).collect();
        samples.sort_unstable();
        println!("{label} P95 {} us, samples {samples:?}", samples[18]);
        assert!(samples[18] <= limit);
    }
}

#[test]
fn py_2_new_load_resets_modules_and_decimal() {
    let r = runner();
    for _ in 0..2 {
        let state = run(
            &r,
            "plugin \"custom\"",
            r#"
import decimal
__plugins__=['apply']
calls=0
def apply(entries, options):
    global calls
    calls += 1
    assert calls == 1 and decimal.getcontext().prec == 28
    decimal.getcontext().prec=9
    return entries, []
"#,
        );
        assert!(state.errors().is_empty(), "{:?}", state.errors());
    }
}

#[test]
fn py_2_included_file_can_add_its_directory() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ledgers/python")
        .canonicalize()
        .unwrap();
    let main = format!(
        "include \"{}/lib.inc\"\nplugin \"path_check\"
plugin \"py2mutation\" \"succeed\"\n2000-01-01 open Assets:A\n",
        dir.display()
    );
    let files = Memory(
        [
            ("/main.bean".into(), main.into_bytes()),
            (
                format!("{}/lib.inc", dir.display()),
                b"option \"insert_pythonpath\" \"TRUE\"\n".to_vec(),
            ),
        ]
        .into(),
    );
    let mut request = Request::new("/main.bean", ["/"]);
    request.plugin_files.push(superbean_plugin::File {
        path: "path_check.py".into(),
        data: br#"
import sys
__plugins__=['check']
def check(entries, options):
    assert len(options['pythonpath']) == 1
    assert options['pythonpath'][0] == sys.path[0]
    return entries, []
"#
        .to_vec(),
    });
    let result = load(request, &files, Some(&runner())).unwrap();
    assert!(result.errors().is_empty(), "{:?}", result.errors());
    assert_eq!(result.entries().len(), 2, "{:?}", result.errors());
}

#[test]
fn py_1_metadata_changes_do_not_affect_excluded_hash() {
    let result = run(
        &runner(),
        "plugin \"custom\"",
        r#"
from beancount.core import compare, data
from datetime import date
__plugins__ = ["apply"]
def apply(entries, options):
    close = data.Close(entries[0].meta, date(2022, 1, 1), 'Assets:A')
    assert compare.hash_entry(close, True) == '211e79d585c6720dad58b13f4dff0493'
    close.meta.update(filename='other', lineno=44)
    assert compare.hash_entry(close, True) == '211e79d585c6720dad58b13f4dff0493'
    assert compare.hash_entry(close._replace(account='Assets:B'), True) == 'd44556f03cebad65c51adac9c8df3f0f'
    return entries, []
"#,
    );
    assert!(result.errors().is_empty(), "{:?}", result.errors());
}

#[test]
fn pipe_7_cancel_while_waiting_for_a_file_retires_the_call() {
    use superbean_plugin::{Body, File, Message, PluginRunner, PluginState};
    let runner = runner();
    let msg = |body| Message {
        load: 1,
        call: 7,
        body,
    };
    runner
        .send(msg(Body::Run(Box::new(superbean_plugin::Request {
            module: "group.plugin".into(),
            config: None,
            files: vec![
                File {
                    path: "group/__init__.py".into(),
                    data: b"from beancount import loader".to_vec(),
                },
                File {
                    path: "group/plugin.py".into(),
                    data: b"from . import loader\nloader.load_file('/cancel.bean')".to_vec(),
                },
            ],
            state: PluginState {
                entries: vec![],
                options: Default::default(),
                diagnostics: vec![],
            },
        }))))
        .unwrap();
    assert_eq!(
        runner.poll(Duration::from_secs(3)).unwrap(),
        Some(msg(Body::Read("/cancel.bean".into())))
    );
    runner.send(msg(Body::Cancel)).unwrap();
    assert!(runner.send(msg(Body::Contents(vec![]))).is_err());
    let s = run(&runner, "plugin \"custom\"", "__plugins__ = []");
    assert!(s.errors().is_empty(), "{:?}", s.errors());
}

#[test]
fn py_5_python_configuration_runs_the_builtin_plugins() {
    for (case, ledger) in [
        (
            "good",
            include_bytes!("../../../tests/ledgers/python/PY-5-good.bean").as_slice(),
        ),
        (
            "bad",
            include_bytes!("../../../tests/ledgers/python/PY-5-bad.bean"),
        ),
    ] {
        let file = format!("/PY-5-{case}.bean");
        let snapshot = load(
            Request::new(&file, ["/"]),
            &Memory([(file.clone(), ledger.to_vec())].into()),
            Some(&runner()),
        )
        .unwrap();
        assert_eq!(snapshot.entries().len(), 7);
        let actual: Vec<_> = snapshot
            .errors()
            .iter()
            .map(|error| {
                (
                    error.class(),
                    error.source.filename.as_ref(),
                    error.source.line,
                )
            })
            .collect();
        let expected = if case == "good" {
            vec![]
        } else {
            vec![
                ("LoadError", "<load>", 0),
                ("CommodityError", file.as_str(), 6),
                ("MatchBasisError", file.as_str(), 16),
                ("CheckCommodityError", "<check_commodity>", 0),
                ("OneCommodityError", file.as_str(), 19),
            ]
        };
        assert_eq!(actual, expected, "{:?}", snapshot.errors());
    }
}

#[test]
fn py_6_costless_reduction_requires_an_existing_position_to_fail() {
    for (ledger, transactions, fails) in [
        (
            include_str!("../../../tests/ledgers/python/PY-6-good.bean"),
            1,
            false,
        ),
        (
            include_str!("../../../tests/ledgers/python/PY-6-bad.bean"),
            2,
            true,
        ),
    ] {
        let file = "/average.bean";
        let snapshot = load(
            Request::new(file, ["/"]),
            &Memory([(file.into(), ledger.as_bytes().to_vec())].into()),
            Some(&runner()),
        )
        .unwrap();
        assert_eq!(snapshot.entries().len(), 2 + transactions);
        assert_eq!(snapshot.errors().len(), usize::from(fails));
        if let Some(error) = snapshot.errors().first() {
            assert_eq!(error.class(), "LoadError");
            assert_eq!(error.source, superbean_types::Source::plugin("<load>", 0));
            assert!(
                error
                    .message
                    .contains("AttributeError: 'NoneType' object has no attribute 'number'"),
                "{}",
                error.message
            );
        }
    }
}

#[test]
fn safe_6_worker_encodes_nested_posting_metadata() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            for (ledger, depth) in [
                (
                    include_str!("../../../tests/ledgers/python/SAFE-6-good.bean"),
                    1,
                ),
                (
                    include_str!("../../../tests/ledgers/python/SAFE-6-bad.bean"),
                    16,
                ),
            ] {
                let mut request = Request::new("/main.bean", ["/"]);
                request.plugin_files.push(superbean_plugin::File {
                    path: "safe6nesting.py".into(),
                    data: include_bytes!("../../../tests/ledgers/python/safe6nesting.py").to_vec(),
                });
                let snapshot = load(
                    request,
                    &Memory([("/main.bean".into(), ledger.as_bytes().to_vec())].into()),
                    Some(&runner()),
                )
                .unwrap();
                if depth == 1 {
                    assert!(snapshot.errors().is_empty());
                } else {
                    let [diagnostic] = snapshot.errors() else {
                        panic!("{:?}", snapshot.errors());
                    };
                    assert_eq!(diagnostic.class(), "NestedMetadata", "{diagnostic:?}");
                    assert_eq!(diagnostic.source.line, 6);
                }
                let superbean_types::Entry::Transaction(transaction) = &snapshot.entries()[2].entry
                else {
                    panic!("expected transaction");
                };
                let mut value = transaction.postings[0]
                    .meta
                    .as_ref()
                    .unwrap()
                    .iter()
                    .find_map(|(key, value)| (key == "nested").then_some(value))
                    .unwrap();
                for _ in 0..depth {
                    let superbean_types::Value::Dict(children) = value else {
                        panic!("expected dictionary, got {value:?}");
                    };
                    value = children.iter().next().unwrap().1;
                }
                let superbean_types::Value::Amount(amount) = value else {
                    panic!("expected amount, got {value:?}");
                };
                assert_eq!(amount.number.to_string(), "1.00");
                let reply = superbean_plugin::Message {
                    load: 1,
                    call: 1,
                    body: superbean_plugin::Body::Success(Box::new(
                        superbean_plugin::PluginState {
                            entries: snapshot.entries().to_vec(),
                            options: snapshot.options().clone(),
                            diagnostics: snapshot.errors().to_vec(),
                        },
                    )),
                };
                let frame = superbean_plugin::encode(&reply).unwrap();
                assert_eq!(superbean_plugin::decode(&frame).unwrap(), reply);
                let superbean_plugin::Body::Success(state) = reply.body else {
                    unreachable!()
                };
                let next = superbean_plugin::Message {
                    load: 1,
                    call: 2,
                    body: superbean_plugin::Body::Run(Box::new(superbean_plugin::Request {
                        module: "next".into(),
                        config: None,
                        files: vec![],
                        state: *state,
                    })),
                };
                let frame = superbean_plugin::encode(&next).unwrap();
                assert_eq!(superbean_plugin::decode(&frame).unwrap(), next);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn safe_6_encoding_error_returns_failure_and_allows_next_reply() {
    use superbean_plugin::{Body, Message, PluginState};
    use superbean_python::{read_packet, write_packet};
    use superbean_types::{MetaSite, Metadata, Value};

    let snapshot = superbean_engine::load_string("2001-01-01 open Assets:A\n").unwrap();
    let state = PluginState {
        entries: snapshot.entries().to_vec(),
        options: snapshot.options().clone(),
        diagnostics: vec![],
    };
    let mut oversized = state.clone();
    let mut value = Value::Null;
    for _ in 0..24 {
        let mut container = Metadata::default();
        container
            .insert(MetaSite::Directive, "value", value)
            .unwrap();
        value = Value::Dict(container);
    }
    oversized.entries[0]
        .meta
        .insert(MetaSite::Directive, "meta", value)
        .unwrap();
    let reply = |call, state| Message {
        load: 42,
        call,
        body: Body::Success(Box::new(state)),
    };
    let mut stream = vec![];
    write_packet(&mut stream, &reply(1, oversized)).unwrap();
    let next = reply(2, state);
    write_packet(&mut stream, &next).unwrap();
    let mut stream = stream.as_slice();
    let failed = read_packet(&mut stream).unwrap();
    assert_eq!((failed.load, failed.call), (42, 1));
    let Body::Failure { message, .. } = failed.body else {
        panic!("{:?}", failed.body);
    };
    assert!(message.contains("Limit"), "{message}");
    assert_eq!(read_packet(&mut stream).unwrap(), next);
}

#[test]
fn safe_7_requests_use_unique_load_ids() {
    let ids: std::collections::BTreeSet<_> = (0..8)
        .map(|_| Request::new("/main.bean", ["/"]).load_id)
        .collect();
    assert_eq!(ids.len(), 8);
}

#[test]
fn safe_7_eight_parallel_loads_keep_their_own_worker() {
    use std::sync::Barrier;

    let runner = runner();
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        let loads: Vec<_> = (0..8)
            .map(|i| {
                let (runner, start) = (&runner, &start);
                scope.spawn(move || {
                    let account = format!("Assets:Load{i}");
                    let ledger = if i % 2 == 0 {
                        include_str!("../../../tests/ledgers/python/SAFE-7-good.bean")
                    } else {
                        include_str!("../../../tests/ledgers/python/SAFE-7-bad.bean")
                    }
                    .replace("Assets:A", &account);
                    let mut request = Request::new("/main.bean", ["/"]);
                    request.plugin_files.push(superbean_plugin::File {
                        path: "safe7session.py".into(),
                        data: include_bytes!("../../../tests/ledgers/python/safe7session.py")
                            .to_vec(),
                    });
                    start.wait();
                    let snapshot = load(
                        request,
                        &Memory([("/main.bean".into(), ledger.into_bytes())].into()),
                        Some(runner),
                    )
                    .unwrap();
                    assert!(
                        snapshot.errors().is_empty(),
                        "{account}: {:?}",
                        snapshot.errors()
                    );
                    assert_eq!(
                        snapshot.entries()[0]
                            .meta
                            .iter()
                            .find_map(|(key, value)| (key == "session").then_some(value)),
                        Some(&superbean_types::Value::String(account))
                    );
                })
            })
            .collect();
        for load in loads {
            load.join().unwrap();
        }
    });
}

#[test]
fn safe_6_list_and_dict_have_the_same_logical_limit() {
    use superbean_plugin::{Body, Message, PluginState, WireError};
    use superbean_types::{MAX_VALUE_DEPTH, MetaSite, Value};
    let s = superbean_engine::load_string("2001-01-01 open Assets:A\n").unwrap();
    let mut state = PluginState {
        entries: s.entries().to_vec(),
        options: s.options().clone(),
        diagnostics: vec![],
    };
    let nested = (0..=MAX_VALUE_DEPTH).fold(Value::Null, |v, _| Value::List(vec![v]));
    state.entries[0]
        .meta
        .insert(MetaSite::Directive, "nested", nested)
        .unwrap();
    let msg = Message {
        load: 1,
        call: 2,
        body: Body::Success(Box::new(state)),
    };
    assert_eq!(superbean_plugin::encode(&msg), Err(WireError::Limit));
}

#[test]
fn book_12_nested_load_keeps_the_matched_lot_and_partial_price_once() {
    let s = run(
        &runner(),
        "plugin \"custom\"",
        &format!(
            r#"
from beancount import loader
from beancount.core.number import MISSING
from beancount.core.position import Cost
__plugins__ = ("check",)
def check(entries, options):
    for name, text in cases.items():
        nested, errors, _ = loader.load_string(text)
        sale = nested[-1]
        assert len(sale.postings) == 2, sale.postings
        shares = sale.postings[0]
        assert isinstance(shares.cost, Cost), shares.cost
        assert str(shares.cost.number) == "8", shares.cost
        assert str(shares.cost.date) == "2024-04-02", shares.cost
        assert shares.price.currency == "AUD", shares.price
        if name == "bad":
            assert shares.price.number is MISSING, shares.price
            assert [type(e).__name__ for e in errors] == ["InterpolationError"], errors
        else:
            assert shares.price.number is not MISSING
            assert not errors, errors
    return entries, []
cases = dict(bad={:?}, good={:?})
"#,
            include_str!("../../../tests/ledgers/booking/BOOK-12-bad.bean"),
            include_str!("../../../tests/ledgers/booking/BOOK-12-good.bean"),
        ),
    );
    assert!(s.errors().is_empty(), "{:?}", s.errors());
}

#[test]
fn py_1_posting_reply_preserves_scale_order_and_in_place_metadata() {
    let mut request = Request::new("/main.bean", ["/"]);
    request.plugin_files.extend(
        [
            (
                "edit_postings.py",
                include_bytes!("fixtures/edit_postings.py").as_slice(),
            ),
            (
                "check_postings.py",
                include_bytes!("fixtures/check_postings.py").as_slice(),
            ),
        ]
        .map(|(path, data)| superbean_plugin::File {
            path: path.into(),
            data: data.into(),
        }),
    );
    let ledger = include_bytes!("fixtures/posting_reply.bean").to_vec();
    let result = load(
        request,
        &Memory([("/main.bean".into(), ledger)].into()),
        Some(&runner()),
    )
    .unwrap();
    assert!(result.errors().is_empty(), "{:?}", result.errors());
    assert!(result.entries().iter().any(|entry| matches!(
        &entry.entry,
        superbean_types::Entry::Event { event_type, .. } if event_type == "checked"
    )));
}

#[test]
fn py_7_random_mutations_match_baseline() {
    use superbean_plugin::{Body, File, Message, PluginRunner, PluginState};
    let worker = runner();
    let base =
        superbean_engine::load_string(include_str!("../../../tests/ledgers/python/PY-7-good.bean"))
            .unwrap();
    let hashes = include_str!("fixtures/mutations.sha256");
    assert_eq!(hashes.lines().count(), 100);
    for (seed, expected) in hashes.lines().enumerate() {
        let mut state = PluginState {
            entries: vec![],
            options: base.options().clone(),
            diagnostics: vec![],
        };
        for (i, mode) in ["generate", "change", "digest"].iter().enumerate() {
            let request = superbean_plugin::Request {
                module: "mutations".into(),
                config: Some(format!("{mode} {seed}")),
                files: vec![File {
                    path: "mutations.py".into(),
                    data: include_bytes!("fixtures/mutations.py").to_vec(),
                }],
                state,
            };
            worker
                .send(Message {
                    load: 1,
                    call: (seed * 3 + i) as u64 + 1,
                    body: Body::Run(Box::new(request)),
                })
                .unwrap();
            let response = worker.poll(Duration::from_secs(3)).unwrap().unwrap();
            let Body::Success(reply) = response.body else {
                panic!("seed {seed}: {:?}", response.body)
            };
            state = *reply;
            assert!(state.diagnostics.is_empty(), "{:?}", state.diagnostics);
        }
        let superbean_types::Entry::Event { description, .. } = &state.entries[0].entry else {
            panic!()
        };
        assert_eq!(description, expected, "seed {seed}");
    }
}

#[test]
fn tol_8_python_observes_order_and_non_inserting_default() {
    let s = run(
        &runner(),
        &format!(
            "plugin \"custom\"\n{}",
            include_str!("../../../tests/ledgers/plugins/TOL-8-good.bean")
        ),
        r#"
from decimal import Decimal
__plugins__ = ("check",)
def check(entries, options):
    tolerances = entries[-1].meta["__tolerances__"]
    assert tolerances.get("CAD") == tolerances["CAD"] == Decimal("0.01")
    assert list(tolerances) == ["ZAR", "USD"], tolerances
    return entries, []
"#,
    );
    assert!(s.errors().is_empty(), "{:?}", s.errors());
}
