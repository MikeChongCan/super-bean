use std::sync::Mutex;
use superbean_api::*;
use superbean_plugin::{Body, Message};
use superbean_types::Entry;

const IMPLICIT: &str = include_str!("../../../tests/ledgers/edit/EDIT-1-good.bean");
const SCOPED: &str = include_str!("../../../tests/ledgers/edit/EDIT-2-good.bean");
const CRLF: &str = include_str!("../../../tests/ledgers/edit/EDIT-3-bad.bean");

#[derive(Default)]
struct ReuseLocation(Mutex<Option<Message>>);
impl PluginRunner for ReuseLocation {
    fn send(&self, mut message: Message) -> Result<(), String> {
        let Body::Run(mut request) = message.body else {
            panic!("expected plugin")
        };
        let tx = request.state.entries.last().unwrap();
        let mut derived = tx.clone();
        let Entry::Transaction(ref mut transaction) = derived.entry else {
            panic!("expected transaction")
        };
        transaction.narration = "Derived".into();
        let mut other_kind = tx.clone();
        other_kind.entry = Entry::Commodity {
            currency: "FOO".into(),
        };
        request.state.entries.extend([derived, other_kind]);
        request.state.options.filename = Some("/included.bean".into());
        message.body = Body::Success(Box::new(request.state));
        *self.0.lock().unwrap() = Some(message);
        Ok(())
    }
    fn poll(&self, _: std::time::Duration) -> Result<Option<Message>, String> {
        Ok(self.0.lock().unwrap().take())
    }
}

#[test]
fn edit_1_reused_plugin_location_cannot_delete_source() {
    let text = IMPLICIT.replace("beancount.plugins.implicit_prices", "reuse_location");
    let files = Memory([("/test.bean".into(), text.into_bytes())].into());
    let snapshot = load_ledger(
        Request::new("/test.bean", ["/"]),
        &files,
        Some(&ReuseLocation::default()),
    )
    .unwrap();
    let directives = snapshot.directives(0, 10).unwrap();
    for index in [3, 4] {
        let directive = &directives[index];
        assert!(matches!(
            snapshot.edit(directive.index, Operation::Delete),
            Err(Error::Generated)
        ));
        assert!(directive.generated);
        assert!(directive.range.is_none());
    }
}

#[test]
fn edit_1_append_uses_original_entry_path_after_plugin() {
    let input = format!(
        "include \"included.bean\"\n{}",
        IMPLICIT.replace("beancount.plugins.implicit_prices", "reuse_location")
    );
    let files = Memory(
        [
            ("/entry.bean".into(), input.as_bytes().to_vec()),
            (
                "/included.bean".into(),
                b"2000-01-01 commodity USD\n".to_vec(),
            ),
        ]
        .into(),
    );
    let snapshot = load_ledger(
        Request::new("/entry.bean", ["/"]),
        &files,
        Some(&ReuseLocation::default()),
    )
    .unwrap();
    let draft = Draft {
        date: "2000-01-03".into(),
        metadata: vec![],
        kind: Kind::Commodity {
            currency: "CAD".into(),
        },
    };
    let edit = snapshot
        .edit(snapshot.count(), Operation::Insert { draft })
        .unwrap();
    assert_eq!(edit.filename, "/entry.bean");
    assert_eq!(
        edit.apply(&input).unwrap(),
        format!("{input}2000-01-03 commodity CAD\n")
    );
}

#[test]
fn edit_2_replace_only_changed_field() {
    let text = "2000-01-01  commodity   USD    ; comment\n";
    let snapshot = load_text(text).unwrap();
    let draft = Draft {
        date: "2000-01-02".into(),
        metadata: vec![],
        kind: Kind::Commodity {
            currency: "USD".into(),
        },
    };
    let edit = snapshot.edit(0, Operation::Replace { draft }).unwrap();
    assert_eq!(edit.apply(text).unwrap(), text.replace("01-01", "01-02"));
}

#[test]
fn edit_3_crlf_bom_and_stale_source() {
    let snapshot = load_text(CRLF).unwrap();
    let original = snapshot.directives(0, 10).unwrap().pop().unwrap();
    let draft = Draft {
        date: original.date,
        metadata: original.metadata,
        kind: Kind::Close {
            account: "Assets:B".into(),
        },
    };
    let edit = snapshot
        .edit(
            original.index,
            Operation::Replace {
                draft: draft.clone(),
            },
        )
        .unwrap();
    assert_eq!(
        edit.apply(CRLF).unwrap(),
        CRLF.replace("close Assets:A", "close Assets:B")
    );
    assert!(matches!(
        edit.apply(&format!("{CRLF}\r\n")),
        Err(Error::Changed)
    ));
    let append = snapshot
        .edit(snapshot.count(), Operation::Insert { draft })
        .unwrap();
    assert_eq!(
        append.apply(CRLF).unwrap(),
        format!("{CRLF}\r\n2000-01-02 close Assets:B\r\n")
    );
}

#[test]
fn edit_2_source_transaction_preserves_missing_amount_and_scope() {
    let snapshot = load_text(SCOPED).unwrap();
    let index = snapshot.count() - 1;
    let mut draft = snapshot.editable(index).unwrap();
    assert_eq!(draft.metadata.len(), 1);
    let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
        panic!("expected a parsed transaction")
    };
    assert_eq!(transaction.tags, ["late", "local"]);
    assert_eq!(
        transaction.postings[0]
            .cost
            .as_ref()
            .unwrap()
            .per
            .as_deref(),
        Some("2.00")
    );
    assert_eq!(transaction.postings[1].amount, None);
    transaction.narration = "Changed".into();
    let edit = snapshot.edit(index, Operation::Replace { draft }).unwrap();
    assert_eq!(
        edit.apply(SCOPED).unwrap(),
        SCOPED.replace("Change me", "Changed")
    );
}

#[test]
fn edit_2_source_transaction_excludes_native_plugin_changes() {
    let text = "plugin \"beancount.plugins.currency_accounts\" \"Equity:Trading\"\n\
        2000-01-01 open Assets:Coin\n2000-01-01 open Assets:Cash\n\
        2000-01-02 * \"Original\"\n  Assets:Coin   (1 + 1.0) COIN @ 2.00 USD\n  Assets:Cash\n";
    let snapshot = load_text(text).unwrap();
    let booked = snapshot
        .directives(0, 20)
        .unwrap()
        .into_iter()
        .find(|d| matches!(d.kind, Kind::Transaction { .. }))
        .unwrap();
    let Kind::Transaction { transaction } = &booked.kind else {
        unreachable!()
    };
    assert_eq!(transaction.postings.len(), 4);
    assert!(transaction.postings[0].price.is_none());
    let mut draft = snapshot.editable(booked.index).unwrap();
    let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
        panic!("expected a parsed transaction")
    };
    assert_eq!(transaction.postings.len(), 2);
    assert!(transaction.postings[0].price.is_some());
    assert!(transaction.postings[1].amount.is_none());
    transaction.postings[0].account = "Assets:Other".into();
    let edit = snapshot
        .edit(booked.index, Operation::Replace { draft })
        .unwrap();
    assert_eq!(
        edit.apply(text).unwrap(),
        text.replace("Assets:Coin   ", "Assets:Other   ")
    );
}

fn check_noop(snapshot: &Snapshot, source: impl Fn(&str) -> String) -> usize {
    let mut count = 0;
    for directive in snapshot.directives(0, usize::MAX).unwrap() {
        if directive.generated {
            assert!(matches!(
                snapshot.editable(directive.index),
                Err(Error::Generated)
            ));
            continue;
        }
        let draft = snapshot
            .editable(directive.index)
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", directive));
        let edit = snapshot
            .edit(directive.index, Operation::Replace { draft })
            .unwrap_or_else(|e| panic!("{:?}: {e:?}", directive));
        let input = source(&edit.filename);
        assert_eq!(
            edit.apply(&input).unwrap(),
            input,
            "{} index {}",
            edit.filename,
            directive.index
        );
        count += 1;
    }
    count
}

const PLUGINS: [&str; 21] = [
    "plugin \"beancount.plugins.auto\"\n",
    "plugin \"beancount.plugins.auto_accounts\"\n",
    "plugin \"beancount.plugins.check_average_cost\"\n",
    "plugin \"beancount.plugins.check_closing\"\n",
    "plugin \"beancount.plugins.check_commodity\"\n",
    "plugin \"beancount.plugins.check_drained\"\n",
    "plugin \"beancount.plugins.coherent_cost\"\n",
    "plugin \"beancount.plugins.commodity_attr\" \"{'kind': ['cash']}\"\n",
    "plugin \"beancount.plugins.leafonly\"\n",
    "plugin \"beancount.plugins.noduplicates\"\n",
    "plugin \"beancount.plugins.nounused\"\n",
    "plugin \"beancount.plugins.onecommodity\"\n",
    "plugin \"beancount.plugins.sellgains\"\n",
    "plugin \"beancount.plugins.unique_prices\"\n",
    "plugin \"beancount.plugins.close_tree\"\n",
    "plugin \"beancount.plugins.currency_accounts\" \"Equity:Trading\"\n",
    "plugin \"beancount.plugins.implicit_prices\"\n",
    "plugin \"beancount.plugins.pedantic\"\n",
    "plugin \"beancount.ops.documents\"\n",
    "plugin \"beancount.ops.pad\"\n",
    "plugin \"beancount.ops.balance\"\n",
];

struct WithPlugin<'a> {
    disk: &'a Disk,
    file: String,
    declaration: &'a str,
}

impl FileSource for WithPlugin<'_> {
    fn read(&self, path: &str) -> Result<FileData, String> {
        let mut data = self.disk.read(path)?;
        if path == self.file {
            data.bytes.splice(0..0, self.declaration.bytes());
        }
        Ok(data)
    }

    fn list(&self, path: &str) -> Result<Vec<Child>, String> {
        self.disk.list(path)
    }

    fn listing(&self, path: &str) -> Result<Listing, String> {
        self.disk.listing(path)
    }

    fn exists(&self, path: &str) -> Result<bool, String> {
        self.disk.exists(path)
    }
}

fn check_corpus(plugins: &[&str]) {
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ledgers")
        .canonicalize()
        .unwrap();
    let disk = Disk::new(vec![root.clone()]).unwrap();
    let mut directories = vec![root];
    let mut ledgers = 0;
    let mut edits = 0;
    while let Some(dir) = directories.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                directories.push(path);
            } else if path.extension().is_some_and(|e| e == "bean") {
                ledgers += 1;
                for declaration in plugins {
                    let request = disk.request(&path).unwrap();
                    let files = WithPlugin {
                        disk: &disk,
                        file: request.file.clone(),
                        declaration,
                    };
                    let snapshot = load_ledger(request, &files, None).unwrap();
                    edits += check_noop(&snapshot, |name| {
                        let text = fs::read_to_string(name).unwrap();
                        if Path::new(name) == path {
                            format!("{declaration}{text}")
                        } else {
                            text
                        }
                    });
                }
            }
        }
    }
    assert!(
        ledgers > 300 && edits > ledgers * plugins.len(),
        "{ledgers} ledgers, {edits} edits"
    );
}

fn generated(seed: usize) -> String {
    let day = seed % 28 + 1;
    let space = [" ", "  ", "\t"][seed % 3];
    let flag = ["*", "!", "txn"][seed % 3];
    let posting = match seed % 4 {
        0 => format!("({seed} + 1.00) COIN @ 2.0 USD"),
        1 => format!("({seed} + 1.00) COIN {{2.0 USD, \"lot\"}}"),
        2 => format!("({seed} + 1.00) USD"),
        _ => format!("({seed} + 1.00) COIN @@ {} USD", seed + 1),
    };
    let mut source = format!(
        "2000-01-01 open Assets:Cash\n2000-01-01 open Assets:Other\n2000-02-{day:02}{space}{flag}{space}\"generated {seed}\" #local ; comment\n  amount: ({seed} + 1.000)\n  Assets:Other{space}{posting}\n  Assets:Cash"
    );
    if !seed.is_multiple_of(5) {
        source.push('\n');
    }
    if seed.is_multiple_of(7) {
        source = source.replace('\n', "\r\n");
    }
    source
}

fn check_generated(seed: usize, plugins: &[&str]) -> usize {
    let source = generated(seed);
    let mut edits = 0;
    for plugin in plugins {
        let source = format!("{plugin}{source}");
        let snapshot = load_text(&source).unwrap();
        edits += check_noop(&snapshot, |_| source.clone());
    }
    edits
}

#[test]
fn edit_2_unchanged_drafts_preserve_corpus_bytes() {
    check_corpus(&[""]);
}

#[test]
fn edit_2_unchanged_drafts_preserve_generated_bytes() {
    for seed in 0..PLUGINS.len() * 4 {
        assert_eq!(
            check_generated(seed, &["", PLUGINS[seed % PLUGINS.len()]]),
            6
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run the full cross product with --release")]
fn edit_2_unchanged_drafts_preserve_every_fixture_and_twenty_thousand_ledgers_with_every_plugin() {
    check_corpus(&PLUGINS);
    let plugins = [&[""][..], &PLUGINS].concat();
    let mut count = 0;
    for seed in 0..20_000 {
        count += check_generated(seed, &plugins);
    }
    assert_eq!(count, 60_000 * plugins.len());
}

#[test]
fn edit_2_replace_cost_label_and_keep_cost_expression() {
    let text = "2000-01-01 open Assets:Stock\n2000-01-01 open Assets:Cash\n2000-01-02 * \"Buy\"\n  Assets:Stock  2.0 STOCK {{(1 + 3.00) USD,  \"old\"}} ; keep\n  Assets:Cash\n";
    let snapshot = load_text(text).unwrap();
    let index = snapshot.count() - 1;
    let mut draft = snapshot.editable(index).unwrap();
    let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
        panic!("expected a parsed transaction")
    };
    transaction.postings[0].cost.as_mut().unwrap().label = Some("new".into());
    let edit = snapshot.edit(index, Operation::Replace { draft }).unwrap();
    assert_eq!(
        edit.apply(text).unwrap(),
        text.replace("\"old\"", "\"new\"")
    );
}

#[test]
fn edit_2_removing_one_posting_keeps_later_posting_bytes() {
    let text = "2000-01-01 open Assets:Cash\n2000-01-01 open Assets:Other\n2000-01-02 * \"Move\"\n  Assets:Cash    1.0 USD ; first comment\n  Assets:Cash  (-2 + 1.0) USD\n  Assets:Other                    ; final comment\n";
    let snapshot = load_text(text).unwrap();
    let index = snapshot.count() - 1;
    let mut draft = snapshot.editable(index).unwrap();
    let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
        panic!("expected a parsed transaction")
    };
    transaction.postings.remove(0);
    let edit = snapshot.edit(index, Operation::Replace { draft }).unwrap();
    assert_eq!(
        edit.apply(text).unwrap(),
        text.replace("Assets:Cash    1.0 USD", "")
    );
}

#[test]
fn edit_2_total_price_keeps_written_number_when_units_change() {
    let text = "2000-01-01 open Assets:Coin\n2000-01-01 open Assets:Cash\n2000-01-02 * \"Exchange\"\n  Assets:Coin  2 COIN @@ (10 + 10.00) USD\n  Assets:Cash\n";
    let snapshot = load_text(text).unwrap();
    let index = snapshot.count() - 1;
    let mut draft = snapshot.editable(index).unwrap();
    let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
        panic!("expected a parsed transaction")
    };
    assert!(transaction.postings[0].price.as_ref().unwrap().total);
    transaction.postings[0].amount.as_mut().unwrap().number = Some("4".into());
    let edit = snapshot.edit(index, Operation::Replace { draft }).unwrap();
    assert_eq!(edit.apply(text).unwrap(), text.replace("2 COIN", "4 COIN"));
}

#[test]
fn edit_2_a_booked_draft_cannot_write_inferred_amounts_or_resolved_paths() {
    let text = "2000-01-01 open Assets:Cash\n2000-01-01 open Equity:Capital\n2000-01-02 * \"Move\"\n  Assets:Cash 1 USD\n  Equity:Capital\n2000-01-03 document Assets:Cash \"receipt.pdf\"\n";
    let snapshot = load_text(text).unwrap();
    for index in [2, 3] {
        let booked = snapshot.directives(index, 1).unwrap().remove(0);
        let draft = Draft {
            date: "2000-01-04".into(),
            metadata: booked.metadata,
            kind: booked.kind,
        };
        assert!(matches!(
            snapshot.edit(index as u64, Operation::Replace { draft }),
            Err(Error::Print)
        ));
    }
}

#[test]
fn edit_3_disk_write_after_load_cannot_receive_a_stale_edit() {
    use std::fs;
    let root = std::env::temp_dir().join(format!("bc-edit-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("ledger.bean");
    fs::write(&path, "2000-01-01 open Assets:Cash\r\n").unwrap();
    let disk = Disk::new(vec![root.clone()]).unwrap();
    let snapshot = load_ledger(disk.request(&path).unwrap(), &disk, None).unwrap();
    fs::write(&path, "2000-01-01 open Assets:Other\r\n").unwrap();
    let edit = snapshot.edit(0, Operation::Delete).unwrap();
    let current = fs::read_to_string(&path).unwrap();
    assert!(matches!(edit.apply(&current), Err(Error::Changed)));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn edit_4_delete_moves_all_comments_to_column_zero() {
    let text = include_str!("../../../tests/ledgers/edit/EDIT-4-good.bean");
    let snapshot = load_text(text).unwrap();
    for (index, expected) in [
        (2, text.replace("2020-01-01 price HOOL 3 USD ", "")),
        (
            3,
            "2019-01-01 open Assets:Cash\n2019-01-01 open Equity:Cash\n2020-01-01 price HOOL 3 USD ; close\n; header\n; before\n; first\n; last\n; after\n"
                .to_owned(),
        ),
    ] {
        let edit = snapshot.edit(index, Operation::Delete).unwrap();
        assert_eq!(edit.apply(text).unwrap(), expected);
    }
}

#[test]
fn edit_5_an_open_string_cannot_swallow_an_inserted_draft() {
    let good = include_str!("../../../tests/ledgers/edit/EDIT-5-good.bean");
    let bad = include_str!("../../../tests/ledgers/edit/EDIT-5-bad.bean");
    let (prefix, tx) = good.split_at(good.find("2020-01-03").unwrap());
    let draft = load_text(good).unwrap().editable(1).unwrap();
    let operation = Operation::Insert { draft };
    let snapshot = load_text(prefix).unwrap();
    assert_eq!(
        snapshot
            .edit(snapshot.count(), operation.clone())
            .unwrap()
            .apply(prefix)
            .unwrap(),
        good
    );
    for suffix in ["", "2020-01-04 commodity EUR\n"] {
        let source = format!("{}{suffix}", bad.strip_suffix(tx).unwrap());
        let snapshot = load_text(&source).unwrap();
        assert_eq!(snapshot.count(), if suffix.is_empty() { 1 } else { 2 });
        assert!(matches!(
            snapshot.edit(1, operation.clone()),
            Err(Error::Print)
        ));
        assert!(matches!(
            edit(&source, 1, Change::Insert(tx.into())),
            Err(Error::Print)
        ));
    }
}

#[test]
fn edit_6_removing_a_final_link_keeps_comments_separate() {
    for input in [
        include_str!("../../../tests/ledgers/edit/EDIT-6-good.bean"),
        include_str!("../../../tests/ledgers/edit/EDIT-6-bad.bean"),
    ] {
        for text in [input.to_owned(), input.replace('\n', "\r\n")] {
            let snapshot = load_text(&text).unwrap();
            let mut draft = snapshot.editable(0).unwrap();
            let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
                panic!("expected a transaction")
            };
            transaction.links.clear();
            let edit = snapshot.edit(0, Operation::Replace { draft }).unwrap();
            assert_eq!(edit.apply(&text).unwrap(), text.replace("^link", ""));
        }
    }
}

#[test]
fn edit_5_draft_fields_cannot_be_reinterpreted_as_other_fields() {
    let snapshot = load_text("2020-01-01 open Assets:A\n").unwrap();
    let draft = Draft {
        date: "2020-01-02".into(),
        metadata: vec![],
        kind: Kind::Open {
            account: "Assets:B USD".into(),
            currencies: None,
            booking: None,
        },
    };
    for index in [0, snapshot.count()] {
        assert!(matches!(
            snapshot.edit(
                index,
                Operation::Insert {
                    draft: draft.clone()
                }
            ),
            Err(Error::Print)
        ));
    }
}

#[test]
fn edit_5_a_draft_with_no_posting_metadata_can_be_inserted() {
    let source = "2020-01-01 * \"tea\"\n  Assets:A 1.00 USD\n  Expenses:B -1.00 USD\n";
    let snapshot = load_text(source).unwrap();
    let mut directive = snapshot.directives(0, 1).unwrap().remove(0);
    let Kind::Transaction { transaction } = &mut directive.kind else {
        panic!("expected a transaction")
    };
    for posting in &mut transaction.postings {
        posting.metadata = None;
    }
    let draft = Draft {
        date: directive.date,
        metadata: vec![],
        kind: directive.kind,
    };
    let edit = snapshot.edit(1, Operation::Insert { draft }).unwrap();
    assert_eq!(edit.apply(source).unwrap(), source.repeat(2));
}

#[test]
fn edit_6_removing_a_final_line_uses_the_preceding_line_ending() {
    for (first, last) in [("\r\n", "\n"), ("\n", "\r\n")] {
        let keep = format!("2020-01-01 * \"a\"{first}  #keep ; 雪");
        let text = format!("{keep}{last}  ^link");
        let snapshot = load_text(&text).unwrap();
        let mut draft = snapshot.editable(0).unwrap();
        let Kind::ParsedTransaction { transaction } = &mut draft.kind else {
            panic!("expected a transaction")
        };
        transaction.links.clear();
        let edit = snapshot.edit(0, Operation::Replace { draft }).unwrap();
        assert_eq!(edit.apply(&text).unwrap(), keep);
    }
}
