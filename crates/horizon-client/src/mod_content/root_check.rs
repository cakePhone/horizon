//! A content root counts as built only once everything in it reached the disk (#27703).
//!
//! The build syncs each file it wrote and only then publishes the stamp, by rename, with those
//! files and their lengths. A crash or a power cut can otherwise leave a finished-looking root
//! holding a file cut short or full of zeros, which every later start would reuse. A start checks
//! the list by size and by the ends of each file: no table is read whole, and nothing is hashed.
use super::*;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU32, Ordering};

/// Starts the stamp's last line, with the number of files listed: a list cut short lacks it.
const END: &str = "end ";

/// Marks `root`, just built for `stamp`, as finished.
pub(super) fn publish(root: &Path, stamp: &str) -> Result<()> {
    let mut names: BTreeSet<String> =
        serde_json::from_slice(&fs::read(root.join(GENERATED_FILES))?)?;
    names.insert(GENERATED_FILES.into());
    names.insert(horizon_mod_package::enabled::MARKER.into());
    let mut text = format!("{stamp}\n");
    for name in &names {
        // Windows flushes only through a handle that may write.
        let file = fs::OpenOptions::new().write(true).open(root.join(name))?;
        file.sync_all()?;
        text.push_str(&format!("{} {name}\n", file.metadata()?.len()));
    }
    text.push_str(&format!("{END}{}\n", names.len()));
    // A new name, never opened if it exists: the root holds links into the prepared game data,
    // and writing through one would truncate the original.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let temporary = root.join(format!(
        "{STAMP}.{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, root.join(STAMP))?;
    Ok(())
}

/// Whether `root` is finished for `stamp`: `Ok(false)` when it was never finished, `Err` with
/// what is wrong when it was and is damaged now.
pub(super) fn check(root: &Path, stamp: &str) -> std::result::Result<bool, String> {
    let text = match fs::read(root.join(STAMP)) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{STAMP}: {e}")),
    };
    let mut lines = text.lines();
    if lines.next() != Some(stamp) {
        return Err(format!("{STAMP} does not match"));
    }
    let mut files: Vec<&str> = lines.collect();
    let count = files
        .pop()
        .and_then(|last| last.strip_prefix(END)?.parse::<usize>().ok());
    if !text.ends_with('\n') || count != Some(files.len()) {
        return Err(format!("{STAMP} is cut short"));
    }
    for line in files {
        let Some((len, name)) = line
            .split_once(' ')
            .and_then(|(len, name)| Some((len.parse::<u64>().ok()?, name)))
        else {
            return Err(format!("{STAMP} is not a file list"));
        };
        check_file(&root.join(name), len).map_err(|why| format!("{name}: {why}"))?;
    }
    // The load reads this list first, so damage anywhere in it has to show here.
    fs::read(root.join(GENERATED_FILES))
        .map_err(|e| e.to_string())
        .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).map_err(|e| e.to_string()))
        .map_err(|why| format!("{GENERATED_FILES}: {why}"))?;
    Ok(true)
}

fn check_file(path: &Path, len: u64) -> std::result::Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let mut file = fs::File::open(path).map_err(text)?;
    let found = file.metadata().map_err(text)?.len();
    if found != len {
        return Err(format!("{found} bytes, not {len}"));
    }
    if len == 0 {
        return Ok(());
    }
    // No table starts with a zero byte, and no JSON ends with one: what a file the disk
    // only got part of reads as.
    let mut byte = [0];
    file.read_exact(&mut byte).map_err(text)?;
    if byte != [0] && path.extension().is_some_and(|e| e == "json") {
        file.seek(SeekFrom::End(-1)).map_err(text)?;
        file.read_exact(&mut byte).map_err(text)?;
    }
    if byte == [0] {
        return Err("holds zeros".into());
    }
    Ok(())
}

/// Held while one game builds under `cache`: another started at the same time waits, then
/// reuses the root. `None` where the drive can't lock the file: see [`build_apart`].
pub(super) fn build_lock(cache: &Path) -> Option<fs::File> {
    let lock = || -> std::io::Result<fs::File> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(cache.join("mod-content.lock"))?;
        file.lock()?;
        Ok(file)
    };
    lock()
        .inspect_err(|e| {
            static LOGGED: std::sync::Once = std::sync::Once::new();
            LOGGED.call_once(|| {
                log::warn!("Horizon: mod content is built without a lock: {e}");
            });
        })
        .ok()
}

/// Follows a root's name in a folder built without the lock: `<root>-own-<process>-<random>`.
pub(super) const OWN: &str = "-own-";

/// The build without the lock, where another game may be building too: in a folder of this
/// process's own, renamed to `out` once finished. Nothing of another builder's is deleted, and
/// the caller prunes nothing. `usable` says whether `out` can be loaded. Returns the root to load.
pub(super) fn build_apart(
    out: &Path,
    build: impl FnOnce(&Path) -> Result<()>,
    usable: impl Fn() -> bool,
) -> Result<PathBuf> {
    let random =
        std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), 0u8);
    let named = |path: &Path, suffix: String| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let own = named(out, format!("{OWN}{}-{random:016x}", std::process::id()));
    if let Err(error) = build(&own) {
        let _ = fs::remove_dir_all(&own);
        return Err(error);
    }
    let mut renamed = fs::rename(&own, out);
    if renamed.is_err() && !usable() {
        // What holds the name can't be loaded. Moved aside, not deleted: a later prune takes it.
        let _ = fs::rename(out, named(&own, "-old".into()));
        renamed = fs::rename(&own, out);
    }
    match renamed {
        Ok(()) => Ok(out.to_owned()),
        // Another builder's finished root got there first.
        Err(_) if usable() => {
            let _ = fs::remove_dir_all(&own);
            Ok(out.to_owned())
        }
        Err(e) => {
            log::warn!("Horizon: mod content stays in {}: {e}", own.display());
            Ok(own)
        }
    }
}

/// For damage only a parser sees, which the start's check lets through: when a load of the
/// content root `root` failed with an `error` naming one of its files, the root's stamp is
/// removed, so the next start builds it again. Returns the message to end with.
pub fn discard_if_named(root: &Path, error: &str) -> Option<String> {
    let built = root
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "mod-content");
    if !built || !error.contains(&*root.to_string_lossy()) {
        return None;
    }
    if let Err(e) = fs::remove_file(root.join(STAMP))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("Horizon: the mod content cache stays: {e}");
        return None;
    }
    log::warn!(
        "Horizon: threw the mod content cache {} away: {error}",
        root.display()
    );
    let english = crate::lang::Language::load(&[], crate::lang::DEFAULT);
    let advice = english.get("horizon.mods.cache_discarded").unwrap();
    Some(format!("{advice}\n{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "gameplay-facts.json";

    /// A root holding one table, published for the stamp `s`.
    fn published(dir: &Path) -> PathBuf {
        let root = dir.join("mod-content").join("0123456789abcdef");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(TABLE), br#"{"states":[1,2,3]}"#).unwrap();
        fs::write(root.join(GENERATED_FILES), format!(r#"["{TABLE}"]"#)).unwrap();
        fs::write(root.join(horizon_mod_package::enabled::MARKER), b"{}").unwrap();
        publish(&root, "s").unwrap();
        root
    }

    #[test]
    fn a_damaged_table_leaves_the_root_unfinished() {
        let scratch = tempfile::tempdir().unwrap();
        let root = published(scratch.path());
        assert_eq!(check(&root, "s"), Ok(true));
        let table = root.join(TABLE);
        for damaged in [
            &br#"{"states":[1,"#[..],
            // The length on disk, the data not.
            &[0; 18],
            b"{\"states\":\0\0\0\0\0\0\0\0",
        ] {
            fs::write(&table, damaged).unwrap();
            let why = check(&root, "s").unwrap_err();
            assert!(why.starts_with(TABLE), "{why}");
        }
        fs::remove_file(&table).unwrap();
        assert!(check(&root, "s").unwrap_err().starts_with(TABLE));
    }

    #[test]
    fn a_stamp_cut_short_or_a_broken_file_list_leaves_the_root_unfinished() {
        let scratch = tempfile::tempdir().unwrap();
        let root = published(scratch.path());
        let stamp = fs::read_to_string(root.join(STAMP)).unwrap();
        // Cut after a whole entry.
        let (entries, _) = stamp.trim_end().rsplit_once('\n').unwrap();
        let (fewer, _) = entries.rsplit_once('\n').unwrap();
        for cut in [format!("{entries}\n"), format!("{fewer}\n")] {
            fs::write(root.join(STAMP), cut).unwrap();
            assert!(check(&root, "s").unwrap_err().starts_with(STAMP));
        }
        fs::write(root.join(STAMP), stamp).unwrap();
        // The same length and ends, broken in the middle.
        let list = format!(r#"[#{TABLE}"]"#);
        fs::write(root.join(GENERATED_FILES), list).unwrap();
        assert!(check(&root, "s").unwrap_err().starts_with(GENERATED_FILES));
    }

    #[test]
    fn a_load_error_naming_a_cached_table_throws_the_cache_away() {
        let scratch = tempfile::tempdir().unwrap();
        let root = published(scratch.path());
        assert_eq!(discard_if_named(&root, "no registries"), None);
        assert_eq!(check(&root, "s"), Ok(true));
        let error = format!("{}: key must be a string", root.join(TABLE).display());
        let message = discard_if_named(&root, &error).unwrap();
        assert!(message.ends_with(&error), "{message}");
        assert_eq!(check(&root, "s"), Ok(false));
    }

    /// Code-only content: a root needs no prepared game data.
    fn code_only_root(base: &Path, cache: &Path) -> PathBuf {
        let inventory = horizon_mod_package::enabled::EnabledMods::new([(
            "code_only".into(),
            mod_api::Side::Both,
        )]);
        resource_root(base, Path::new(""), &[], cache, &inventory).unwrap()
    }

    fn base_and_cache(dir: &Path) -> (PathBuf, PathBuf) {
        let base = dir.join("base");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("horizon-resources.json"), "{}").unwrap();
        (base, dir.join("cache"))
    }

    #[test]
    fn a_start_rebuilds_a_damaged_root() {
        let scratch = tempfile::tempdir().unwrap();
        let (base, cache) = base_and_cache(scratch.path());
        let root = code_only_root(&base, &cache);
        // The same length: only reading the list shows it.
        fs::write(root.join(GENERATED_FILES), b"[x").unwrap();
        assert_eq!(code_only_root(&base, &cache), root);
        assert_eq!(fs::read(root.join(GENERATED_FILES)).unwrap(), b"[]");
    }

    #[test]
    fn without_the_lock_a_game_builds_apart_and_deletes_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let (base, cache) = base_and_cache(scratch.path());
        // A folder at the lock's name can't be opened as a lock file.
        fs::create_dir_all(cache.join("mod-content.lock")).unwrap();
        let roots = cache.join("mod-content");
        // Old enough for any prune to take.
        let old = |name: &str| {
            let dir = roots.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(STAMP), b"x").unwrap();
            let two_days = std::time::Duration::from_secs(2 * 86400);
            fs::File::options()
                .write(true)
                .open(dir.join(STAMP))
                .unwrap()
                .set_modified(std::time::SystemTime::now() - two_days)
                .unwrap();
            dir
        };
        let another_root = old("00000000000000aa");
        let another_builder = old("00000000000000bb-own-1-00000000000000ff");
        let root = code_only_root(&base, &cache);
        assert_eq!(code_only_root(&base, &cache), root);
        assert!(another_root.exists() && another_builder.exists());
        // Those two and this game's root: none of its own folders is left over.
        let folders = fs::read_dir(&roots).unwrap().flatten();
        assert_eq!(folders.filter(|entry| entry.path().is_dir()).count(), 3);
        // A later build that gets the lock clears the other builder's old folder.
        fs::remove_dir(cache.join("mod-content.lock")).unwrap();
        let inventory =
            horizon_mod_package::enabled::EnabledMods::new([("other".into(), mod_api::Side::Both)]);
        resource_root(&base, Path::new(""), &[], &cache, &inventory).unwrap();
        assert!(!another_builder.exists());
    }

    #[test]
    fn two_games_starting_at_once_both_get_a_finished_root() {
        let scratch = tempfile::tempdir().unwrap();
        let (base, cache) = base_and_cache(scratch.path());
        for _ in 0..20 {
            let _ = fs::remove_dir_all(&cache);
            let start = std::sync::Barrier::new(2);
            let game = || {
                start.wait();
                code_only_root(&base, &cache)
            };
            let (first, second) = std::thread::scope(|scope| {
                let other = scope.spawn(game);
                (game(), other.join().unwrap())
            });
            assert_eq!(first, second);
            assert_eq!(fs::read(first.join(GENERATED_FILES)).unwrap(), b"[]");
        }
    }
}
