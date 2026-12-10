use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// How OctaMEDIC is started once it's found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppLocation {
    Program(PathBuf),
    /// A macOS app bundle, started with `open`.
    Bundle(PathBuf),
}

/// Looks for OctaMEDIC in `folder`. `os` is a value of `std::env::consts::OS`.
pub fn find_app_in(folder: &Path, os: &str) -> Option<AppLocation> {
    if os == "macos" {
        let bundle = folder.join("OctaMEDIC.app");
        if bundle.is_dir() {
            return Some(AppLocation::Bundle(bundle));
        }
    }
    let name = if os == "windows" {
        "octamedic_gui.exe"
    } else {
        "octamedic_gui"
    };
    let program = folder.join(name);
    if program.is_file() {
        return Some(AppLocation::Program(program));
    }
    return None;
}

/// Looks next to this program, where the release archives put OctaMEDIC.
pub fn find_app() -> Option<AppLocation> {
    let exe = std::env::current_exe().ok()?;
    return find_app_in(exe.parent()?, std::env::consts::OS);
}

/// Starts OctaMEDIC on its own, so closing the terminal doesn't close it.
pub fn start(app: &AppLocation) -> io::Result<()> {
    let mut command = match app {
        AppLocation::Program(path) => Command::new(path),
        AppLocation::Bundle(path) => {
            let mut command = Command::new("open");
            command.arg(path);
            command
        }
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut command);
    command.spawn()?;
    return Ok(());
}

#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("octamedic-launch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        return folder;
    }

    #[test]
    fn finds_the_linux_program() {
        let folder = folder("linux");
        assert_eq!(find_app_in(&folder, "linux"), None);
        fs::write(folder.join("octamedic_gui"), "").unwrap();
        assert_eq!(
            find_app_in(&folder, "linux"),
            Some(AppLocation::Program(folder.join("octamedic_gui")))
        );
    }

    #[test]
    fn finds_the_windows_program_by_its_exe_name() {
        let folder = folder("windows");
        fs::write(folder.join("octamedic_gui"), "").unwrap();
        assert_eq!(find_app_in(&folder, "windows"), None);
        fs::write(folder.join("octamedic_gui.exe"), "").unwrap();
        assert_eq!(
            find_app_in(&folder, "windows"),
            Some(AppLocation::Program(folder.join("octamedic_gui.exe")))
        );
    }

    #[test]
    fn prefers_the_mac_bundle_then_falls_back_to_the_program() {
        let folder = folder("mac");
        assert_eq!(find_app_in(&folder, "macos"), None);
        fs::write(folder.join("octamedic_gui"), "").unwrap();
        assert_eq!(
            find_app_in(&folder, "macos"),
            Some(AppLocation::Program(folder.join("octamedic_gui")))
        );
        fs::create_dir(folder.join("OctaMEDIC.app")).unwrap();
        assert_eq!(
            find_app_in(&folder, "macos"),
            Some(AppLocation::Bundle(folder.join("OctaMEDIC.app")))
        );
    }

    #[test]
    fn a_folder_called_like_the_program_is_not_the_program() {
        let folder = folder("dir");
        fs::create_dir(folder.join("octamedic_gui")).unwrap();
        assert_eq!(find_app_in(&folder, "linux"), None);
    }

    #[test]
    fn a_missing_program_fails_to_start() {
        let missing = AppLocation::Program(PathBuf::from("/definitely/not/octamedic_gui"));
        assert!(start(&missing).is_err());
    }
}
