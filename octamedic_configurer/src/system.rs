use std::{io, path::Path};

use crate::{app::Launcher, launch};

/// Starts OctaMEDIC and opens folders for real.
pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn start(&mut self, app: &launch::AppLocation) -> io::Result<()> {
        return launch::start(app);
    }

    fn open_folder(&mut self, folder: &Path) -> io::Result<()> {
        return octamedic_config::open_in_file_manager(folder);
    }
}
