//! Canonical native package files shared by data preparation and engine validation.
use crate::{Manifest, Package, icon::Icon, manifest::Rules, mod_list::NATIVE_DIR};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// A schema-validated native package, not evidence that its code is compiled into a program.
#[derive(Debug)]
pub struct AdjacentManifest {
    pub path: PathBuf,
    pub manifest: Manifest,
    /// Validated `icon.png` bytes carried by the package, if present.
    pub icon: Option<Icon>,
}

impl AdjacentManifest {
    /// Whether the package carries an `icon.png`.
    pub fn has_icon(&self) -> bool {
        self.icon.is_some()
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum ReadError {
    Package { path: PathBuf, reason: String },
    NotNative { path: PathBuf, id: String },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package { path, reason } => write!(f, "{}: {reason}", path.display()),
            Self::NotNative { path, id } => write!(f, "{}: {id} is not a code mod", path.display()),
        }
    }
}
impl std::error::Error for ReadError {}

/// Read data candidates beneath `executable`'s adjacent `horizon-native-mods/` directory.
/// This does not read the build record or establish compiled membership or identity. An empty
/// result is not proof of a vanilla program: the engine must validate its own embedded inventory.
/// The packages are read as [`Rules::Built`]: an older build's mods are not refused by a rule
/// that came after it was made, which its program applies for itself.
pub fn adjacent_manifests(executable: &Path) -> Result<Vec<AdjacentManifest>, ReadError> {
    let dirs: Vec<_> = crate::find(&executable.with_file_name(NATIVE_DIR))
        .into_iter()
        .filter(|path| path.is_dir())
        .collect();
    let file_readers = Mutex::new(());
    let read = |path: &PathBuf| read_as(path, Rules::Built, &file_readers);
    if dirs.len() < 2 {
        return dirs.iter().map(read).collect();
    }
    // Play needs every package before preparing Java jars. Keep discovery order
    // for both the manifests and the first refusal, regardless of completion order.
    crate::manifest::run_together(&dirs, read)
        .into_iter()
        .collect()
}

/// The same package boundary for a known canonical path. The caller owns compiled-identity checks.
pub fn read_native(path: &Path) -> Result<AdjacentManifest, ReadError> {
    read_as(path, Rules::Current, &Mutex::new(()))
}

fn read_as(
    path: &Path,
    rules: Rules,
    file_readers: &Mutex<()>,
) -> Result<AdjacentManifest, ReadError> {
    let package = Package::read_path(path, rules, false, file_readers).map_err(|reason| {
        ReadError::Package {
            path: path.to_owned(),
            reason,
        }
    })?;
    if !package.is_native() {
        return Err(ReadError::NotNative {
            path: path.to_owned(),
            id: package.manifest.id,
        });
    }
    Ok(AdjacentManifest {
        path: path.to_owned(),
        manifest: package.manifest,
        icon: package.icon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let name = format!(
                "adjacent-packages-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            );
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn package(&self, id: &str) -> PathBuf {
            let dir = self.0.join(NATIVE_DIR).join(id);
            fs::create_dir_all(dir.join("src")).unwrap();
            fs::write(dir.join("horizon-mod.toml"), format!("id='{id}'\nname='{id}'\nversion='1.2.3'\napi='0.2'\ncapabilities=['registries']\n[native]\ngame='26.3'\nhorizon='{}'\nmixins='{}'\n", "a".repeat(40), "b".repeat(40))).unwrap();
            fs::write(
                dir.join("Cargo.toml"),
                "[package]\nname='different_crate'\nversion='9.9.9'\n",
            )
            .unwrap();
            fs::write(dir.join("src/lib.rs"), "pub fn hooks() {}").unwrap();
            dir
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn candidates_follow_the_executable_not_the_record_or_cargo_identity() {
        let home = Scratch::new();
        let program = home.0.join("horizon-engine");
        assert!(adjacent_manifests(&program).unwrap().is_empty());
        let first = home.package("first");
        home.package("not_in_the_record");
        fs::write(
            home.0.join("native-mods.json"),
            r#"{"mods":[{"id":"first","version":"wrong"}]}"#,
        )
        .unwrap();
        let candidates = adjacent_manifests(&program).unwrap();
        assert_eq!(
            candidates
                .iter()
                .map(|p| (p.manifest.id.as_str(), p.manifest.version.as_str()))
                .collect::<Vec<_>>(),
            [("first", "1.2.3"), ("not_in_the_record", "1.2.3")]
        );
        assert_eq!(candidates[0].path, first);
        fs::write(home.0.join("native-mods.json"), "not JSON").unwrap();
        assert_eq!(adjacent_manifests(&program).unwrap().len(), 2);
    }

    #[test]
    fn corrupt_and_content_only_packages_report_their_path() {
        let home = Scratch::new();
        let dir = home.package("broken");
        let later = home.package("later");
        fs::write(later.join("horizon-mod.toml"), "also invalid").unwrap();
        fs::write(dir.join("horizon-mod.toml"), "not TOML").unwrap();
        assert!(
            matches!(adjacent_manifests(&home.0.join("engine")), Err(ReadError::Package { path, .. }) if path == dir)
        );
        fs::write(
            dir.join("horizon-mod.toml"),
            "id='broken'\nname='Broken'\nversion='1.2.3'\napi='0.2'\ncapabilities=['registries']\n",
        )
        .unwrap();
        fs::remove_file(dir.join("Cargo.toml")).unwrap();
        fs::remove_dir_all(dir.join("src")).unwrap();
        assert!(
            matches!(read_native(&dir), Err(ReadError::NotNative { path, id }) if path == dir && id == "broken")
        );
    }

    #[test]
    fn adjacent_and_read_native_preserve_valid_icon_bytes() {
        let home = Scratch::new();
        let with_icon = home.package("with_icon");
        let without_icon = home.package("without_icon");

        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 16, 16);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&vec![0xff; 16 * 16 * 4]).unwrap();
        }
        fs::write(with_icon.join("icon.png"), &png_bytes).unwrap();

        let direct = read_native(&with_icon).unwrap();
        assert!(direct.has_icon());
        assert_eq!(
            direct.icon.as_ref().map(Icon::bytes),
            Some(png_bytes.as_slice())
        );

        let bare = read_native(&without_icon).unwrap();
        assert!(!bare.has_icon());
        assert!(bare.icon.is_none());

        let candidates = adjacent_manifests(&home.0.join("horizon-engine")).unwrap();
        let found_with = candidates
            .iter()
            .find(|p| p.manifest.id == "with_icon")
            .unwrap();
        let found_without = candidates
            .iter()
            .find(|p| p.manifest.id == "without_icon")
            .unwrap();
        assert_eq!(
            found_with.icon.as_ref().map(Icon::bytes),
            Some(png_bytes.as_slice())
        );
        assert!(found_without.icon.is_none());
    }
}
