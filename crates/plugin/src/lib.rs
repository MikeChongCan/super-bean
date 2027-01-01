//! Single-plugin worker interface.
#![deny(missing_docs)]
#![doc=include_str!("../WIRE.md")]
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use superbean_types::{
    Diagnostic, Directive, MAX_VALUE_DEPTH, Options, RelatedEntry, Source, check_account_size,
};

/// A transport for one worker. Implementations enqueue messages without
/// waiting for execution. The host feeds worker replies back to the engine.
pub trait PluginRunner: Send + Sync {
    /// Create a transport for this load when the runner can be shared.
    /// None uses this transport directly.
    fn for_load(&self) -> Option<Box<dyn PluginRunner + '_>> {
        None
    }
    /// Start the worker without waiting for Python. Return true if end_load
    /// is required even when the load stops before begin_load.
    fn prestart(&self, _load: u64) -> bool {
        false
    }
    /// Set the plugin search path collected from all files in this load.
    fn begin_load(&self, _paths: &std::collections::BTreeSet<String>) {}
    /// Release this load's interpreter and opaque handles.
    fn end_load(&self) {}
    /// Queue Run, file reply or Cancel. Errors describe transport failure.
    fn send(&self, message: Message) -> Result<(), String>;
    /// Wait at most `timeout` for the next worker response. None means that the
    /// plugin still runs. Block the thread, do not spin.
    fn poll(&self, timeout: std::time::Duration) -> Result<Option<Message>, String>;
}

/// Allocate a worker load ID unique within this host process.
pub fn next_load_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .expect("load IDs exhausted")
}
/// All state committed atomically after one plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginState {
    /// Booked entries.
    pub entries: Vec<Directive>,
    /// Effective options.
    pub options: Options,
    /// Accumulated diagnostics.
    pub diagnostics: Vec<Diagnostic>,
}
impl PluginState {
    /// Replace every Python handle with its text when making a snapshot.
    pub fn freeze(&mut self) {
        self.entries.iter_mut().for_each(Directive::freeze);
        self.diagnostics.iter_mut().for_each(Diagnostic::freeze);
    }

    /// Accept only the expected successful call. Return any other response
    /// intact, including failure details. The caller must retire the call id.
    pub fn commit(&mut self, load: u64, call: u64, response: Message) -> Result<(), Message> {
        if response.load == load
            && response.call == call
            && let Body::Success(mut next) = response.body
        {
            next.entries.sort_by_key(Directive::sort_key);
            *self = *next;
            Ok(())
        } else {
            Err(response)
        }
    }
}
/// One file in the plugin directory tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// Path relative to the plugin root.
    pub path: String,
    #[serde(with = "serde_bytes")]
    /// Original bytes.
    pub data: Vec<u8>,
}
/// Exactly one plugin invocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Import name.
    pub module: String,
    /// None selects two arguments. Empty text still selects three.
    pub config: Option<String>,
    /// Module tree and dependencies.
    pub files: Vec<File>,
    /// Last committed state.
    pub state: PluginState,
}
/// Versioned on the wire. Every reply echoes both ids.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Worker environment and object handle lifetime.
    pub load: u64,
    /// Unique invocation within this load.
    pub call: u64,
    /// Direction and payload.
    pub body: Body,
}
/// Host and worker messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Body {
    /// Host starts one plugin.
    Run(Box<Request>),
    /// Worker completed one plugin.
    Success(Box<PluginState>),
    /// Worker requests an authorized file.
    Read(String),
    /// Worker requests a directory listing.
    List(String),
    /// Host supplies file bytes.
    Contents(#[serde(with = "serde_bytes")] Vec<u8>),
    /// Host supplies directory entries.
    Directory(Vec<String>),
    /// Host rejects or cannot satisfy the request.
    FileError(String),
    /// Host cancels the call.
    Cancel,
    /// Worker failed. No replacement state accompanies a failure.
    Failure {
        /// Explanation for the user.
        message: String,
        /// Worker traceback.
        traceback: String,
    },
}
/// Current protocol revision.
pub const VERSION: u8 = 1;
/// Maximum frame length, including header.
pub const MAX_FRAME: usize = 512 * 1024 * 1024;
// Each Dict adds a tag, a list and a key-value pair. The longest fixed path
// is a Run carrying an Amount in a diagnostic's related posting metadata.
const MAX_FRAME_DEPTH: usize = 16 + 3 * MAX_VALUE_DEPTH;
/// Invalid worker data or an unsupported frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    /// Unsupported revision.
    Version,
    /// Invalid, noncanonical or truncated input.
    Malformed,
    /// Byte or depth limit exceeded.
    Limit,
}
impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "worker frame: {self:?}")
    }
}
impl std::error::Error for WireError {}
use WireError::{Limit, Malformed};
/// Check metadata and account sizes before serialization and before applying a plugin.
pub fn check_plugin_output(
    entries: &[Directive],
    diagnostics: &[Diagnostic],
    options: &Options,
) -> Result<(), (Option<Source>, &'static str)> {
    let at_directive = |(source, reason): (&Source, &'static str)| (Some(source.clone()), reason);
    for entry in entries {
        entry.check_input_sizes().map_err(at_directive)?;
    }
    for diagnostic in diagnostics {
        match &diagnostic.entry {
            Some(RelatedEntry::Parsed(entry)) => entry.check_input_sizes(),
            Some(RelatedEntry::Booked(entry)) => entry.check_input_sizes(),
            None => Ok(()),
        }
        .map_err(at_directive)?;
    }
    [
        &options.name_assets,
        &options.name_liabilities,
        &options.name_equity,
        &options.name_income,
        &options.name_expenses,
        &options.account_previous_balances,
        &options.account_previous_earnings,
        &options.account_previous_conversions,
        &options.account_current_earnings,
        &options.account_current_conversions,
        &options.account_unrealized_gains,
    ]
    .into_iter()
    .chain(options.account_rounding.as_ref())
    .try_for_each(|account| check_account_size(account).map_err(|reason| (None, reason)))
}

/// Encode a single canonical frame.
pub fn encode(message: &Message) -> Result<Vec<u8>, WireError> {
    let state = match &message.body {
        Body::Run(req) => Some(&req.state),
        Body::Success(state) => Some(state.as_ref()),
        _ => None,
    };
    if let Some(state) = state {
        check_plugin_output(&state.entries, &state.diagnostics, &state.options)
            .map_err(|_| Limit)?;
    }
    let mut bytes = b"BCPL".to_vec();
    bytes.push(VERSION);
    rmp_serde::encode::write(&mut bytes, message).map_err(|_| Malformed)?;
    validate(&bytes)?;
    Ok(bytes)
}
/// Encode a worker reply, returning a Failure for the same call if encoding fails.
pub fn encode_reply(message: &Message) -> Result<Vec<u8>, WireError> {
    encode(message).or_else(|reason| {
        encode(&Message {
            load: message.load,
            call: message.call,
            body: Body::Failure {
                message: format!("Could not encode plugin reply: {reason}"),
                traceback: String::new(),
            },
        })
    })
}
/// Decode exactly one frame. Check structure before allocating collections.
pub fn decode(bytes: &[u8]) -> Result<Message, WireError> {
    validate(bytes)?;
    let message = rmp_serde::from_slice(&bytes[5..]).map_err(|_| Malformed)?;
    // Also rejects duplicate keys, lossy coercions and alternate struct forms.
    if encode(&message)? != bytes {
        return Err(Malformed);
    }
    Ok(message)
}
fn validate(bytes: &[u8]) -> Result<(), WireError> {
    if bytes.len() > MAX_FRAME {
        return Err(Limit);
    }
    if bytes.len() < 5 || &bytes[..4] != b"BCPL" {
        return Err(Malformed);
    }
    if bytes[4] != VERSION {
        return Err(WireError::Version);
    }
    let mut input = &bytes[5..];
    scan(&mut input, 0)?;
    if !input.is_empty() {
        return Err(Malformed);
    }
    Ok(())
}
fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], WireError> {
    let (part, rest) = input.split_at_checked(n).ok_or(Malformed)?;
    *input = rest;
    Ok(part)
}
fn length(input: &mut &[u8], width: usize) -> Result<usize, WireError> {
    Ok(take(input, width)?
        .iter()
        .fold(0usize, |n, &b| (n << 8) | b as usize))
}
// MessagePack lengths are untrusted. Check every child and every byte
// range before Serde can reserve based on a collection size hint.
fn scan(input: &mut &[u8], depth: usize) -> Result<(), WireError> {
    if depth > MAX_FRAME_DEPTH {
        return Err(Limit);
    }
    let tag = take(input, 1)?[0];
    let mut children = 0;
    let bytes = match tag {
        0x00..=0x7f | 0xe0..=0xff | 0xc0 | 0xc2 | 0xc3 => 0,
        0x80..=0x8f => {
            children = usize::from(tag & 15) * 2;
            0
        }
        0x90..=0x9f => {
            children = usize::from(tag & 15);
            0
        }
        0xa0..=0xbf => usize::from(tag & 31),
        0xc4 | 0xd9 => length(input, 1)?,
        0xc5 | 0xda => length(input, 2)?,
        0xc6 | 0xdb => length(input, 4)?,
        0xcc | 0xd0 => 1,
        0xcd | 0xd1 => 2,
        0xce | 0xd2 => 4,
        0xcf | 0xd3 => 8,
        0xdc..=0xdf => {
            let count = length(input, if tag & 1 == 0 { 2 } else { 4 })?;
            children = if tag >= 0xde {
                count.checked_mul(2).ok_or(Limit)?
            } else {
                count
            };
            0
        }
        _ => return Err(Malformed),
    };
    take(input, bytes)?;
    // Every child needs one byte, so the frame size also limits the object count.
    if children > input.len() {
        return Err(Malformed);
    }
    for _ in 0..children {
        scan(input, depth + 1)?
    }
    Ok(())
}
