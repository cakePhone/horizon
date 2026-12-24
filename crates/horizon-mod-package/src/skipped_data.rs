//! The mods' data files the game left out because they are broken: the log names each, and the Mods
//! page shows a mod's own.
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
};

/// The reasons, by mod id and file.
static SKIPPED: Mutex<BTreeMap<String, BTreeMap<String, String>>> = Mutex::new(BTreeMap::new());

fn skipped() -> MutexGuard<'static, BTreeMap<String, BTreeMap<String, String>>> {
    SKIPPED.lock().unwrap_or_else(|error| error.into_inner())
}

/// Logs that `file` of the mod `owner` is left out because of `reason`, and keeps it for [`of`].
/// The files of a tag that several mods share have all of them as `owner`, separated by `, `.
pub fn report(owner: &str, file: &str, reason: &str) {
    // A mistake at a file's top level has an empty place before it.
    let reason = reason.trim_start_matches(": ");
    log::error!("mod {owner}: invalid data file {file} skipped: {reason}");
    let mut skipped = skipped();
    for owner in owner.split(", ") {
        let files = skipped.entry(owner.to_owned()).or_default();
        files.insert(file.to_owned(), reason.to_owned());
    }
}

/// The files of the mod `id` that were left out, each with the reason.
pub fn of(id: &str) -> Vec<(String, String)> {
    let files = skipped().get(id).cloned().unwrap_or_default();
    files.into_iter().collect()
}

/// Forgets them all: the mods' files are about to be read again.
pub fn clear() {
    skipped().clear();
}
