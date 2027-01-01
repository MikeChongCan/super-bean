use serde_json::{Value, json};
use std::io::BufRead;
use superbean_regex::{Regex, Result};

fn evaluate(pattern: &str, text: &str, ignore: bool, template: &str) -> Result<Value> {
    let re = Regex::new(pattern, ignore)?;
    let search = re.search(text)?;
    let groups = search.as_ref().map(|m| m.groups().collect::<Vec<_>>());
    let prefix = if re.prefix(text)? {
        json!(groups)
    } else {
        Value::Null
    };
    let names = search.as_ref().map(|m| {
        re.names()
            .iter()
            .map(|(k, i)| (k, m.get(*i)))
            .collect::<std::collections::BTreeMap<_, _>>()
    });
    let mut all = vec![];
    re.for_each(text, |m| {
        let captures: Vec<_> = m.groups().skip(1).map(Option::unwrap_or_default).collect();
        all.push(match captures.as_slice() {
            [] => json!(m.get(0)),
            [s] => json!(s),
            _ => json!(captures),
        });
    })?;
    Ok(json!([prefix, groups, names, all, re.sub(template, text)?]))
}

#[test]
#[ignore = "pipe tools/baseline/gen_regex.py into this test"]
fn differential() {
    let (mut total, mut bad) = (0, 0);
    for line in std::io::stdin().lock().lines() {
        let (p, s, i, t, reference): (String, String, bool, String, Value) =
            serde_json::from_str(&line.unwrap()).unwrap();
        let actual = evaluate(&p, &s, i, &t).unwrap_or_else(|e| json!(e.kind));
        if reference != actual {
            bad += 1;
            if bad <= 30 {
                eprintln!("{p:?} {s:?} {i} {t:?}: expected {reference}, got {actual}");
            }
        }
        total += 1;
    }
    println!("{total} regex pairs, {bad} differences");
    assert!(total > 0);
    assert_eq!(bad, 0);
}

#[test]
fn re_2_python_regex_semantics() {
    for (p, s, expected) in [
        ("(?=a)|a", "a", "xx"),
        ("(?i)(i)\\1", "iİ", "x"),
        ("(?i)(s)\\1", "sſ", "sſ"),
        ("(a?)*", "a", "xx"),
        (r"(?x) [# ] # hi", " #", "xx"),
        (r"(?a:\w+)(?u:\w+)", "café", "x"),
        (r"(?<=a)b", "ab", "ax"),
        (r"(?P<n>a)(?P=n)", "aa", "x"),
        (r"(?i)[A-Z]+", "İıſK", "x"),
        (r"(?P<n>a)?(?(n)b|c)", "abc", "xx"),
        (r"\B", "", "x"),
        (r"\z", "a\n", "a\nx"),
        (r"$", "a\n", "ax\nx"),
    ] {
        assert_eq!(
            Regex::new(p, false).unwrap().sub("x", s).unwrap(),
            expected,
            "{p:?}"
        );
    }
    let excessive = Regex::new(r"(?=a)(a|aa)+b", false)
        .unwrap()
        .is_match(&"a".repeat(100));
    assert_eq!(excessive.unwrap_err().kind, "RegexLimitError");
}

#[test]
fn re_2_zero_repeats_have_zero_width_and_do_not_discard_group_numbers() {
    let re = Regex::new(r"(?<=(?a:\W?){0})(a){0}(b)", false).unwrap();
    let found = re.search("b").unwrap().unwrap();
    assert_eq!(
        found.groups().collect::<Vec<_>>(),
        [Some("b"), None, Some("b")]
    );
    let re = Regex::new(r"(a){0}(b)", false).unwrap();
    let found = re.search("b").unwrap().unwrap();
    assert_eq!(
        found.groups().collect::<Vec<_>>(),
        [Some("b"), None, Some("b")]
    );
}

#[test]
fn re_2_regular_patterns_run_on_long_accounts() {
    let text = "a".repeat(200_000);
    for p in [r"^(a|aa)+b", r"^(a|aa)+b$", r"\b(a|aa)+b"] {
        assert!(!Regex::new(p, false).unwrap().is_match(&text).unwrap());
    }
}

#[test]
fn re_1_unicode_names_and_aliases() {
    for (name, ch) in [
        ("latin small letter a", 'a'),
        ("HYPHEN-MINUS", '-'),
        ("TIBETAN MARK TSA -PHRU", '\u{f39}'),
        ("HANGUL JUNGSEONG O-E", '\u{1180}'),
        ("HANGUL JUNGSEONG OE", '\u{116c}'),
        ("LF", '\n'),
        ("LINE FEED", '\n'),
        ("NULL", '\0'),
        ("ALERT", '\x07'),
        ("BELL", '🔔'),
        ("CJK UNIFIED IDEOGRAPH-4E00", '一'),
        ("HANGUL SYLLABLE GA", '가'),
        ("cjk unified ideograph-4e00", '一'),
        ("hangul syllable ga", '가'),
        ("TANGUT IDEOGRAPH-17000", '\u{17000}'),
        ("tangut ideograph-18d1e", '\u{18d1e}'),
    ] {
        let re = Regex::new(&format!(r"\N{{{name}}}"), false).unwrap();
        assert!(re.prefix(&ch.to_string()).unwrap(), "{name}");
    }
}

#[test]
fn re_1_reject_loose_names() {
    for name in [
        "latinsmalllettera",
        "LATIN_SMALL_LETTER_A",
        " LF",
        "LF ",
        "HYPHEN MINUS",
        "TIBETAN MARK TSA-PHRU",
        "-",
        "-a",
        "a-",
        "",
        "KEYCAP DIGIT ONE",
        "TANGUT IDEOGRAPH-187FF0",
        "TANGUT IDEOGRAPH-017000",
        "TANGUT IDEOGRAPH-+17000",
        "TANGUT IDEOGRAPH-18800",
    ] {
        assert_eq!(
            Regex::new(&format!(r"\N{{{name}}}"), false)
                .err()
                .unwrap()
                .kind,
            "PatternError",
            "{name}"
        );
    }
}

#[test]
fn re_1_leading_hyphen_is_a_pattern_error() {
    assert_eq!(
        Regex::new(r"Ha\N{-}bzqs]\N{b-{bus{]\}b", false)
            .err()
            .unwrap()
            .kind,
        "PatternError"
    );
}
