use crate::tables::{DIGIT, FOLDS, SPACE, WORD};
use std::fmt::Write;

type Range = (u32, u32);
const END: u32 = 0x10ffff;

#[derive(Debug, Default)]
pub struct Class(Vec<Range>);

impl Class {
    pub fn single(value: u32) -> Self {
        Self(vec![(value, value)])
    }

    pub fn shorthand(code: char, ascii: bool) -> Self {
        let ranges: &[Range] = match (code.to_ascii_lowercase(), ascii) {
            ('w', false) => WORD,
            ('s', false) => SPACE,
            ('d', false) => DIGIT,
            ('w', true) => &[(48, 57), (65, 90), (95, 95), (97, 122)],
            ('s', true) => &[(9, 13), (32, 32)],
            _ => &[(48, 57)],
        };
        let class = Self(ranges.to_vec());
        if code.is_uppercase() {
            class.invert()
        } else {
            class
        }
    }

    pub fn contains(&self, c: char) -> bool {
        contains(&self.0, c as u32)
    }

    pub fn add(&mut self, class: Self) {
        self.0.extend(class.0);
    }

    pub fn range(&mut self, start: Self, end: Self) -> crate::Result<()> {
        let [(a, b)] = start.0[..] else {
            return Err(crate::bad("invalid range"));
        };
        let [(c, d)] = end.0[..] else {
            return Err(crate::bad("invalid range"));
        };
        if a != b || c != d || a > d {
            return Err(crate::bad("invalid character range"));
        }
        self.0.push((a, d));
        Ok(())
    }

    fn merge(&mut self) {
        self.0.sort_unstable();
        let mut len = 0;
        for i in 0..self.0.len() {
            let (a, b) = self.0[i];
            if len > 0 && self.0[len - 1].1 + 1 >= a {
                self.0[len - 1].1 = self.0[len - 1].1.max(b);
            } else {
                self.0[len] = (a, b);
                len += 1;
            }
        }
        self.0.truncate(len);
    }

    pub fn finish(mut self, ignore: bool, ascii: bool, negative: bool) -> Self {
        self.merge();
        if ignore {
            let len = self.0.len();
            for i in 0..len {
                let (lo, hi) = self.0[i];
                let start = FOLDS.partition_point(|&(c, _)| c < lo);
                for &(c, other) in &FOLDS[start..] {
                    if c > hi || (ascii && c > 127) {
                        break;
                    }
                    if !ascii || other < 128 {
                        self.0.push((other, other));
                    }
                }
            }
            self.merge();
        }
        if negative { self.invert() } else { self }
    }

    pub fn size(&self) -> usize {
        self.0.len()
    }

    pub fn invert(self) -> Self {
        let mut next = 0;
        let mut out = vec![];
        for (a, b) in self.0 {
            if next < a {
                out.push((next, a - 1));
            }
            next = b + 1;
        }
        if next <= END {
            out.push((next, END));
        }
        Self(out)
    }

    pub fn print(&self, s: &mut String) {
        let start = s.len();
        s.push('[');
        for &(mut a, mut b) in &self.0 {
            if (0xd800..=0xdfff).contains(&a) {
                a = 0xe000;
            }
            if (0xd800..=0xdfff).contains(&b) {
                b = 0xd7ff;
            }
            if a > b {
                continue;
            }
            write!(s, r"\x{{{a:x}}}").unwrap();
            if a != b {
                write!(s, r"-\x{{{b:x}}}").unwrap();
            }
        }
        if s.len() == start + 1 {
            s.push_str(r"^\x{0}-\x{10ffff}");
        }
        s.push(']');
    }
}

pub fn contains(ranges: &[Range], c: u32) -> bool {
    ranges
        .get(ranges.partition_point(|&(_, end)| end < c))
        .is_some_and(|&(start, _)| start <= c)
}

pub fn word(c: char, ascii: bool) -> bool {
    if ascii {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        contains(WORD, c as u32)
    }
}
