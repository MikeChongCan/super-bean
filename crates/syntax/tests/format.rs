use sha2::{Digest, Sha256};
use superbean_syntax::{
    FormatOptions, Limits, delete_directive, display_number, format_ledger, insert_directive,
    parse, print_directive, replace_directive,
};
use superbean_types::{Amount, Currency, DisplayContext, Entry, ParsedDirective, Span};

macro_rules! ledger {
    ($name:literal) => {
        include_str!(concat!("../../../tests/ledgers/format/", $name, ".bean"))
    };
}

macro_rules! snapshot {
    ($name:literal) => {
        include_str!(concat!("../../../tests/expected/format/", $name))
    };
}

#[test]
fn fmt_1_matches_bean_format_with_automatic_and_fixed_widths() {
    for (input, automatic, widths, column) in [
        (
            ledger!("FMT-1-good"),
            snapshot!("FMT-1-good.formatted"),
            snapshot!("FMT-1-good.widths"),
            snapshot!("FMT-1-good.column"),
        ),
        (
            ledger!("FMT-1-bad"),
            snapshot!("FMT-1-bad.formatted"),
            snapshot!("FMT-1-bad.widths"),
            snapshot!("FMT-1-bad.column"),
        ),
    ] {
        assert_eq!(format_ledger(input, FormatOptions::default()), automatic);
        let options = FormatOptions {
            prefix_width: Some(18),
            num_width: Some(4),
            currency_column: None,
        };
        assert_eq!(format_ledger(input, options), widths);
        assert_eq!(
            format_ledger(
                input,
                FormatOptions {
                    currency_column: Some(30),
                    ..options
                }
            ),
            column
        );
    }
}

#[test]
fn fmt_1_normalizes_file_line_endings_and_final_line() {
    let input = "  Assets:A 1 USD\r\n\r\n; tail";
    let expected = "  Assets:A  1 USD\n\n; tail\n";
    assert_eq!(format_ledger(input, FormatOptions::default()), expected);
}

fn forget_locations(entry: &mut ParsedDirective) {
    entry.span = Span { start: 0, end: 0 };
    entry.source.line = 0;
    if let Entry::Transaction(txn) = &mut entry.entry {
        for posting in &mut txn.postings {
            posting.span = entry.span;
            if let Some(source) = &mut posting.source {
                source.line = 0;
            }
        }
    }
}

#[test]
fn fmt_2_directives_round_trip_with_scale_and_metadata() {
    let parsed = parse(
        "sample.bean",
        ledger!("FMT-2-good").as_bytes(),
        Limits::default(),
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.directives.len(), 16);
    for before in parsed.directives {
        let printed = print_directive(&before, &parsed.options.dcontext).unwrap();
        if printed.contains("payee") {
            assert!(printed.contains("1,000.1234"));
        }
        assert_reparsed(before, &printed);
    }
}

#[test]
fn fmt_2_posting_forms_round_trip() {
    for units in [
        "",
        " USD",
        " 12",
        " -0.00 USD",
        " 12.00 USD",
        " 1 / 10000000 USD",
    ] {
        for cost in [
            "",
            " {}",
            " {{}}",
            " {3}",
            " {USD}",
            " {2 USD}",
            " {3 # 1 USD}",
            " {{2 USD}}",
            " {{2}}",
            " {2 # 3 USD}",
            " {# 3 USD}",
            " {2026-02-03, \"label\"}",
            " {# USD}",
            " {2 # USD}",
        ] {
            for price in ["", " @", " @ USD", " @ 1.234", " @ 1.234 USD"] {
                let text =
                    format!("2025-01-01 * \"x\"\n  Assets:A{units}{cost}{price}\n  Equity:B\n");
                let parsed = parse("test.bean", text.as_bytes(), Limits::default());
                assert!(
                    parsed.diagnostics.is_empty(),
                    "{text} {:?}",
                    parsed.diagnostics
                );
                let original = parsed.directives.into_iter().next().unwrap();
                let printed = print_directive(&original, &parsed.options.dcontext).unwrap();
                assert_reparsed(original, &printed);
            }
        }
    }
}

fn assert_reparsed(mut original: ParsedDirective, printed: &str) {
    let round_trip = parse(
        &original.source.filename,
        printed.as_bytes(),
        Limits::default(),
    );
    assert!(
        round_trip.diagnostics.is_empty(),
        "{printed}\n{:?}",
        round_trip.diagnostics
    );
    assert_eq!(round_trip.directives.len(), 1, "{printed}");
    let mut reparsed = round_trip.directives.into_iter().next().unwrap();
    forget_locations(&mut original);
    forget_locations(&mut reparsed);
    assert_eq!(
        format!("{original:?}"),
        format!("{reparsed:?}"),
        "{printed}"
    );
}

#[test]
fn fmt_2_printer_keeps_expression_scale_sign_and_argument_boundaries() {
    let text = concat!(
        r#"2025-01-01 custom "expressions" 1 (-2) (0.00 * -1)"#,
        " (12345678901234567890123456789 + 0)",
        " ((10000000000000000000000000000 + 0) / 1000000000000000000000000000)",
        " ((10000000000000000000000000000 + 0) - (10000000000000000000000000000 + 0))",
        "\n",
    );
    let parsed = parse("test.bean", text.as_bytes(), Limits::default());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let original = parsed.directives.into_iter().next().unwrap();
    let printed = print_directive(&original, &parsed.options.dcontext).unwrap();
    assert_reparsed(original, &printed);
}

#[test]
fn fmt_2_display_number_rounds_half_even_without_context_precision_limit() {
    let usd = Currency::from("USD");
    let unknown = Currency::from("JPY");
    let mut context = DisplayContext {
        commas: true,
        ..Default::default()
    };
    context.observe(&Amount {
        number: "1234.00".parse().unwrap(),
        currency: usd.clone(),
    });
    for (currency, input, expected) in [
        (&usd, "1234.565", "1,234.56"),
        (&usd, "1234.575", "1,234.58"),
        (&usd, "-0.005", "-0.00"),
        (&usd, "999.999", "1,000.00"),
        (
            &usd,
            "10000000000000000000000000000.555",
            "10,000,000,000,000,000,000,000,000,000.56",
        ),
        (&usd, "1E-10", "0.00"),
        (&unknown, "1E-10", "0.0000000001"),
        (&unknown, "0E+8", "0"),
    ] {
        assert_eq!(
            display_number(&input.parse().unwrap(), currency, &context).unwrap(),
            expected
        );
    }
}

#[test]
fn fmt_2_edit_preserves_other_bytes_and_hashes_original() {
    let header = b"; original\xff\r\n";
    let tail = b" ; keep this\r\n; and this\r\n";
    let source = [
        header.as_slice(),
        ledger!("FMT-2-bad").trim_end().as_bytes(),
        tail,
    ]
    .concat();
    let parsed = parse("sample.bean", &source, Limits::default());
    assert!(!parsed.diagnostics.is_empty());
    let index = parsed
        .directives
        .iter()
        .position(|d| matches!(d.entry, Entry::Note { .. }))
        .unwrap();
    let expected_hash: [u8; 32] = Sha256::digest(&source).into();
    let original = b"2025-01-02 note Assets:Cash \"after error\"";
    let change = "2025-01-03 note Assets:Cash \"edited\"";
    let start = source
        .windows(original.len())
        .position(|w| w == original)
        .unwrap();
    let end = start + original.len();
    let replace = replace_directive(&parsed, index, change).unwrap();
    assert_eq!(replace.original_sha256, expected_hash);
    assert_eq!(replace.range, start..end);
    assert_eq!(replace.new_text, change);
    let delete = delete_directive(&parsed, index).unwrap();
    assert_eq!(delete.original_sha256, expected_hash);
    assert_eq!(delete.range, start..end + 1);
    assert_eq!(
        &source[delete.range.end..],
        b"; keep this\r\n; and this\r\n"
    );
    assert!(delete.new_text.is_empty());
    let insert = insert_directive(&parsed, index, change).unwrap();
    assert_eq!(insert.original_sha256, expected_hash);
    assert_eq!(insert.range, start..start);
    assert_eq!(insert.new_text, format!("{change}\r\n"));
    assert!(delete_directive(&parsed, usize::MAX).is_err());
}

#[test]
fn fmt_2_random_expression_round_trip() {
    let mut seed = 41781u64;
    let mut draw = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) % n
    };
    for _ in 0..1024 {
        let x = draw(10000);
        let y = draw(1000) + 1;
        let z = draw(500) + 1;
        let op = ["+", "-", "*", "/"][draw(4) as usize];
        let suffix = [
            "",
            " {}",
            " {{2}}",
            " {# USD}",
            " {2 # 3.0 USD}",
            " {2020-01-01, \"lot\"}",
        ][draw(6) as usize];
        let text = format!(
            "2020-01-01 * \"雪 {x}\" #t{x} ^link{z}\n  Assets:Épargne ({x}.00 {op} {y}) / {z} ABC{suffix} @@ {y}.0 USD\n    memo: {x}.00 USD\n"
        );
        let result = parse("generated.bean", text.as_bytes(), Limits::default());
        assert!(result.diagnostics.is_empty(), "{text}");
        assert_eq!(result.tree.reconstruct(), text.as_bytes());
        let before = result.directives.into_iter().next().unwrap();
        let printed = print_directive(&before, &result.options.dcontext).unwrap();
        assert_reparsed(before, &printed);
    }
}

#[test]
fn edit_4_random_deletion_preserves_comments_and_other_directives() {
    let mut seed = 73931u64;
    let mut draw = |n| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize % n
    };
    for _ in 0..1024 {
        let count = 1 + draw(8);
        let index = draw(count);
        let mut source = String::new();
        let mut comments = Vec::new();
        for i in 0..count {
            let lines = match draw(3) {
                0 => vec![format!("2020-01-01 price AAA {i}.00 USD")],
                1 => vec![
                    format!("2020-01-01 note Assets:A \"memo ; {i}\""),
                    "  attr: TRUE".into(),
                ],
                _ => vec![
                    format!("2020-01-01 * \"memo ; {i}\""),
                    "  Assets:A 1 USD".into(),
                    "  Equity:B".into(),
                ],
            };
            for line in lines {
                source.push_str(&line);
                for j in 0..draw(4) {
                    let comment = format!("; 雪 {} {}", comments.len(), draw(1000));
                    source.push_str(if j == 0 { "  " } else { "\n\t" });
                    source.push_str(&comment);
                    comments.push(comment);
                }
                source.push('\n');
            }
        }
        if draw(2) == 0 {
            source.pop();
        }
        if draw(2) == 0 {
            source = source.replace('\n', "\r\n");
        }
        let mut before = parse("test.bean", source.as_bytes(), Limits::default());
        assert!(before.diagnostics.is_empty(), "{source}");
        let edit = delete_directive(&before, index).unwrap();
        source.replace_range(edit.range, &edit.new_text);
        let mut after = parse("test.bean", source.as_bytes(), Limits::default());
        assert!(after.diagnostics.is_empty(), "{source}");
        before.directives.remove(index);
        for d in before.directives.iter_mut().chain(&mut after.directives) {
            forget_locations(d);
        }
        assert_eq!(before.directives, after.directives, "{source}");
        let found: Vec<_> = after
            .tree
            .tokens
            .iter()
            .filter(|t| t.kind == superbean_syntax::Kind::Comment)
            .map(|t| &source[t.span.start as usize..t.span.end as usize])
            .collect();
        assert_eq!(comments, found, "{source}");
    }
}
