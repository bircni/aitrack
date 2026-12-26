//! Per-file parse cache and per-provider merged snapshot, so an unchanged corpus costs a stat per file.
//!
//! Files are keyed by format, version and pricing, so another version's caches sit beside these
//! untouched and each side keeps the newest file of the other.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::provider::{CachedMessage, CachedParse, Messages};
use crate::data::day_map::Attribution;
use crate::data::types::{DayEntry, DayMap, TokenCounts};
use crate::day::Day;
use crate::fs::{write_atomic_with, write_file_atomic};
use crate::hex;

/// Bump when the cached shape or baked-in cost changes; old caches are rebuilt, not migrated.
const CACHE_FORMAT: u32 = 10;
/// A transcript written this recently is likely to be appended to again.
const ACTIVE_FILE: Duration = Duration::from_mins(10);

/// What a cached entry is valid for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileStamp {
    pub mtime_ns: u64,
    pub size: u64,
}

impl FileStamp {
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self { mtime_ns: u64::try_from(mtime.as_nanos()).ok()?, size: meta.len() })
    }

    fn modified(self) -> SystemTime {
        UNIX_EPOCH + Duration::from_nanos(self.mtime_ns)
    }
}

/// Where caches live and what keys them; `None` dir disables caching (`AITRACK_NO_CACHE`).
#[derive(Clone, Debug)]
pub struct CacheContext {
    pub dir: Option<PathBuf>,
    pub version: String,
    pub pricing_fingerprint: String,
    pub timezone: String,
}

impl CacheContext {
    fn file_name(&self, name: &str) -> String {
        let key = Sha256::digest(format!("{CACHE_FORMAT}\0{}\0{}", self.version, self.pricing_fingerprint));
        format!("{name}-{}.json", &hex(&key)[..12])
    }
}

/// A cache file is every entry's encoded messages, a line each, then this index and its length. Only a file sharing
/// keys with an earlier one needs its messages, so a run reads the index and few of the lines.
#[derive(Serialize, Deserialize)]
struct CacheIndex<'a> {
    timezone: Cow<'a, str>,
    entries: Vec<CacheEntry>,
}

/// The index length, zero-padded so the trailer has a fixed size.
const TRAILER_BYTES: usize = 20;

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    file: String,
    stamp: FileStamp,
    days: Vec<(Day, DayEntry)>,
    keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    messages: Option<Span>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Span {
    offset: u64,
    bytes: usize,
}

/// One entry's encoded messages, still in the cache file.
#[derive(Clone, Debug)]
pub struct StoredMessages {
    file: Arc<File>,
    span: Span,
}

impl StoredMessages {
    fn read(&self) -> io::Result<Vec<u8>> {
        let mut file = self.file.as_ref();
        file.seek(SeekFrom::Start(self.span.offset))?;
        let mut encoded = vec![0; self.span.bytes];
        file.read_exact(&mut encoded)?;
        Ok(encoded)
    }

    /// `None` when they cannot be read, so the file's days count as a whole.
    pub(super) fn decode(&self, keys: &[String]) -> Option<Vec<CachedMessage>> {
        decode_messages(&self.read().ok()?, keys)
    }
}

/// Messages over a string table; `key` indexes the entry's keys, or the table as `-(i + 1)`.
#[derive(Serialize, Deserialize)]
struct EncodedMessages {
    strings: Vec<String>,
    rows: Vec<EncodedMessage>,
}

#[derive(Serialize, Deserialize)]
struct EncodedMessage {
    key: Option<i64>,
    date: u32,
    model: u32,
    project: u32,
    cwd: Option<u32>,
    counts: TokenCounts,
}

/// `None` when the messages cannot be encoded; the file is then left uncached and parsed again next run.
pub(super) fn encode_messages(messages: &[CachedMessage], keys: &[String]) -> Option<Vec<u8>> {
    let mut strings: Vec<String> = Vec::new();
    let mut indexes: HashMap<String, u32> = HashMap::new();
    let mut intern = |value: &str| -> Option<u32> {
        if let Some(&index) = indexes.get(value) {
            return Some(index);
        }
        let index = u32::try_from(strings.len()).ok()?;
        strings.push(value.to_owned());
        indexes.insert(value.to_owned(), index);
        Some(index)
    };
    let key_indexes: HashMap<&str, i64> = (0..).zip(keys).map(|(i, k)| (k.as_str(), i)).collect();
    let rows = messages
        .iter()
        .map(|m| {
            let key = match m.key.as_deref() {
                Some(key) => Some(match key_indexes.get(key) {
                    Some(&index) => index,
                    None => -i64::from(intern(key)?) - 1,
                }),
                None => None,
            };
            Some(EncodedMessage {
                key,
                date: intern(&m.date.to_string())?,
                model: intern(&m.model)?,
                project: intern(&m.attribution.project)?,
                cwd: match m.attribution.cwd.as_deref() {
                    Some(cwd) => Some(intern(cwd)?),
                    None => None,
                },
                counts: m.counts.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_vec(&EncodedMessages { strings, rows }).ok()
}

pub(super) fn decode_messages(encoded: &[u8], keys: &[String]) -> Option<Vec<CachedMessage>> {
    let encoded: EncodedMessages = serde_json::from_slice(encoded).ok()?;
    let text = |i: u32| encoded.strings.get(i as usize).cloned();
    let dates: Vec<Option<Day>> = encoded.strings.iter().map(|s| Day::parse(s)).collect(); // A few per file.
    encoded
        .rows
        .iter()
        .map(|row| {
            let key = match row.key {
                None => None,
                Some(i) if i >= 0 => Some(keys.get(usize::try_from(i).ok()?)?.clone()),
                Some(i) => Some(text(u32::try_from(-i - 1).ok()?)?),
            };
            Some(CachedMessage {
                key,
                date: (*dates.get(row.date as usize)?)?,
                model: text(row.model)?,
                counts: row.counts.clone(),
                attribution: Attribution {
                    project: text(row.project)?,
                    cwd: match row.cwd {
                        Some(i) => Some(text(i)?),
                        None => None,
                    },
                },
            })
        })
        .collect()
}

/// One provider's per-file cache for one run.
pub struct ParseCache {
    path: Option<PathBuf>,
    name: String,
    timezone: String,
    file: Option<Arc<File>>,
    previous: HashMap<String, CacheEntry>,
}

/// A source file as this run saw it.
pub struct Source<'a> {
    pub path: &'a Path,
    pub stamp: Option<FileStamp>,
    pub parse: &'a CachedParse,
    pub was_cached: bool,
}

impl ParseCache {
    #[must_use]
    pub fn open(context: &CacheContext, name: &str) -> Self {
        let path = context.dir.as_ref().map(|dir| dir.join(context.file_name(name)));
        // An unreadable cache only costs a full parse.
        let (file, previous) = path.as_deref().and_then(|p| read_index(p, &context.timezone).ok()).unzip();
        Self {
            path,
            name: name.to_owned(),
            timezone: context.timezone.clone(),
            file,
            previous: previous.unwrap_or_default(),
        }
    }

    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.path.is_some()
    }

    /// The cached parse for `file`, or `None` when absent or stale. Moved out, so each file can be asked for once.
    pub fn take(&mut self, file: &Path, stamp: Option<FileStamp>) -> Option<CachedParse> {
        let key = file.to_string_lossy();
        if self.previous.get(key.as_ref())?.stamp != stamp? {
            return None;
        }
        let entry = self.previous.remove(key.as_ref())?;
        let stored = |span| Some(Messages::Stored(StoredMessages { file: self.file.clone()?, span }));
        Some(CachedParse {
            days: entry.days.into_iter().collect(),
            keys: entry.keys,
            messages: entry.messages.and_then(stored),
        })
    }

    /// Persist. Entries of files that are gone are dropped, so deleted logs age out.
    pub fn save(self, sources: &[Source<'_>]) {
        let Some(path) = &self.path else { return };
        let changed: Vec<FileStamp> = sources.iter().filter(|s| !s.was_cached).filter_map(|s| s.stamp).collect();
        // What was cached and is still valid was taken, so what is left changed or is gone.
        let current: HashSet<_> = sources.iter().map(|s| s.path.to_string_lossy()).collect();
        let evicted = self.previous.keys().any(|file| !current.contains(file.as_str()));
        if changed.is_empty() && !evicted {
            return;
        }
        if !evicted && self.file.is_some() && is_cheaper_to_rescan(&changed, FileStamp::of(path)) {
            return;
        }
        if write_atomic_with(path, None, |file| write_cache(file, &self.timezone, sources)).is_ok() {
            prune_siblings(path, &self.name);
        }
    }
}

fn write_cache(file: &mut File, timezone: &str, sources: &[Source<'_>]) -> io::Result<()> {
    let mut out = BufWriter::new(file);
    let mut offset = 0;
    let mut entries = Vec::with_capacity(sources.len());
    for source in sources {
        let Some(stamp) = source.stamp else { continue };
        let CachedParse { days, keys, messages } = source.parse;
        let encoded = match messages {
            Some(Messages::Decoded(_)) => continue, // Too large to encode.
            Some(Messages::Encoded(encoded)) => Some(Cow::Borrowed(encoded.as_slice())),
            Some(Messages::Stored(stored)) => Some(Cow::Owned(stored.read()?)),
            None => None,
        };
        let messages = encoded.as_ref().map(|encoded| Span { offset, bytes: encoded.len() });
        if let Some(encoded) = encoded {
            out.write_all(&encoded)?;
            out.write_all(b"\n")?;
            offset += encoded.len() as u64 + 1;
        }
        let days = days.iter().map(|(d, e)| (*d, e.clone())).collect();
        entries.push(CacheEntry {
            file: source.path.to_string_lossy().into_owned(),
            stamp,
            days,
            keys: keys.clone(),
            messages,
        });
    }
    let index = serde_json::to_vec(&CacheIndex { timezone: timezone.into(), entries })?;
    out.write_all(&index)?;
    write!(out, "{:0TRAILER_BYTES$}", index.len())?;
    out.flush()
}

fn read_index(path: &Path, timezone: &str) -> io::Result<(Arc<File>, HashMap<String, CacheEntry>)> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut file = File::open(path)?;
    let mut trailer = [0; TRAILER_BYTES];
    let end = file.metadata()?.len().checked_sub(TRAILER_BYTES as u64).ok_or_else(invalid)?;
    file.seek(SeekFrom::Start(end))?;
    file.read_exact(&mut trailer)?;
    let bytes: u64 = std::str::from_utf8(&trailer).ok().and_then(|t| t.parse().ok()).ok_or_else(invalid)?;
    file.seek(SeekFrom::Start(end.checked_sub(bytes).ok_or_else(invalid)?))?;
    let mut text = vec![0; usize::try_from(bytes).map_err(|_| invalid())?];
    file.read_exact(&mut text)?;
    let index: CacheIndex<'_> = serde_json::from_slice(&text)?;
    if index.timezone != timezone {
        return Err(invalid());
    }
    Ok((Arc::new(file), index.entries.into_iter().map(|entry| (entry.file.clone(), entry)).collect()))
}

/// Only live transcripts changed, and rescanning them next run costs less than rewriting all of history.
fn is_cheaper_to_rescan(recorded: &[FileStamp], cache_file: Option<FileStamp>) -> bool {
    let Some(cache_file) = cache_file else { return false };
    let active_since = SystemTime::now() - ACTIVE_FILE;
    let mut bytes = 0;
    for stamp in recorded {
        if stamp.modified() < active_since {
            return false;
        }
        bytes += stamp.size;
    }
    bytes < cache_file.size
}

/// Keeps the newest other keyed file, which another live writer (CLI, app, or another version) refreshes on each save.
fn prune_siblings(current: &Path, name: &str) {
    let Some(dir) = current.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let current_name = current.file_name().map(|n| n.to_string_lossy().into_owned());
    let mut others: Vec<(PathBuf, SystemTime)> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let file = entry.file_name().to_string_lossy().into_owned();
            Some(&file) != current_name.as_ref() && is_keyed_sibling(&file, name)
        })
        .map(|entry| (entry.path(), entry.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH)))
        .collect();
    others.sort_by_key(|other| std::cmp::Reverse(other.1));
    for (path, _) in others.iter().skip(1) {
        let _ = std::fs::remove_file(path);
    }
}

/// `^<name>-[0-9a-f]+\.json$`.
fn is_keyed_sibling(file: &str, name: &str) -> bool {
    file.strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|key| !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// One provider's merged result for an exact list of source files.
pub struct MergedSnapshot {
    path: Option<PathBuf>,
    name: String,
    sources: String,
}

#[derive(Serialize, Deserialize)]
struct SnapshotFile {
    sources: String,
    days: Vec<(Day, DayEntry)>,
}

impl MergedSnapshot {
    #[must_use]
    pub fn open(context: &CacheContext, name: &str, files: &[PathBuf], stamps: &[Option<FileStamp>]) -> Self {
        let name = format!("{name}-merged");
        let mut hash = Sha256::new();
        hash.update(context.timezone.as_bytes());
        for (file, stamp) in files.iter().zip(stamps) {
            let (mtime, size) = stamp.map_or_else(
                || ("none".to_owned(), "none".to_owned()),
                |s| (s.mtime_ns.to_string(), s.size.to_string()),
            );
            hash.update(format!("\0{}\0{mtime}\0{size}", file.to_string_lossy()).as_bytes());
        }
        let path =
            (!files.is_empty()).then(|| context.dir.as_ref().map(|dir| dir.join(context.file_name(&name)))).flatten();
        Self { path, name, sources: hex(&hash.finalize()) }
    }

    #[must_use]
    pub fn read(&self) -> Option<DayMap> {
        let text = std::fs::read_to_string(self.path.as_ref()?).ok()?;
        let file: SnapshotFile = serde_json::from_str(&text).ok()?;
        (file.sources == self.sources).then(|| file.days.into_iter().collect())
    }

    pub fn write(&self, days: &DayMap) {
        let Some(path) = &self.path else { return };
        let file =
            SnapshotFile { sources: self.sources.clone(), days: days.iter().map(|(d, e)| (*d, e.clone())).collect() };
        if let Ok(json) = serde_json::to_string(&file)
            && write_file_atomic(path, &json, None).is_ok()
        {
            prune_siblings(path, &self.name);
        }
    }
}
