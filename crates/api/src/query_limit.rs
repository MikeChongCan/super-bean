use crate::Error;

pub(super) fn check(sql: &str) -> Result<(), Error> {
    // The parser bounds each expression and bounds syntax nesting. A subquery
    // can still compile a deep expression while its parent is compiling one.
    const MAX_NESTED_QUERY_WORK: usize = 128;
    let (mut queries, mut work) = (0, 0);
    let mut input = sql.as_bytes();
    while let [first, rest @ ..] = input {
        input = match *first {
            b';' => break,
            quote @ (b'\'' | b'"') => {
                let Some(end) = rest.iter().position(|&byte| byte == quote) else {
                    break;
                };
                &rest[end + 1..]
            }
            b'/' if rest.starts_with(b"*") => {
                let Some(end) = rest[1..].windows(2).position(|pair| pair == b"*/") else {
                    break;
                };
                &rest[end + 3..]
            }
            _ if first.is_ascii_alphabetic() || matches!(*first, b'_' | b'#') => {
                let end = 1 + rest
                    .iter()
                    .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                    .count();
                let word = input[..end].split(|&byte| byte == b'_').next().unwrap();
                if [b"select".as_slice(), b"print", b"journal", b"balances"]
                    .iter()
                    .any(|keyword| word.eq_ignore_ascii_case(keyword))
                {
                    queries += 1;
                    work += 1;
                } else if [b"and".as_slice(), b"or", b"not", b"in", b"between", b"is"]
                    .iter()
                    .any(|keyword| word.eq_ignore_ascii_case(keyword))
                {
                    work += 1;
                }
                &input[end..]
            }
            byte => {
                work += usize::from(b"([.+-*/%!=<>~".contains(&byte));
                rest
            }
        };
        if queries > 1 && work > MAX_NESTED_QUERY_WORK {
            return Err(Error::Query("nested BQL query exceeds stack limit".into()));
        }
    }
    Ok(())
}
