use crate::{Error, Regex, Result, bad, parse::identifier};

pub(super) enum Replacement {
    Text(String),
    Group(usize),
}

pub(super) fn replacement(re: &Regex, template: &str) -> Result<Vec<Replacement>> {
    let mut parsed = Vec::new();
    let mut literal = String::new();
    let mut chars = template.chars().peekable();
    let find_group = |name: &str| {
        if name.bytes().all(|b| b.is_ascii_digit()) {
            return name
                .parse::<usize>()
                .ok()
                .filter(|i| *i < re.0.parsed.count)
                .ok_or_else(|| bad("invalid group reference"));
        }
        if !identifier(name) {
            return Err(bad("bad character in group name"));
        }
        re.0.parsed.names.get(name).copied().ok_or(Error {
            kind: "IndexError",
            message: "unknown group name",
        })
    };
    while let Some(c) = chars.next() {
        if c != '\\' {
            literal.push(c);
            continue;
        }
        let escaped = chars
            .next()
            .ok_or_else(|| bad("bad escape (end of pattern)"))?;
        let reference = match escaped {
            'g' => {
                if chars.next() != Some('<') {
                    return Err(bad("missing <"));
                }
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('>') => break,
                        Some(c) => name.push(c),
                        None => return Err(bad("missing >, unterminated name")),
                    }
                }
                if name.is_empty() {
                    return Err(bad("missing group name"));
                }
                Some(find_group(&name)?)
            }
            '0'..='9' => {
                let mut digits = escaped.to_string();
                let octal = |c: char| ('0'..='7').contains(&c);
                if chars.peek().copied().is_some_and(|c| {
                    if escaped == '0' {
                        octal(c)
                    } else {
                        c.is_ascii_digit()
                    }
                }) {
                    digits.push(chars.next().expect("digit"));
                }
                let is_octal = escaped == '0'
                    || digits.len() == 2
                        && digits.chars().all(octal)
                        && chars.peek().copied().is_some_and(octal);
                if is_octal {
                    if chars.peek().copied().is_some_and(octal) {
                        digits.push(chars.next().expect("octal digit"));
                    }
                    let value =
                        u8::from_str_radix(&digits, 8).map_err(|_| bad("invalid octal escape"))?;
                    literal.push(char::from(value));
                    None
                } else {
                    Some(find_group(&digits)?)
                }
            }
            'a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' | '\\' => {
                literal.push(match escaped {
                    'a' => '\x07',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'v' => '\x0b',
                    _ => '\\',
                });
                None
            }
            c if c.is_ascii_alphabetic() => return Err(bad("bad escape")),
            c => {
                literal.push('\\');
                literal.push(c);
                None
            }
        };
        if let Some(i) = reference {
            if !literal.is_empty() {
                parsed.push(Replacement::Text(std::mem::take(&mut literal)));
            }
            parsed.push(Replacement::Group(i));
        }
    }
    if !literal.is_empty() {
        parsed.push(Replacement::Text(literal));
    }
    Ok(parsed)
}
