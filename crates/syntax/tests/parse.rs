use superbean_syntax::*;
use superbean_types::*;
fn check(input: &[u8]) -> ParseResult {
    let r = parse("input", input, Limits::default());
    assert_eq!(r.tree.reconstruct(), input);
    r
}
#[test]
fn lex_5_recovery() {
    let r = check(include_bytes!(
        "../../../tests/ledgers/syntax/LEX-5-bad.bean"
    ));
    assert_eq!(
        r.directives
            .iter()
            .map(|d| d.source.line)
            .collect::<Vec<_>>(),
        [1, 4]
    );
    assert_eq!(r.diagnostics[0].code, ErrorCode::Syntax);
    assert_eq!(r.diagnostics[0].source.line, 3);
}
#[test]
fn dir_13_options_and_declarations() {
    let r=check(b"include \"*.bean\"\nplugin \"m\" \"\"\noption \"name_assets\" \"Cash\"\n2000-01-01 open Cash:A\noption \"name_assets\" \"Assets\"\n2000-01-02 open Assets:B\n");
    assert_eq!(r.declarations.len(), 4);
    assert_eq!(r.accounts[0].roots[0], "Cash");
    assert_eq!(r.accounts[1].roots[0], "Assets");
    assert_eq!(r.options.plugin[0].1.as_deref(), Some(""));
    assert_eq!(r.options.include, ["*.bean"]);
}
#[test]
fn cost_80_observe_written_prices() {
    let r = check(b"2000-01-01 *\n  Assets:A 3 ABC {2.00 # 1.0 USD} @@ 1.000 USD\n");
    let p = &r.options.dcontext.currencies[&Currency::from("USD")];
    assert_eq!(p.fractional_dist.len(), 3);
}
#[test]
fn lex_3_mutations() {
    let mut seed = 62381u64;
    let mut paths = std::fs::read_dir("../../tests/ledgers/syntax")
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        if !path.to_string_lossy().ends_with("good.bean") {
            continue;
        }
        let bytes = std::fs::read(path).unwrap();
        for _ in 0..128 {
            let mut b = bytes.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let i = (seed >> 16) as usize % b.len();
                b[i] = (seed >> 40) as u8;
            }
            check(&b);
        }
    }
}
#[test]
fn expr_2_bounded() {
    for x in ["(".repeat(50000), "-".repeat(50000), "1 / 0".into()] {
        let r = check(format!("2000-01-01 price ABC {x} USD\n").as_bytes());
        assert!(!r.diagnostics.is_empty());
    }
}
#[test]
fn dir_17_precision_overrides_observations() {
    for (input, places) in [
        (
            include_bytes!("../../../tests/ledgers/syntax/DIR-17-good.bean").as_slice(),
            2,
        ),
        (
            include_bytes!("../../../tests/ledgers/syntax/DIR-17-bad.bean").as_slice(),
            0,
        ),
    ] {
        let result = check(input);
        let p = &result.options.dcontext.currencies[&Currency::from("USD")];
        assert_eq!(p.common(), Some(places));
        assert_eq!(p.maximum(), Some(places));
        assert_eq!(p.integer_max, 1);
    }
}
#[test]
fn lex_5_bound_inherited_output() {
    let input = b"pushtag #longtag\n2000-01-01 *\npoptag #longtag\n2000-01-02 *\n";
    let r = parse(
        "test",
        input,
        Limits {
            expansion_bytes: 1,
            ..Limits::default()
        },
    );
    assert_eq!(r.tree.reconstruct(), input);
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.directives.len(), 1);
}
