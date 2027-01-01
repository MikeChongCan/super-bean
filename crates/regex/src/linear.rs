use super::parse::{Atom, Branches, Group, Mode};
use std::fmt::Write;

pub fn compile(branches: &Branches) -> crate::Result<regex::Regex> {
    let mut out = String::new();
    emit(branches, &mut out);
    regex::RegexBuilder::new(&out)
        .nest_limit(1024)
        .build()
        .map_err(|_| crate::limit("linear program size"))
}

fn emit(branches: &Branches, out: &mut String) {
    for (i, branch) in branches.iter().enumerate() {
        if i != 0 {
            out.push('|');
        }
        for n in branch {
            match &n.atom {
                Atom::Set(cls) => cls.print(out),
                Atom::Begin(m) => out.push_str(if *m { r"(?m:^)" } else { r"\A" }),
                Atom::End(true) => out.push_str("(?m:$)"),
                Atom::End(false) | Atom::AbsoluteEnd => out.push_str(r"\z"),
                Atom::Boundary { positive, .. } => {
                    out.push_str(if *positive { r"(?-u:\b)" } else { r"(?-u:\B)" })
                }
                Atom::Nested(kind, inner) => {
                    out.push_str(if matches!(kind, Group::Capture(_)) {
                        "("
                    } else {
                        "(?:"
                    });
                    emit(inner, out);
                    out.push(')');
                }
                _ => unreachable!("non-linear expression"),
            }
            if let Some(q) = n.repeat {
                match (q.min, q.max) {
                    (0, usize::MAX) => out.push('*'),
                    (1, usize::MAX) => out.push('+'),
                    (0, 1) => out.push('?'),
                    (a, b) if a == b => write!(out, "{{{a}}}").unwrap(),
                    (a, usize::MAX) => write!(out, "{{{a},}}").unwrap(),
                    (a, b) => write!(out, "{{{a},{b}}}").unwrap(),
                }
                if q.mode == Mode::Lazy {
                    out.push('?');
                }
            }
        }
    }
}
