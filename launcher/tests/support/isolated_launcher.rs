use std::{path::Path, process::Command};

pub fn isolated<'a>(command: &'a mut Command, root: &Path) -> &'a mut Command {
    command
        .current_dir(root)
        .env("HORIZON_HOME", root.join("game"))
        .env("HORIZON_LAUNCHER_HOME", root.join("launcher"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("HORIZON_LAUNCHER_TRASH", root.join("trash"))
        .env("HORIZON_LAUNCHER_CLIPBOARD", root.join("clipboard"))
        .env("HORIZON_LAUNCHER_DESKTOP", root.join("desktop"))
        .env("HORIZON_LAUNCHER_NO_SELF_UPDATE", "1")
        .env("HORIZON_NO_AUDIO", "1")
}
