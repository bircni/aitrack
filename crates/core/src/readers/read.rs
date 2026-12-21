//! A provider's days from its log roots: listing, the parse cache, scanning, pricing and merging.

use std::io;
use std::path::PathBuf;

use super::cache::{CacheContext, FileStamp, MergedSnapshot, ParseCache, Source};
use super::claude_scan::scan_claude_file;
use super::codex_scan::scan_codex_file;
use super::jsonl::CHUNK_BYTES;
use super::paths::{claude_home_dirs, codex_home_dirs, list_unique_source_files, resolve_source_roots};
use super::pool::map_all;
use super::project::ProjectResolver;
use super::provider::{
    CachedParse, Pricing, finish_claude_scan, finish_codex_scan, merge_claude_parsed, merge_codex_parsed,
};
use crate::Core;
use crate::data::project::normalize_remote_url;
use crate::data::types::DayMap;

pub fn claude_roots(core: &Core) -> Vec<PathBuf> {
    let config = core.try_load_config();
    let defaults: Vec<PathBuf> =
        claude_home_dirs(&core.env, false).into_iter().map(|dir| dir.join("projects")).collect();
    resolve_source_roots(
        core.env.var("AITRACK_CLAUDE_PROJECTS_DIRS"),
        config.as_ref().and_then(|c| c.claude_projects_dir.as_deref()),
        &defaults,
    )
}

pub fn codex_roots(core: &Core) -> Vec<PathBuf> {
    let config = core.try_load_config();
    let defaults: Vec<PathBuf> =
        codex_home_dirs(&core.env, false).into_iter().map(|dir| dir.join("sessions")).collect();
    resolve_source_roots(
        core.env.var("AITRACK_CODEX_SESSION_DIRS"),
        config.as_ref().and_then(|c| c.codex_sessions_dir.as_deref()),
        &defaults,
    )
}

/// Caches live in `~/.config/aitrack/cache` unless `AITRACK_NO_CACHE` is set.
pub fn cache_context(core: &Core, pricing: &dyn Pricing) -> CacheContext {
    CacheContext {
        dir: core.env.var("AITRACK_NO_CACHE").is_none().then(|| core.paths.cache.clone()),
        version: crate::VERSION.to_owned(),
        pricing_fingerprint: pricing.fingerprint(),
        timezone: core.clock.zone_name().to_owned(),
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Claude,
    Codex,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

/// # Errors
///
/// When the logs cannot be read.
pub fn read_claude_days(core: &Core, pricing: &dyn Pricing, resolver: &dyn ProjectResolver) -> io::Result<DayMap> {
    read_days(core, Kind::Claude, &claude_roots(core), pricing, resolver)
}

/// # Errors
///
/// When the logs cannot be read.
pub fn read_codex_days(core: &Core, pricing: &dyn Pricing, resolver: &dyn ProjectResolver) -> io::Result<DayMap> {
    read_days(core, Kind::Codex, &codex_roots(core), pricing, resolver)
}

fn read_days(
    core: &Core,
    kind: Kind,
    roots: &[PathBuf],
    pricing: &dyn Pricing,
    resolver: &dyn ProjectResolver,
) -> io::Result<DayMap> {
    let context = cache_context(core, pricing);
    // Stamped before any scan, so a write during one reads as a change next run.
    let files = list_unique_source_files(roots)?;
    let stamps: Vec<Option<FileStamp>> = files.iter().map(|f| FileStamp::of(f)).collect();
    let snapshot = MergedSnapshot::open(&context, kind.name(), &files, &stamps);
    if let Some(days) = snapshot.read() {
        return Ok(days);
    }
    let mut cache = ParseCache::open(&context, kind.name());
    let mut parsed: Vec<Option<CachedParse>> = files.iter().zip(&stamps).map(|(f, s)| cache.take(f, *s)).collect();
    let missed: Vec<&PathBuf> = files.iter().zip(&parsed).filter(|(_, p)| p.is_none()).map(|(f, _)| f).collect();
    let was_cached: Vec<bool> = parsed.iter().map(Option::is_some).collect();
    let missed_bytes =
        stamps.iter().zip(&was_cached).filter(|(_, c)| !**c).filter_map(|(s, _)| *s).map(|s| s.size).sum();
    let clock = &core.clock;
    let is_caching = cache.is_enabled();
    let scans: Vec<io::Result<CachedParse>> = match kind {
        Kind::Claude => {
            let scanned = map_all(missed, missed_bytes, |f| scan_claude_file(f, clock, CHUNK_BYTES));
            let cwds = scanned.iter().flatten().flatten().filter_map(|m| m.cwd.as_deref());
            resolver.prefetch(&unique(cwds));
            map_all(scanned, missed_bytes, |scan| {
                let parse = finish_claude_scan(scan?, pricing, resolver);
                Ok(if is_caching { parse.encoded() } else { parse })
            })
        }
        Kind::Codex => {
            let scanned = map_all(missed, missed_bytes, |f| scan_codex_file(f, clock, CHUNK_BYTES));
            let unknown = scanned
                .iter()
                .flatten()
                .filter(|s| s.repository_url.as_deref().and_then(normalize_remote_url).is_none());
            resolver.prefetch(&unique(unknown.filter_map(|s| s.cwd.as_deref())));
            map_all(scanned, missed_bytes, |scan| Ok(finish_codex_scan(&scan?, pricing, resolver)))
        }
    };
    for (slot, parse) in parsed.iter_mut().filter(|slot| slot.is_none()).zip(scans) {
        *slot = Some(parse?);
    }
    let parsed: Vec<CachedParse> = parsed.into_iter().flatten().collect();
    let sources: Vec<Source<'_>> = files
        .iter()
        .zip(stamps)
        .zip(parsed.iter().zip(was_cached))
        .map(|((path, stamp), (parse, was_cached))| Source { path, stamp, parse, was_cached })
        .collect();
    cache.save(&sources);
    let days = match kind {
        Kind::Claude => merge_claude_parsed(&parsed),
        Kind::Codex => merge_codex_parsed(&parsed),
    };
    snapshot.write(&days);
    Ok(days)
}

fn unique<'a>(cwds: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = std::collections::HashSet::new();
    cwds.filter(|cwd| seen.insert(*cwd)).collect()
}
