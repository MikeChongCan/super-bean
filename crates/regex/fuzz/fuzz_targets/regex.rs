#![no_main]
//! Input: one flag byte, then pattern, subject and replacement separated by NUL.
use superbean_regex::Regex;
use libfuzzer_sys::fuzz_target;

type Groups = Option<((usize, usize), Vec<Option<String>>)>;

/// None means that the step limit stopped the search.
fn search(re: &Regex, text: &str) -> Option<Groups> {
    let found = match re.search(text) {
        Ok(found) => found,
        Err(e) => {
            assert_eq!(e.kind, "RegexLimitError");
            return None;
        }
    };
    Some(found.map(|m| {
        let (a, b) = m.span();
        assert_eq!(m.get(0), Some(&text[a..b]));
        (m.span(), m.groups().map(|g| g.map(str::to_owned)).collect())
    }))
}

fuzz_target!(|bytes: &[u8]| {
    let Some((&flags, rest)) = bytes.split_first() else {
        return;
    };
    let Ok(rest) = std::str::from_utf8(rest) else {
        return;
    };
    let mut parts = rest.split('\0');
    let [pattern, text, template] = std::array::from_fn(|_| parts.next().unwrap_or_default());
    let ignore = flags & 1 != 0;
    let compile = if flags & 2 != 0 { Regex::bql } else { Regex::new };
    let Ok(re) = compile(pattern, ignore) else {
        return;
    };
    let found = search(&re, text);
    if let Some(found) = &found {
        assert_eq!(re.is_match(text).ok(), Some(found.is_some()));
    }
    let _ = re.prefix(text);
    let _ = re.sub(template, text);

    // An empty lookahead changes no match, but only the backtracking engine supports it.
    if let Ok(other) = compile(&format!("(?:{pattern})(?=)"), ignore)
        && let (Some(a), Some(b)) = (found, search(&other, text))
    {
        assert_eq!(a, b, "{pattern:?} on {text:?}");
    }
});
