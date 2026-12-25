//! `Pack::cached_manifest` answers as `Pack::read_manifest` does, without parsing a manifest
//! again until its file changes: the game asks for every installed pack's twice a second.
use horizon_shader_api::{MANIFEST, Pack};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hshader-cache-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn manifest(id: &str, api: &str) -> String {
    format!(
        "schema = 1\nid = \"{id}\"\nname = \"Warm\"\nversion = \"1\"\napi = \"{api}\"\n\
         [[post]]\nfile = \"p.wgsl\"\n"
    )
}

fn package(path: &Path, text: &str) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    zip.start_file(MANIFEST, zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap();
}

#[test]
fn a_manifest_is_parsed_again_only_when_its_file_changes() {
    let dir = scratch("changes");
    let folder = dir.join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    let packed = dir.join("packed.hshader");
    let write = |id: &str| {
        std::fs::write(folder.join(MANIFEST), manifest(id, "0.2")).unwrap();
        package(&packed, &manifest(id, "0.2"));
        // Long enough ago that the parsed manifest is kept.
        for file in [&folder.join(MANIFEST), &packed] {
            let file = std::fs::File::options().write(true).open(file).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(60))
                .unwrap();
        }
    };
    write("warm");
    for path in [&folder, &packed] {
        let first = Pack::cached_manifest(path).unwrap();
        assert_eq!(first.id, "warm");
        assert!(Arc::ptr_eq(&first, &Pack::cached_manifest(path).unwrap()));
    }
    write("warmer");
    for path in [&folder, &packed] {
        assert_eq!(Pack::cached_manifest(path).unwrap().id, "warmer");
        assert_eq!(Pack::declared_id(path).as_deref(), Some("warmer"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An edit of the same length within one step of the file system's clock leaves the stamp as it was.
#[test]
fn a_quick_edit_of_the_same_length_is_seen() {
    let dir = scratch("quick");
    let text = dir.join(MANIFEST);
    let now = SystemTime::now();
    for id in ["warm", "cold"] {
        std::fs::write(&text, manifest(id, "0.2")).unwrap();
        let file = std::fs::File::options().write(true).open(&text).unwrap();
        file.set_modified(now).unwrap();
        assert_eq!(Pack::cached_manifest(&dir).unwrap().id, id);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_manifest_says_why_and_whose_until_it_is_mended() {
    let dir = scratch("refused");
    let text = dir.join(MANIFEST);
    std::fs::write(&text, manifest("warm", "0.1")).unwrap();
    for _ in 0..2 {
        let refusal = Pack::cached_manifest(&dir).unwrap_err();
        assert!(refusal.contains("needs shader API 0.1"), "{refusal}");
        assert_eq!(Pack::declared_id(&dir).as_deref(), Some("warm"));
    }
    // Gone, as while an editor or an update replaces it, then back and mended.
    std::fs::remove_file(&text).unwrap();
    assert!(Pack::cached_manifest(&dir).is_err());
    assert_eq!(Pack::declared_id(&dir), None);
    std::fs::write(&text, manifest("mended", "0.2")).unwrap();
    assert_eq!(Pack::cached_manifest(&dir).unwrap().id, "mended");
    std::fs::remove_dir_all(&dir).unwrap();
}
