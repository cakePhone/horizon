//! A shader pack on disk: a folder holding `horizon-shaders.toml`, or the
//! same files zipped as a `.hshader` (what the registry and the launcher
//! carry). Both read into one [`Pack`].
use crate::manifest::{MANIFEST, Manifest};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

/// A packaged pack's extension.
pub const EXTENSION: &str = "hshader";
/// Bytes per WGSL file, per other file, and in all.
pub const MAX_WGSL: u64 = 256 << 10;
const MAX_OTHER: u64 = 1 << 20;
pub const MAX_TOTAL: u64 = 8 << 20;
/// Bytes of the `[[resource]]` files (`.bin`) of a pack together, beside `MAX_TOTAL` for the
/// rest: room for the noise volumes, star catalogues and lookup tables a pack ships whole.
pub const MAX_DATA: u64 = 64 << 20;
/// Files in a `.hshader`.
const MAX_ENTRIES: usize = 512;
/// Subfolder nesting depth inside a pack folder (also stops symlink loops).
const MAX_DEPTH: usize = 16;
/// Files a pack may hold beside its manifest and WGSL.
const EXTRAS: [&str; 5] = [
    "README.md",
    "LICENSE",
    "LICENSE.md",
    "LICENSE.txt",
    "icon.png",
];

/// A pack read from a folder or a `.hshader`: its manifest and every file,
/// by path from the pack's root (`/`-separated).
#[derive(Debug)]
pub struct Pack {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// What a manifest says of its pack before anything checks it ([`Pack::declared`]).
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Declared {
    pub id: String,
    pub version: String,
    pub api: String,
}

/// A relative path made of plain parts: no root, `..`, `\`, empty or
/// hidden parts.
pub fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

/// Whether `path` is a pack of this format: a folder holding
/// `horizon-shaders.toml`, or a `.hshader` file.
pub fn is_pack(path: &Path) -> bool {
    path.join(MANIFEST).is_file()
        || (path.is_file() && path.extension().is_some_and(|e| e == EXTENSION))
}

/// Whether `name` is a `[[resource]]` file, counted against [`MAX_DATA`], not [`MAX_TOTAL`].
fn is_data(name: &str) -> bool {
    name.ends_with(".bin")
}

/// What a pack's files add up to so far: its data files and the rest, each against its cap.
#[derive(Default)]
struct Totals {
    data: u64,
    rest: u64,
}

impl Totals {
    /// The bytes `name` may still take: its own cap, or what is left of its total's.
    fn room(&self, name: &str) -> u64 {
        if is_data(name) {
            MAX_DATA - self.data
        } else {
            MAX_OTHER.max(MAX_WGSL).min(MAX_TOTAL - self.rest)
        }
    }

    /// Counts `size` bytes of `name`; why the pack is over a cap, if it is.
    fn add(&mut self, name: &str, size: u64) -> Result<(), String> {
        let (total, max, what) = if is_data(name) {
            (&mut self.data, MAX_DATA, "its .bin files are")
        } else {
            (&mut self.rest, MAX_TOTAL, "the pack is")
        };
        *total += size;
        if *total > max {
            return Err(format!("{what} over {} MiB", max >> 20));
        }
        Ok(())
    }
}

/// Every file of the `.hshader` at `path`, by its path in the package.
fn read_zip(path: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("{}: not a .{EXTENSION} (zip): {e}", path.display()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(format!("over {MAX_ENTRIES} files in the package"));
    }
    // The pack's total is counted while reading, not after (from_files): a zip's sizes are its
    // own claim, and 511 files of 1 MiB of zeros take 561 KiB zipped, so checking afterwards
    // let one upload hold 1 GiB of the registry's memory.
    let mut totals = Totals::default();
    let mut files = BTreeMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(|e| e.to_string())?.into_owned();
        let room = totals.room(&name);
        let mut bytes = Vec::new();
        (&mut entry)
            .take(room + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{name}: {e}"))?;
        let size = bytes.len() as u64;
        let per_file = MAX_OTHER.max(MAX_WGSL);
        if !is_data(&name) && size > per_file {
            return Err(format!("{name} is over {} KiB", per_file >> 10));
        }
        totals.add(&name, size)?;
        if files.insert(name.clone(), bytes).is_some() {
            return Err(format!("{name} is in the package twice"));
        }
    }
    Ok(files)
}

/// A manifest's text, held to the same size limit from a folder or a ZIP.
fn manifest_text(reader: impl Read) -> Result<String, String> {
    let mut text = String::new();
    reader
        .take(MAX_OTHER + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_OTHER {
        return Err("shader manifest is too large".into());
    }
    Ok(text)
}

/// The file a pack's manifest is read from: its own in a folder, the package itself else.
fn manifest_file(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join(MANIFEST)
    } else {
        path.to_path_buf()
    }
}

/// The text of the manifest of the pack at `path`, a folder or a `.hshader`.
fn read_manifest_text(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(manifest_file(path)).map_err(|e| e.to_string())?;
    if path.is_dir() {
        manifest_text(file)
    } else {
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        manifest_text(zip.by_name(MANIFEST).map_err(|e| e.to_string())?)
    }
}

/// A manifest parsed before, by the length and modification time its file had then.
struct Parsed {
    stamp: (u64, SystemTime),
    /// Whether the file was old enough that a later edit has another modification time.
    settled: bool,
    manifest: Result<Arc<Manifest>, String>,
    /// The `id` it declares, also where the manifest is refused.
    id: Option<String>,
}

/// Every manifest [`Pack::cached_manifest`] parsed, by its pack's path.
static PARSED: Mutex<Option<HashMap<PathBuf, Arc<Parsed>>>> = Mutex::new(None);

/// The manifest of the pack at `path`, parsed again only when its file changed. A file that
/// can't be read is no answer to keep: the next call tries it again.
fn parsed(path: &Path) -> Result<Arc<Parsed>, String> {
    let known = || PARSED.lock().unwrap_or_else(PoisonError::into_inner);
    // Before the read: a file written meanwhile has another stamp at the next call.
    let stamp = std::fs::metadata(manifest_file(path))
        .and_then(|m| Ok((m.len(), m.modified()?)))
        .map_err(|e| {
            if let Some(known) = known().as_mut() {
                known.remove(path);
            }
            e.to_string()
        })?;
    if let Some(kept) = known().as_ref().and_then(|known| known.get(path))
        && kept.settled
        && kept.stamp == stamp
    {
        return Ok(kept.clone());
    }
    let read_at = SystemTime::now();
    let text = read_manifest_text(path)?;
    let manifest = Manifest::parse(&text).map(Arc::new);
    let id = match &manifest {
        Ok(manifest) => Some(manifest.id.clone()),
        Err(_) => declared_id(&text),
    };
    let parsed = Arc::new(Parsed {
        stamp,
        // The coarsest file systems count in steps of two seconds.
        settled: read_at
            .duration_since(stamp.1)
            .is_ok_and(|age| age > Duration::from_secs(2)),
        manifest,
        id,
    });
    known()
        .get_or_insert_default()
        .insert(path.to_path_buf(), parsed.clone());
    Ok(parsed)
}

/// The `id` a manifest's text declares, whether or not this build takes the manifest.
fn declared_id(text: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Declared {
        id: String,
    }
    let declared: Declared = toml::from_str(text).ok()?;
    Some(declared.id)
}

impl Pack {
    /// [`Pack::read_manifest`], kept until the length or the modification time of its file
    /// changes: for callers that ask again and again, as the game does while it draws. Parsing
    /// a large pack's takes milliseconds.
    pub fn cached_manifest(path: &Path) -> Result<Arc<Manifest>, String> {
        parsed(path)?.manifest.clone()
    }

    /// Reads only the manifest, without loading or validating shader source.
    pub fn read_manifest(path: &Path) -> Result<Manifest, String> {
        Manifest::parse(&read_manifest_text(path)?)
    }

    /// The `id` the manifest at `path` declares, whether or not this build takes the manifest:
    /// a pack for another API line still says which pack it is. Kept as
    /// [`Pack::cached_manifest`]'s is.
    pub fn declared_id(path: &Path) -> Option<String> {
        parsed(path).ok()?.id.clone()
    }

    /// What the manifest of the `.hshader` at `path` declares, whether or not this build takes
    /// the manifest: for a pack made for an API line another build serves, which only that build
    /// can check. The package's own shape is still held as [`Pack::read`] holds it: its file
    /// count, plain paths, and the sizes of each file and of all, counted while reading.
    pub fn declared(path: &Path) -> Result<Declared, String> {
        let files = read_zip(path)?;
        for (name, bytes) in &files {
            if !plain_path(name) {
                return Err(format!("{name:?} is not a plain path"));
            }
            let max = if name.ends_with(".wgsl") {
                MAX_WGSL
            } else if is_data(name) {
                MAX_DATA
            } else {
                MAX_OTHER
            };
            if bytes.len() as u64 > max {
                return Err(format!("{name} is over {} KiB", max >> 10));
            }
        }
        let text = files
            .get(MANIFEST)
            .ok_or_else(|| format!("{MANIFEST}: missing at the pack's root"))?;
        let text = std::str::from_utf8(text).map_err(|_| format!("{MANIFEST}: not UTF-8"))?;
        toml::from_str(text).map_err(|e| format!("{MANIFEST}: {e}"))
    }

    /// Reads the manifest from an already-open ZIP, using the same size limit as a folder.
    pub fn read_zip_manifest<R: Read + Seek>(
        zip: &mut zip::ZipArchive<R>,
    ) -> Result<Manifest, String> {
        Manifest::parse(&manifest_text(
            zip.by_name(MANIFEST).map_err(|e| e.to_string())?,
        )?)
    }

    /// Reads `path`: a `.hshader` file, or a folder (its hidden files and
    /// folders, such as `.git`, are skipped).
    pub fn read(path: &Path) -> Result<Pack, String> {
        let files = if path.is_dir() {
            let mut files = BTreeMap::new();
            read_dir(path, "", &mut files, &mut Totals::default(), 0)?;
            files
        } else {
            read_zip(path)?
        };
        Pack::from_files(files)
    }

    /// Checks a pack's files: a manifest, the WGSL it names (as UTF-8),
    /// nothing it doesn't use, and sizes within bounds.
    pub fn from_files(files: BTreeMap<String, Vec<u8>>) -> Result<Pack, String> {
        if files.len() > MAX_ENTRIES {
            return Err(format!("over {MAX_ENTRIES} files in the package"));
        }
        let text = files
            .get(MANIFEST)
            .ok_or_else(|| format!("{MANIFEST}: missing at the pack's root"))?;
        let manifest = Manifest::parse(
            std::str::from_utf8(text).map_err(|_| format!("{MANIFEST}: not UTF-8"))?,
        )?;
        let used = manifest.files();
        let mut totals = Totals::default();
        for (name, bytes) in &files {
            if !plain_path(name) {
                return Err(format!("{name:?} is not a plain path"));
            }
            let size = bytes.len() as u64;
            let max = if name.ends_with(".wgsl") {
                if !used.contains(&name.as_str()) {
                    return Err(format!("{name} is not used by any stage or in shared"));
                }
                if std::str::from_utf8(bytes).is_err() {
                    return Err(format!("{name}: not UTF-8"));
                }
                MAX_WGSL
            } else if name == MANIFEST
                || EXTRAS.contains(&name.as_str())
                || manifest.textures.iter().any(|t| t.file() == Some(name))
            {
                MAX_OTHER
            } else if manifest
                .kept
                .resources
                .iter()
                .any(|r| r.file.as_ref() == Some(name))
            {
                MAX_DATA
            } else {
                return Err(format!(
                    "{name}: a pack holds only {MANIFEST}, .wgsl files, its [[textures]], its \
                     [[resource]] files and {}",
                    EXTRAS.join(", ")
                ));
            };
            if size > max {
                return Err(if max == MAX_DATA {
                    format!("{name} is over {} MiB", max >> 20)
                } else {
                    format!("{name} is over {} KiB", max >> 10)
                });
            }
            totals.add(name, size)?;
        }
        if let Some(file) = manifest
            .textures
            .iter()
            .filter_map(|t| t.file())
            .find(|file| !files.contains_key(*file))
        {
            return Err(format!("{file}: named in {MANIFEST} but missing"));
        }
        let mut data = manifest
            .kept
            .resources
            .iter()
            .filter_map(|r| r.file.as_ref());
        if let Some(file) = data.find(|f| !files.contains_key(*f)) {
            return Err(format!("{file}: named in {MANIFEST} but missing"));
        }
        if let Some(missing) = used.iter().find(|f| !files.contains_key(**f)) {
            return Err(format!("{missing}: named in {MANIFEST} but missing"));
        }
        Ok(Pack { manifest, files })
    }

    /// The bytes of the pack's file `file` (a `[[textures]]` image).
    pub fn source_bytes(&self, file: &str) -> Option<&[u8]> {
        self.files.get(file).map(Vec::as_slice)
    }

    /// A WGSL file's text (every file the manifest names is checked UTF-8).
    pub fn source(&self, file: &str) -> Option<&str> {
        self.files
            .get(file)
            .and_then(|b| std::str::from_utf8(b).ok())
    }

    /// The `.hshader` bytes: the files in path order, with fixed times and
    /// permissions, so the same pack always gives the same bytes (and the
    /// same SHA-256).
    pub fn package(&self) -> Result<Vec<u8>, String> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        let err = |e: zip::result::ZipError| e.to_string();
        for (name, bytes) in &self.files {
            zip.start_file(name.as_str(), options).map_err(err)?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        Ok(zip.finish().map_err(err)?.into_inner())
    }

    /// The SHA-256 of [`Pack::package`], in lowercase hex: the pack's
    /// identity in the registry.
    pub fn sha256(&self) -> Result<String, String> {
        Ok(sha256_hex(&self.package()?))
    }
}

/// SHA-256 in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A folder's files, refused once they add up to more than [`MAX_TOTAL`], their `.bin` files
/// to more than [`MAX_DATA`] (`totals` so far), or they nest deeper than [`MAX_DEPTH`] levels.
fn read_dir(
    dir: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    totals: &mut Totals,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("over {MAX_DEPTH} folder levels deep"));
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let rel = format!("{prefix}{name}");
        if path.is_dir() {
            read_dir(&path, &format!("{rel}/"), files, totals, depth + 1)?;
        } else {
            let size = entry.metadata().map_err(|e| format!("{rel}: {e}"))?.len();
            let max = if is_data(&rel) { MAX_DATA } else { MAX_TOTAL };
            if size > max {
                return Err(format!("{rel} is over {} MiB", max >> 20));
            }
            totals.add(&rel, size)?;
            if files.len() >= MAX_ENTRIES {
                return Err(format!("over {MAX_ENTRIES} files in the package"));
            }
            let bytes = std::fs::read(&path).map_err(|e| format!("{rel}: {e}"))?;
            files.insert(rel, bytes);
        }
    }
    Ok(())
}
