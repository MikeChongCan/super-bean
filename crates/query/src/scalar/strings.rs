use super::*;
use std::{cell::RefCell, collections::VecDeque};
use superbean_regex::{Captures, Regex};

thread_local! {
    static REGEXES: RefCell<VecDeque<(String, bool, Regex)>> = const { RefCell::new(VecDeque::new()) };
}

pub(crate) fn regex(pattern: &str, insensitive: bool, pos: usize) -> Result<Regex> {
    REGEXES.with_borrow_mut(|cache| {
        if let Some(i) = cache
            .iter()
            .position(|(s, flag, _)| s == pattern && *flag == insensitive)
        {
            let entry = cache.remove(i).expect("cache entry found");
            let re = entry.2.clone();
            cache.push_front(entry);
            return Ok(re);
        }
        let re =
            Regex::bql(pattern, insensitive).map_err(|e| Error::new(e.kind, pos, e.message))?;
        if cache.len() == 32 {
            cache.pop_back();
        }
        cache.push_front((pattern.to_owned(), insensitive, re.clone()));
        Ok(re)
    })
}

pub(super) fn matches(s: &str, pat: &str, pos: usize) -> Result<bool> {
    regex(pat, true, pos)?
        .is_match(s)
        .map_err(|e| Error::new(e.kind, pos, e.message))
}

fn select_group(captures: &Captures<'_>, n: i64, pos: usize) -> Result<V> {
    let idx = usize::try_from(n)
        .ok()
        .filter(|&n| n < captures.groups().count())
        .ok_or_else(|| Error::new("IndexError", pos, "no such group"))?;
    Ok(captures.get(idx).map_or(V::Null, |m| V::Str(m.to_owned())))
}

fn slice_index(index: i64, n: i64) -> usize {
    let index = if index < 0 { index + n } else { index };
    index.clamp(0, n) as usize
}

fn substring(s: &str, start: i64, end: i64) -> String {
    let size = s.chars().count() as i64;
    let start = slice_index(start, size);
    let end = slice_index(end, size);
    s.chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect()
}

fn split_component(s: &str, sep: &str, n: i64, pos: usize) -> Result<V> {
    if sep.is_empty() {
        return Err(Error::new("ValueError", pos, "empty separator"));
    }
    let component = if n >= 0 {
        usize::try_from(n).ok().and_then(|n| s.split(sep).nth(n))
    } else {
        let parts: Vec<_> = s.split(sep).collect();
        usize::try_from(-i128::from(n))
            .ok()
            .and_then(|offset| parts.len().checked_sub(offset).map(|index| parts[index]))
    };
    component
        .map(|s| V::Str(s.to_owned()))
        .ok_or_else(|| Error::new("IndexError", pos, "list index out of range"))
}

fn max_width(s: &str, width: i64, pos: usize) -> Result<V> {
    if width <= 0 {
        return Err(Error::new(
            "ValueError",
            pos,
            format!("invalid width {width} (must be > 0)"),
        ));
    }
    let width = usize::try_from(width).unwrap_or(usize::MAX);
    let marker = "[...]";
    if width < marker.len() {
        return Err(Error::new(
            "ValueError",
            pos,
            "placeholder too large for max width",
        ));
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<_> = s.chars().collect();
    if chars.len() <= width {
        return Ok(V::Str(s));
    }
    let limit = width.saturating_sub(marker.len() + 1);
    let word = superbean_regex::is_word;
    let letter = |c: char| word(c) && !superbean_regex::is_digit(c);
    let mut boundary = None;
    let mut start = 0;
    // shorten fills one whole line before making room for the placeholder.
    let mut chunk = |end: usize| {
        if end - start > width && start < width {
            if let Some(offset) = chars[start..width].iter().rposition(|&c| c == '-')
                && chars[start..start + offset].iter().any(|&c| c != '-')
                && start + offset < limit
            {
                boundary = Some(start + offset + 1);
            }
        } else if end <= limit && end > start && chars[end - 1] != ' ' {
            boundary = Some(end);
        }
        start = end;
    };
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ' ' {
            chunk(i);
            chunk(i + 1);
        } else if chars[i] == '-' {
            let j = i;
            while chars.get(i) == Some(&'-') {
                i += 1;
            }
            if j == 0 || i == chars.len() {
                continue;
            }
            let prev = chars[j - 1];
            let next = chars[i];
            if i - j >= 2 {
                if (word(prev) || "!\"&',.?".contains(prev)) && word(next) {
                    chunk(j);
                    chunk(i);
                }
            } else if letter(prev)
                && letter(next)
                && (j >= 2 && letter(chars[j - 2])
                    || j >= 3 && chars[j - 2] == '-' && letter(chars[j - 3]))
                && (chars.get(i + 1).is_some_and(|&c| letter(c))
                    || chars.get(i + 1) == Some(&'-')
                        && chars.get(i + 2).is_some_and(|&c| letter(c)))
            {
                chunk(i);
            }
            continue;
        }
        i += 1;
    }
    chunk(chars.len());
    let shortened = if let Some(i) = boundary {
        let mut out: String = chars[..i].iter().collect();
        out.push(' ');
        out.push_str(marker);
        out
    } else {
        marker.to_owned()
    };
    Ok(V::Str(shortened))
}

fn as_strings(v: &V, pos: usize) -> Result<Vec<&str>> {
    match v {
        V::Set(s) | V::FrozenSet(s) => Ok(s.iter().map(String::as_str).collect()),
        V::List(l) | V::Tuple(l) => l
            .iter()
            .map(|v| match v {
                V::Str(s) => Ok(s.as_str()),
                _ => Err(Error::new("TypeError", pos, "expected a string in the set")),
            })
            .collect(),
        _ => Err(Error::new("TypeError", pos, "expected a set")),
    }
}

pub(super) fn call(name: &str, args: &[V], pos: usize) -> Result<V> {
    Ok(match (name, args) {
        ("length", [V::Str(s)]) => V::Int(s.chars().count() as i64),
        ("length", [V::Set(s) | V::FrozenSet(s)]) => V::Int(s.len() as i64),
        ("length", [V::List(l) | V::Tuple(l)]) => V::Int(l.len() as i64),
        ("upper", [V::Str(s)]) => V::Str(s.to_uppercase()),
        ("lower", [V::Str(s)]) => V::Str(s.to_lowercase()),
        ("substr", [V::Str(s), start, end]) => V::Str(substring(
            s,
            clamp_int(start).expect("integer slice start"),
            clamp_int(end).expect("integer slice end"),
        )),
        ("splitcomp", [V::Str(s), V::Str(sep), V::Int(n)]) => {
            return split_component(s, sep, *n, pos);
        }
        ("splitcomp", [V::Str(s), V::Str(sep), V::BigInt(_)]) => {
            if sep.is_empty() {
                return split_component(s, sep, 0, pos);
            }
            return Err(Error::new(
                "IndexError",
                pos,
                "cannot fit 'int' into an index-sized integer",
            ));
        }
        ("maxwidth", [V::Str(s), n]) => {
            return max_width(s, clamp_int(n).expect("integer width"), pos);
        }
        ("grep", [V::Str(pat), V::Str(s)]) => regex(pat, false, pos)?
            .search(s)
            .map_err(|e| Error::new(e.kind, pos, e.message))?
            .map_or(V::Null, |m| V::Str(m.get(0).unwrap().to_owned())),
        ("grepn", [V::Str(pat), V::Str(s), n]) => {
            let re = regex(pat, false, pos)?;
            return re
                .search(s)
                .map_err(|e| Error::new(e.kind, pos, e.message))?
                .map_or(Ok(V::Null), |m| {
                    select_group(&m, clamp_int(n).expect("integer group index"), pos)
                });
        }
        ("subst", [V::Str(pat), V::Str(repl), V::Str(s)]) => V::Str(
            regex(pat, false, pos)?
                .sub(repl, s)
                .map_err(|e| Error::new(e.kind, pos, e.message))?,
        ),
        ("joinstr", [items]) => V::Str(as_strings(items, pos)?.join(",")),
        ("findfirst", [V::Str(pat), items]) => {
            let items = as_strings(items, pos)?;
            if items.is_empty() {
                return Ok(V::Null);
            }
            let re = regex(pat, false, pos)?;
            for item in items {
                if re
                    .prefix(item)
                    .map_err(|e| Error::new(e.kind, pos, e.message))?
                {
                    return Ok(V::Str(item.to_owned()));
                }
            }
            V::Null
        }
        _ => {
            return Err(Error::new(
                "TypeError",
                pos,
                format!("invalid arguments to {name}()"),
            ));
        }
    })
}
