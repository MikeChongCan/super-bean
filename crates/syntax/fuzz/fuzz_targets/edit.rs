#![no_main]
//! Input: one byte that selects a directive, then the ledger.
use superbean_syntax::*;
use libfuzzer_sys::fuzz_target;

fn directives(parsed: &ParseResult) -> Vec<Option<String>> {
    let print = |d| print_directive(d, &Default::default()).ok();
    parsed.directives.iter().map(print).collect()
}

fn comments<'a>(parsed: &ParseResult, text: &'a str) -> Vec<&'a str> {
    let comments = parsed.tree.tokens.iter().filter(|t| t.kind == Kind::Comment);
    comments
        .map(|t| text[t.span.start as usize..t.span.end as usize].trim_end())
        .collect()
}

fn apply(text: &str, edit: DirectiveEdit) -> (String, ParseResult) {
    let mut text = text.to_owned();
    text.replace_range(edit.range, &edit.new_text);
    let parsed = parse("fuzz", text.as_bytes(), Limits::default());
    assert!(parsed.diagnostics.is_empty(), "{text:?}");
    (text, parsed)
}

fuzz_target!(|bytes: &[u8]| {
    let Some((&index, bytes)) = bytes.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let before = parse("fuzz", bytes, Limits::default());
    if !before.diagnostics.is_empty() || before.directives.is_empty() {
        return;
    }
    let index = index as usize % before.directives.len();
    let mut expected = directives(&before);

    if let Ok(edit) = insert_directive(&before, index, "2000-01-01 open Assets:Fuzz") {
        let (new, after) = apply(text, edit);
        let mut found = directives(&after);
        assert!(found.remove(index).unwrap().contains("open Assets:Fuzz"));
        assert_eq!(expected, found, "{text:?}");
        assert_eq!(comments(&before, text), comments(&after, &new), "{text:?}");
    }
    if let Ok(edit) = delete_directive(&before, index) {
        let (new, after) = apply(text, edit);
        expected.remove(index);
        assert_eq!(expected, directives(&after), "{text:?}");
        assert_eq!(comments(&before, text), comments(&after, &new), "{text:?}");
    }
});
