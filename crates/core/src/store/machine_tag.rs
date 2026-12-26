//! Labels a machine, from any machine that has the data repo.

use jiff::ToSpan;

use super::encryption::encryption_passphrase;
use super::machine_files::{machine_file_path, write_machine_file};
use super::validate::{ValidationOptions, check_raw_machine_file};
use crate::Core;
use crate::config::resolve_machine_id;
use crate::data::local_data::canonical_days;
use crate::data::types::{CURRENT_SCHEMA_VERSION, MachineFile, MachineTag};
use crate::error::{Error, Result};
use crate::fs::is_missing_path;
use crate::git::{Git, RepoGuard, commit_and_push, pull, push_pending_commits};
use crate::sync::refusal_message;

pub const MAX_TAG_CHARS: usize = 24;

/// Why another machine's file older than version 3 is left alone: rewriting it would end that machine's syncs.
pub const UPDATE_IT_FIRST: &str = "Update aitrack on this machine first";

/// One line of at most [`MAX_TAG_CHARS`], or `None` when nothing is left.
#[must_use]
pub fn tidy_tag(name: &str) -> Option<String> {
    let words: Vec<&str> =
        name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    let tidy: String = words.join(" ").chars().take(MAX_TAG_CHARS).collect();
    let tidy = tidy.trim_end();
    (!tidy.is_empty()).then(|| tidy.to_owned())
}

/// Pulls, then names `machine_id` in its own file, or clears its name, and pushes that. Encrypted stays encrypted.
///
/// # Errors
///
/// When the machine has not synced, its file cannot be read or is too old to hold a tag, or git fails.
/// After a failed push the tag is committed here and goes out with the next sync.
pub fn set_machine_tag(
    core: &Core,
    guard: &RepoGuard<'_>,
    git: &Git,
    machine_id: &str,
    name: Option<&str>,
) -> Result<()> {
    pull(core, guard, git)?;
    let path = machine_file_path(&core.paths.data, machine_id)?;
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) if is_missing_path(&error) => return Err(Error::new("Sync this machine first")),
        Err(error) => return Err(error.into()),
    };
    let options = ValidationOptions { allow_inconsistent_cost_totals: true };
    let check = check_raw_machine_file(&raw, &path.to_string_lossy(), encryption_passphrase(&core.env), options);
    let Some(machine) = check.machine else {
        return Err(Error::new(refusal_message(machine_id, check.failure)));
    };
    let own = resolve_machine_id(core.try_load_config().as_ref()).is_ok_and(|own| own == machine_id);
    if machine.schema_version < CURRENT_SCHEMA_VERSION && !own {
        return Err(Error::new(UPDATE_IT_FIRST));
    }
    let name = name.and_then(tidy_tag);
    let held = machine.machine_tag.as_ref();
    if held.and_then(|tag| tag.name.as_ref()) == name.as_ref() {
        push_pending_commits(core, guard, git)?; // An earlier try can have failed to push this very tag.
        return Ok(());
    }
    // Later than the one it replaces, even when that machine's clock runs ahead.
    let after = held.and_then(|tag| tag.updated_at.checked_add(1.millisecond()).ok());
    let updated_at = after.map_or_else(|| core.clock.now(), |after| after.max(core.clock.now()));
    let tagged = MachineFile {
        schema_version: CURRENT_SCHEMA_VERSION,
        machine_tag: Some(MachineTag { name, updated_at }),
        days: if machine.schema_version < CURRENT_SCHEMA_VERSION {
            canonical_days(&machine.days)
        } else {
            machine.days
        },
        ..machine
    };
    let written = write_machine_file(core, &path, &tagged, check.encrypted, options).map_err(Error::from);
    let pushed = written.and_then(|()| Ok(commit_and_push(core, guard, git, machine_id)?));
    if pushed.is_err()
        && let Some(file) = path.file_name()
    {
        git.drop_uncommitted(&format!("data/{}", file.to_string_lossy()));
    }
    pushed.map(|_| ())
}
