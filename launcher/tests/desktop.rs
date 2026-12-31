//! Distributor wrappers must survive disabling and re-enabling menu integration.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

#[path = "support/isolated_launcher.rs"]
mod isolated_launcher;
use isolated_launcher::isolated;

fn desktop_entry(home: &Path, wrapper: Option<&str>, args: &[&str]) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_horizon-launcher"));
    isolated(&mut command, home)
        .arg("desktop-entry")
        .args(args)
        .env_remove("HORIZON_LAUNCHER_DESKTOP_EXEC");
    if let Some(wrapper) = wrapper {
        command.env("HORIZON_LAUNCHER_DESKTOP_EXEC", wrapper);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn menu_registration_preserves_the_package_wrapper() {
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path();
    let entry = home.join("data/applications/horizon-launcher.desktop");

    // Migrate a registration that pointed at the private executable.
    desktop_entry(home, None, &[]);
    let original = std::fs::read_to_string(&entry).unwrap();
    assert!(original.contains(&format!(
        "Exec=\"{}\"\n",
        env!("CARGO_BIN_EXE_horizon-launcher")
    )));

    let wrapper = "/usr/bin/horizon-launcher";
    for _ in 0..2 {
        desktop_entry(home, Some(wrapper), &[]);
        let text = std::fs::read_to_string(&entry).unwrap();
        assert!(text.contains(&format!("Exec=\"{wrapper}\"\n")));
        assert!(text.contains(&format!("TryExec={wrapper}\n")));
        desktop_entry(home, Some(wrapper), &["--remove"]);
        assert!(!entry.exists());
    }

    // An unset or empty override keeps standalone installations working.
    desktop_entry(home, Some(""), &[]);
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), original);
}
