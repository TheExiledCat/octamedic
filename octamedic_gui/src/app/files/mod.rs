// the keybinds and file manager parts are for screens that don't exist yet
#![allow(dead_code)]

pub mod browser;
pub mod load_instrument;
pub mod preview;
pub mod shortcuts;

use std::{
    fmt::Display,
    fs, io,
    path::{Path, PathBuf},
};

use mmd::mmd::{
    conversion::FromModule, error::MmdError, module::OctamedMMDType, parser::OctamedMMDParser,
};
use octamedic_config::{
    FOLDER_ROOT_NAME, config_file, get_config_directory_root, missing_folder_error,
};
use octamedic_core::data::project::OctamedicProject;
pub use shortcuts::{Shortcut, get_shortcuts};

use crate::app::state::ModFormat;

const SHORTCUTS_FILE_NAME: &str = "shortcuts.toml";

pub const KEYBINDS_FILE_NAME: &str = "keybinds.toml";

pub fn initialize() -> io::Result<()> {
    fs::create_dir_all(get_config_directory_root().ok_or_else(|| missing_folder_error("config"))?)?;
    fs::create_dir_all(
        get_projects_directory_root().ok_or_else(|| missing_folder_error("music"))?,
    )?;
    return Ok(());
}

// XDG user dirs aren't always configured on unix, so audio_dir() can come back empty
fn music_dir() -> Option<PathBuf> {
    return dirs::audio_dir().or_else(|| dirs::home_dir().map(|home| home.join("Music")));
}

pub fn get_projects_directory_root() -> Option<PathBuf> {
    return music_dir().map(|dir| dir.join(FOLDER_ROOT_NAME));
}

pub fn get_keybinds_file_path() -> io::Result<PathBuf> {
    return config_file(KEYBINDS_FILE_NAME);
}
pub fn get_shortcuts_file_path() -> io::Result<PathBuf> {
    return config_file(SHORTCUTS_FILE_NAME);
}

pub fn create_if_missing(path: &Path, default: impl FnOnce() -> String) -> io::Result<()> {
    if !path.exists() {
        fs::write(path, default())?;
    }
    return Ok(());
}

#[derive(Debug)]
pub enum ModuleLoadError {
    Unreadable(MmdError),
    NoModule,
}

// short, it's shown in a notification or a dialog
impl Display for ModuleLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            // too short to be a module
            ModuleLoadError::Unreadable(MmdError::Io(error))
                if error.kind() == io::ErrorKind::UnexpectedEof =>
            {
                "Not a song"
            }
            ModuleLoadError::Unreadable(MmdError::Io(_)) => "Can't read file",
            ModuleLoadError::Unreadable(MmdError::UnknownFormat(_)) | ModuleLoadError::NoModule => {
                "Not a song"
            }
            ModuleLoadError::Unreadable(MmdError::Unsupported(_)) => "Song type not supported",
            ModuleLoadError::Unreadable(
                MmdError::MissingPointer(_) | MmdError::UnknownInstrumentType(_),
            ) => "Song is damaged",
        };
        return write!(f, "{message}");
    }
}

// a file can hold several modules, only the first is used. With it comes the format to save it
// back in
pub fn load_module(path: &Path) -> Result<(OctamedicProject, ModFormat), ModuleLoadError> {
    let modules = OctamedMMDParser::new()
        .parse_file(path)
        .map_err(ModuleLoadError::Unreadable)?;
    let module = modules.first().ok_or(ModuleLoadError::NoModule)?;
    let format = match module.get_type() {
        Some(OctamedMMDType::MMD0) => ModFormat::Mod0,
        _ => ModFormat::Mod1WithInstruments,
    };
    return Ok((OctamedicProject::from_module(module), format));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("octamedic-{name}-{}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        return path;
    }

    #[test]
    fn missing_module_file() {
        let path = std::env::temp_dir().join("octamedic-no-such-module.mmd0");
        assert!(matches!(
            load_module(&path),
            Err(ModuleLoadError::Unreadable(_))
        ));
    }

    #[test]
    fn not_a_module() {
        let path = temp_file("not-a-module", b"just some text, not a module at all");
        let result = load_module(&path);
        let _ = fs::remove_file(&path);
        assert_eq!(result.err().unwrap().to_string(), "Not a song");
    }

    #[test]
    fn missing_file_message() {
        let path = std::env::temp_dir().join("octamedic-no-such-module.mmd0");
        assert_eq!(
            load_module(&path).err().unwrap().to_string(),
            "Can't read file"
        );
    }

    #[test]
    fn shortcuts_are_folders() {
        let shortcuts = get_shortcuts();
        assert!(!shortcuts.is_empty());
        for shortcut in shortcuts
            .iter()
            .filter(|shortcut| shortcut.kind == shortcuts::ShortcutKind::System)
        {
            assert!(!shortcut.name.is_empty());
            assert!(shortcut.path.is_dir(), "{shortcut:?}");
        }
    }

    #[test]
    fn projects_first() {
        if let Some(projects) = get_projects_directory_root().filter(|path| path.is_dir()) {
            assert_eq!(get_shortcuts()[0].path, projects);
        }
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn root_and_mounts() {
        let shortcuts = get_shortcuts();
        assert!(
            shortcuts
                .iter()
                .any(|shortcut| shortcut.path == Path::new("/"))
        );
        assert!(
            !shortcuts
                .iter()
                .any(|shortcut| shortcut.name.starts_with("wsl"))
        );
    }
}
