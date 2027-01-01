use std::collections::BTreeMap;
#[derive(Debug, Clone)]
pub struct FileData {
    pub bytes: Vec<u8>,
    pub modified_ns: i128,
}
impl From<Vec<u8>> for FileData {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            modified_ns: 0,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Child {
    pub name: String,
    pub directory: bool,
}
/// A directory may contain both readable entries and individual failures.
#[derive(Default)]
pub struct Listing {
    pub children: Vec<Child>,
    pub errors: Vec<String>,
    /// These names remain files for glob matching and document discovery.
    pub dangling: std::collections::BTreeSet<String>,
}
/// Paths are absolute slash-separated virtual paths. The source must enforce
/// the same roots after resolving symlinks, including directory listings.
/// Return immediate children in enumeration order, without "." or "..".
pub trait FileSource {
    fn read(&self, path: &str) -> Result<FileData, String>;
    fn list(&self, path: &str) -> Result<Vec<Child>, String>;
    fn listing(&self, path: &str) -> Result<Listing, String> {
        Ok(Listing {
            children: self.list(path)?,
            ..Listing::default()
        })
    }
    /// True for a file or a directory. Do not read the content.
    fn exists(&self, path: &str) -> Result<bool, String>;
}
#[derive(Default)]
pub struct Memory(pub BTreeMap<String, Vec<u8>>);
impl FileSource for Memory {
    fn read(&self, path: &str) -> Result<FileData, String> {
        self.0
            .get(path)
            .cloned()
            .map(Into::into)
            .ok_or_else(|| format!("No such file: {path}"))
    }
    fn list(&self, path: &str) -> Result<Vec<Child>, String> {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let mut items = BTreeMap::new();
        for key in self.0.keys() {
            if let Some(tail) = key.strip_prefix(&prefix) {
                let (name, dir) = tail
                    .split_once('/')
                    .map_or((tail, false), |(s, _)| (s, true));
                items.insert(name.to_owned(), dir);
            }
        }
        if items.is_empty() {
            return Err(format!("No such directory: {path}"));
        }
        Ok(items
            .into_iter()
            .map(|(name, directory)| Child { name, directory })
            .collect())
    }
    fn exists(&self, path: &str) -> Result<bool, String> {
        if path == "/" || self.0.contains_key(path) {
            return Ok(true);
        }
        let prefix = format!("{path}/");
        Ok(self
            .0
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(key, _)| key.starts_with(&prefix)))
    }
}
pub(crate) fn parent(s: &str) -> &str {
    s.rsplit_once('/')
        .map(|(p, _)| p)
        .filter(|p| !p.is_empty())
        .unwrap_or("/")
}
pub(crate) fn join(base: &str, path: &str) -> String {
    let mut parts = vec![];
    for p in (if path.starts_with('/') { "" } else { base })
        .split('/')
        .chain(path.split('/'))
    {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}
pub(crate) fn valid(s: &str) -> bool {
    !matches!(s, "" | "." | "..") && !s.contains(['/', '\0'])
}
pub(crate) fn allowed(roots: &[String], path: &str) -> bool {
    !path.contains('\0')
        && roots.iter().any(|r| {
            r == "/" || r == path || path.strip_prefix(r).is_some_and(|s| s.starts_with('/'))
        })
}
pub(crate) fn matches(pattern: &str, name: &str) -> bool {
    if name.starts_with('.') && !pattern.starts_with('.') {
        return false;
    }
    let p: Vec<_> = pattern.chars().collect();
    let n: Vec<_> = name.chars().collect();
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        let mut end = i + 1;
        let ok = match p.get(i) {
            Some('*') => {
                i += 1;
                star = Some((i, j));
                continue;
            }
            Some('?') => true,
            Some('[') => {
                let neg = p.get(end) == Some(&'!');
                let start = end + usize::from(neg);
                let from = start + usize::from(p.get(start) == Some(&']'));
                if let Some(k) = p[from..].iter().position(|&c| c == ']') {
                    let stop = from + k;
                    end = stop + 1;
                    let mut hit = false;
                    let mut a = start;
                    while a < stop {
                        if a + 2 < stop && p[a + 1] == '-' {
                            hit |= (p[a]..=p[a + 2]).contains(&n[j]);
                            a += 3;
                        } else {
                            hit |= p[a] == n[j];
                            a += 1;
                        }
                    }
                    hit != neg
                } else {
                    n[j] == '['
                }
            }
            Some(c) => *c == n[j],
            None => false,
        };
        if ok {
            i = end;
            j += 1;
        } else if let Some((resume, prev)) = star {
            i = resume;
            j = prev + 1;
            star = Some((i, j));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}
