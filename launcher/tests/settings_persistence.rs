use std::fs;
use std::path::Path;
use std::process::{Command, Output};

#[path = "support/isolated_launcher.rs"]
mod isolated_launcher;
use isolated_launcher::isolated;

fn launcher(home: &Path, args: &[&str]) -> Output {
    isolated(
        &mut Command::new(env!("CARGO_BIN_EXE_horizon-launcher")),
        home,
    )
    .arg("--json")
    .args(args)
    .output()
    .unwrap()
}

#[test]
fn malformed_settings_are_viewable_but_cannot_be_overwritten() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("launcher");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("settings.json");
    let original = br#"{"keep_versions": "#;
    fs::write(&path, original).unwrap();

    for args in [
        &["settings", "keep-versions", "4"][..],
        &["game-args", "example"],
    ] {
        let output = launcher(home.path(), args);
        assert!(!output.status.success(), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("settings.json"));
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    for name in ["settings", "game-args"] {
        let output = launcher(home.path(), &[name]);
        assert!(output.status.success(), "{name}: {output:?}");
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn preferences_keep_legacy_nightly_following_when_saved() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("launcher");
    let installed = dir.join("versions/nightly-2026-10-01");
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join(".installed"), "").unwrap();
    let path = dir.join("settings.json");
    let legacy = r#"{"selected":"nightly-2026-10-01","while_playing":"minimize"}"#;

    for args in [
        &["settings", "keep-versions", "4"][..],
        &["game-args", "example"],
    ] {
        fs::write(&path, legacy).unwrap();
        let output = launcher(home.path(), args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["selected"], "nightly-2026-10-01");
        assert_eq!(saved["following"], "nightly-2026-10-01");
        assert_eq!(saved["while_playing"], "minimize");
        match args[0] {
            "settings" => assert_eq!(saved["keep_versions"], 4),
            _ => assert_eq!(saved["game_args"], "example"),
        }
    }
}
