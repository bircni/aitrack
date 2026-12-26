use super::encryption::encryption_passphrase;
use super::machine_files::serialize_machine_file;
use super::validate::{ValidationOptions, check_raw_machine_file};
use crate::Core;
use crate::data::local_data::merge_persisted_days;
use crate::data::types::{MachineFile, MachineTag};

/// Both sides of a conflicted machine file as one, or `None` when either cannot be read. Machine files
/// are per-day ratchets, so every day from both is kept; encrypted if either side was, so a merge never
/// exposes a file. The newest tag wins; the rest of the header is the later sync's, since a machine that only
/// tagged this file replays an older copy of it.
pub fn merge_conflicted_machine_file(core: &Core, path: &str, remote_raw: &str, local_raw: &str) -> Option<String> {
    let options = ValidationOptions { allow_inconsistent_cost_totals: true };
    let passphrase = encryption_passphrase(&core.env);
    let remote = check_raw_machine_file(remote_raw, path, passphrase, options);
    let local = check_raw_machine_file(local_raw, path, passphrase, options);
    let (Some(remote_machine), Some(local_machine)) = (&remote.machine, &local.machine) else { return None };
    // Both are ISO 8601 in UTC, so they sort by time.
    let latest = if remote_machine.last_updated > local_machine.last_updated { remote_machine } else { local_machine };
    let merged = MachineFile {
        schema_version: remote_machine.schema_version.max(local_machine.schema_version),
        machine_tag: MachineTag::newest(remote_machine.machine_tag.clone(), local_machine.machine_tag.clone()),
        days: merge_persisted_days(Some(&remote_machine.days), &local_machine.days),
        ..latest.clone()
    };
    let encrypt = remote.encrypted || local.encrypted;
    if encrypt && passphrase.is_none() {
        return None;
    }
    serialize_machine_file(&merged, if encrypt { passphrase } else { None }).ok()
}
