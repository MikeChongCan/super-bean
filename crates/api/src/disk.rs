use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};
use unicode_normalization::UnicodeNormalization;
fn normalize(s: &str) -> String {
    if cfg!(target_os = "macos") {
        s.nfc().collect()
    } else {
        s.into()
    }
}
fn virtual_name(p: &Path) -> Result<String, String> {
    let s = normalize(p.to_str().ok_or("non-UTF-8 filename")?);
    if cfg!(windows) {
        Ok(drive_virtual(&s))
    } else {
        Ok(s)
    }
}
fn drive_virtual(s: &str) -> String {
    if let Some(path) = s.strip_prefix(r"\\").filter(|p| !p.starts_with(r"?\")) {
        return format!("/UNC/{}", path.replace('\\', "/"));
    }
    format!("/{}", s.trim_start_matches(r"\\?\").replace('\\', "/"))
}
fn drive_native(s: &str) -> String {
    if let Some(path) = s.strip_prefix("/UNC/") {
        return format!(r"\\{}", path.replace('/', "\\"));
    }
    if s.starts_with('/') && s.as_bytes().get(2) == Some(&b':') {
        s[1..].replace('/', "\\")
    } else {
        s.into()
    }
}
fn drive_message(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest
        .as_bytes()
        .windows(4)
        .position(|w| w[0] == b'/' && w[1].is_ascii_alphabetic() && &w[2..] == b":/")
    {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[4..]
            .find(['"', ':', '\n'])
            .map_or(rest.len(), |n| n + 4);
        out.push_str(&drive_native(&rest[..end]));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}
pub(super) fn message(s: &str) -> String {
    if cfg!(windows) {
        drive_message(s)
    } else {
        s.into()
    }
}
pub(super) fn native(s: &str) -> String {
    if cfg!(windows) {
        drive_native(s)
    } else {
        s.into()
    }
}
/// Native filesystem restricted to canonical directory roots.
pub struct Disk(Option<Vec<PathBuf>>);
impl Disk {
    /// Use process permissions for the CLI. Applications should use explicit roots.
    pub fn unrestricted() -> Self {
        Self(None)
    }
    /// Resolve authorized directories once.
    pub fn new(roots: Vec<PathBuf>) -> Result<Self, Error> {
        let mut paths = vec![];
        for root in roots {
            let p = root.canonicalize().map_err(|e| Error::Io(e.to_string()))?;
            if !p.is_dir() {
                return Err(Error::Io("expected directory".into()));
            }
            virtual_name(&p).map_err(Error::Io)?;
            paths.push(p)
        }
        Ok(Self(Some(paths)))
    }
    /// Build a virtual request for an existing native file.
    pub fn request(&self, file: &Path) -> Result<Request, Error> {
        let p = file.canonicalize().map_err(|e| Error::Io(e.to_string()))?;
        if !p.is_file()
            || !self
                .0
                .as_ref()
                .is_none_or(|roots| roots.iter().any(|r| p.starts_with(r)))
        {
            return Err(Error::Io("expected file inside authorized roots".into()));
        }
        Ok(Request::new(
            virtual_name(&p).map_err(Error::Io)?,
            self.0
                .as_deref()
                .map_or_else(
                    || Ok(vec![String::from("/")]),
                    |roots| {
                        roots
                            .iter()
                            .map(|r| virtual_name(r))
                            .collect::<Result<Vec<_>, _>>()
                    },
                )
                .map_err(Error::Io)?,
        ))
    }
    fn resolve(&self, path: &str) -> std::io::Result<PathBuf> {
        let p = fs::canonicalize(native(path))?;
        if self
            .0
            .as_ref()
            .is_none_or(|roots| roots.iter().any(|r| p.starts_with(r)))
        {
            Ok(p)
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "outside authorized roots",
            ))
        }
    }
}
impl FileSource for Disk {
    fn read(&self, path: &str) -> Result<FileData, String> {
        let p = self.resolve(path).map_err(|e| e.to_string())?;
        let m = p.metadata().map_err(|e| e.to_string())?;
        if !m.is_file() {
            return Err("expected regular file".into());
        }
        let modified_ns = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as i128);
        Ok(FileData {
            bytes: fs::read(p).map_err(|e| e.to_string())?,
            modified_ns,
        })
    }
    fn list(&self, path: &str) -> Result<Vec<Child>, String> {
        let listing = self.listing(path)?;
        if listing.children.is_empty() && !listing.errors.is_empty() {
            return Err(listing.errors.join("\n"));
        }
        Ok(listing.children)
    }
    fn listing(&self, path: &str) -> Result<Listing, String> {
        let dir = self.resolve(path).map_err(|e| e.to_string())?;
        let mut result = Listing::default();
        for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let item = match item {
                Ok(item) => item,
                Err(e) => {
                    result.errors.push(format!("{path}: {e}"));
                    continue;
                }
            };
            let Some(name) = item.file_name().to_str().map(normalize) else {
                result
                    .errors
                    .push(format!("{path}: non-UTF-8 filename {:?}", item.file_name()));
                continue;
            };
            let file = virtual_name(&item.path())?;
            let directory = match self.resolve(&file).and_then(fs::metadata) {
                Ok(m) => m.is_dir(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    result.dangling.insert(name.clone());
                    false
                }
                Err(e) => {
                    result.errors.push(format!("{file}: {e}"));
                    continue;
                }
            };
            result.children.push(Child { name, directory });
        }
        Ok(result)
    }
    fn exists(&self, path: &str) -> Result<bool, String> {
        match self.resolve(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }
}
#[test]
fn windows_drive_paths() {
    assert_eq!(
        drive_native(&drive_virtual(r"\\?\UNC\server\share\a.bean")),
        r"\\server\share\a.bean"
    );
    assert_eq!(drive_virtual(r"\\?\C:\books\a.bean"), "/C:/books/a.bean");
    assert_eq!(drive_native("/C:/books/a.bean"), r"C:\books\a.bean");
    assert_eq!(
        drive_message("Cannot read /C:/a b/input.bean: denied"),
        r"Cannot read C:\a b\input.bean: denied"
    );
}
