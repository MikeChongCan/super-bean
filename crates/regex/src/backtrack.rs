//! Explicit continuations keep repetitions off the call stack. Charge a branch
//! for the state it copies so that the same limit also bounds retained memory.
use super::{Captures, Result, class::word, limit, parse::*};

#[derive(Clone, Copy)]
enum Task<'a> {
    Choose(&'a [Vec<Node>]),
    Sequence(&'a [Node]),
    Atom(&'a Atom),
    Repeat(&'a Node, usize, Option<usize>),
    Capture(usize, usize),
    Commit(usize),
    Assert {
        mark: usize,
        positive: bool,
        position: usize,
    },
}

#[derive(Clone)]
struct State<'a> {
    pos: usize,
    todo: Vec<Task<'a>>,
    groups: Vec<Option<(usize, usize)>>,
}

fn charge(left: &mut usize, n: usize) -> Result<()> {
    *left = left
        .checked_sub(n)
        .ok_or_else(|| limit("backtracking steps"))?;
    Ok(())
}

impl<'a> State<'a> {
    fn save(&self, alternatives: &mut Vec<Self>, left: &mut usize) -> Result<()> {
        charge(left, 8 + self.todo.len() + self.groups.len())?;
        alternatives.push(self.clone());
        Ok(())
    }

    fn step(
        &mut self,
        task: Task<'a>,
        alts: &mut Vec<Self>,
        text: &str,
        left: &mut usize,
        legacy: bool,
    ) -> Result<bool> {
        let pos = self.pos;
        let tail = &text[pos..];
        let next = tail.chars().next();
        let prev = text[..pos].chars().next_back();
        match task {
            Task::Sequence(nodes) => {
                if let Some((n, rest)) = nodes.split_first() {
                    if !rest.is_empty() {
                        self.todo.push(Task::Sequence(rest));
                    }
                    if let Some(q) = n.repeat {
                        if q.mode == Mode::Possessive {
                            self.todo.push(Task::Commit(alts.len()));
                        }
                        self.todo.push(Task::Repeat(n, 0, None));
                    } else {
                        self.todo.push(Task::Atom(&n.atom));
                    }
                }
            }
            Task::Choose(branches) => {
                if branches.len() > 1 {
                    self.save(alts, left)?;
                    alts.last_mut()
                        .unwrap()
                        .todo
                        .push(Task::Choose(&branches[1..]));
                }
                self.todo.push(Task::Sequence(&branches[0]));
            }
            Task::Capture(id, start) => self.groups[id] = Some((start, pos)),
            Task::Commit(mark) => alts.truncate(mark),
            Task::Assert {
                mark,
                positive,
                position,
            } => {
                alts.truncate(mark);
                if !positive {
                    return Ok(false);
                }
                self.pos = position;
            }
            Task::Repeat(n, count, previous) => {
                let q = n.repeat.unwrap();
                if count == q.max || (count >= q.min && previous == Some(pos)) {
                    return Ok(true);
                }
                let mark = alts.len();
                if count >= q.min {
                    self.save(alts, left)?;
                }
                let target = if count >= q.min && q.mode == Mode::Lazy {
                    alts.last_mut().unwrap()
                } else {
                    self
                };
                target.todo.push(Task::Repeat(n, count + 1, Some(pos)));
                if q.mode == Mode::Possessive {
                    // CPython commits each iteration, even before the minimum.
                    target.todo.push(Task::Commit(mark));
                }
                target.todo.push(Task::Atom(&n.atom));
            }
            Task::Atom(atom) => match atom {
                Atom::Begin(m) => return Ok(pos == 0 || (*m && prev == Some('\n'))),
                Atom::AbsoluteEnd => return Ok(tail.is_empty()),
                Atom::End(m) => {
                    return Ok(tail.is_empty() || tail == "\n" || (*m && next == Some('\n')));
                }
                Atom::Boundary { ascii, positive } => {
                    let check = |c| word(c, *ascii);
                    return Ok(!(legacy && text.is_empty())
                        && (prev.is_some_and(check) != next.is_some_and(check)) == *positive);
                }
                Atom::Set(cls) => {
                    let Some(c) = next.filter(|c| cls.contains(*c)) else {
                        return Ok(false);
                    };
                    self.pos += c.len_utf8();
                }
                Atom::Reference { id, ignore, ascii } => {
                    let Some((a, b)) = self.groups[*id] else {
                        return Ok(false);
                    };
                    charge(left, b - a)?;
                    let lower = |c: char| {
                        if !ignore {
                            c
                        } else if *ascii {
                            c.to_ascii_lowercase()
                        } else {
                            c.to_lowercase().next().unwrap()
                        }
                    };
                    let mut actual = tail.chars();
                    for c in text[a..b].chars() {
                        if actual.next().map(lower) != Some(lower(c)) {
                            return Ok(false);
                        }
                    }
                    self.pos = text.len() - actual.as_str().len();
                }
                Atom::Nested(kind, branches) => {
                    match *kind {
                        Group::Plain => {}
                        Group::Atomic => self.todo.push(Task::Commit(alts.len())),
                        Group::Capture(id) => self.todo.push(Task::Capture(id, pos)),
                        Group::Conditional(id) => {
                            let which = usize::from(self.groups[id].is_none());
                            if let Some(nodes) = branches.get(which) {
                                self.todo.push(Task::Sequence(nodes));
                            }
                            return Ok(true);
                        }
                        Group::Look { positive, behind } => {
                            let mark = alts.len();
                            let mut start = pos;
                            if let Some(count) = behind
                                && count > 0
                            {
                                charge(left, count.min(pos))?;
                                let Some((i, _)) = text[..pos].char_indices().rev().nth(count - 1)
                                else {
                                    return Ok(!positive);
                                };
                                start = i;
                            }
                            if !positive {
                                self.save(alts, left)?;
                            }
                            self.todo.push(Task::Assert {
                                mark,
                                positive,
                                position: pos,
                            });
                            self.pos = start;
                        }
                    }
                    self.todo.push(Task::Choose(branches));
                }
            },
        }
        Ok(true)
    }
}

pub fn run<'s>(
    pattern: &Parsed,
    text: &'s str,
    start: usize,
    nonempty: bool,
    anchored: bool,
    left: &mut usize,
) -> Result<Option<Captures<'s>>> {
    let mut pos = start;
    let mut alternatives = vec![];
    loop {
        charge(left, pattern.count)?;
        let mut state = State {
            pos,
            todo: vec![Task::Choose(&pattern.branches)],
            groups: vec![None; pattern.count],
        };
        loop {
            charge(left, 1)?;
            if let Some(task) = state.todo.pop() {
                if state.step(task, &mut alternatives, text, left, pattern.legacy)? {
                    continue;
                }
            } else if !nonempty || state.pos > start {
                state.groups[0] = Some((pos, state.pos));
                return Ok(Some(Captures {
                    text,
                    groups: state.groups,
                }));
            }
            let Some(previous) = alternatives.pop() else {
                break;
            };
            state = previous;
        }
        if anchored || pos == text.len() {
            return Ok(None);
        }
        pos += text[pos..].chars().next().unwrap().len_utf8();
    }
}
