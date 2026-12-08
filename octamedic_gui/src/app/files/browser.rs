use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use crate::app::files::{self, Shortcut};

/// The file browser's current folder. Lives on `AppState`, since the FILES panel and screen both
/// use it.
pub struct Browser {
    path: PathBuf,
    folders: Vec<String>,
    files: Vec<FileEntry>,
    shortcuts: Vec<Shortcut>,
    selected_file: Option<String>,
    disk_space: Option<DiskSpace>,
    // the rest of a folder that was too big to read at once, as it comes in
    loading: Option<Receiver<FolderContents>>,
}

// a folder shows this many entries as soon as it's opened, and the rest are added as they're read
const FIRST_BATCH: usize = 200;
const LATER_BATCH: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub available: u64,
}

impl DiskSpace {
    fn of(path: &Path) -> Option<Self> {
        return Some(Self {
            total: fs4::total_space(path).ok()?,
            available: fs4::available_space(path).ok()?,
        });
    }

    pub fn percent_full(&self) -> u64 {
        if self.total == 0 {
            return 0;
        }
        let used = self.total - self.available.min(self.total);
        return (used as u128 * 100 / self.total as u128) as u64;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub bytes: u64,
}

#[derive(Default)]
struct FolderContents {
    folders: Vec<String>,
    files: Vec<FileEntry>,
}

impl Browser {
    pub fn new() -> Self {
        let path = files::get_projects_directory_root().unwrap_or_else(|| PathBuf::from("."));
        let mut browser = Self {
            path: path.clone(),
            folders: Vec::new(),
            files: Vec::new(),
            shortcuts: files::get_shortcuts(),
            selected_file: None,
            disk_space: None,
            loading: None,
        };
        let _ = browser.open(path);
        return browser;
    }

    pub fn path(&self) -> &Path {
        return &self.path;
    }

    pub fn folders(&self) -> &[String] {
        return &self.folders;
    }

    pub fn files(&self) -> &[FileEntry] {
        return &self.files;
    }

    pub fn shortcuts(&self) -> &[Shortcut] {
        return &self.shortcuts;
    }

    pub fn disk_space(&self) -> Option<DiskSpace> {
        return self.disk_space;
    }

    pub fn selected_file(&self) -> Option<&str> {
        return self.selected_file.as_deref();
    }

    pub fn select_file(&mut self, name: Option<String>) {
        self.selected_file = name;
    }

    /// Shows the folder. A big one has its first entries now and the rest as [`Browser::poll`]
    /// finds them.
    pub fn open(&mut self, path: impl Into<PathBuf>) -> io::Result<()> {
        let path = path.into();
        let mut entries = fs::read_dir(&path)?;
        let (mut first, exhausted) = read_batch(&mut entries, FIRST_BATCH);
        first.sort();
        self.disk_space = DiskSpace::of(&path);
        self.path = path;
        self.folders = first.folders;
        self.files = first.files;
        self.selected_file = None;
        self.loading = (!exhausted).then(|| read_the_rest(entries));
        return Ok(());
    }

    /// Makes an empty folder with this name inside the current one, and shows it. The error is
    /// what to tell the user.
    pub fn create_folder(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name".to_owned());
        }
        if name == "." || name == ".." || name.contains(['/', '\\']) {
            return Err("A name can't have slashes in it".to_owned());
        }
        match fs::create_dir(self.path.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err("That already exists".to_owned());
            }
            Err(_) => return Err("Can't make the folder".to_owned()),
        }
        return self.show_again();
    }

    /// Deletes a file of the current folder, and shows the folder without it.
    pub fn delete_file(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty() || name.contains(['/', '\\']) {
            return Err("Can't delete that".to_owned());
        }
        fs::remove_file(self.path.join(name)).map_err(|_| "Can't delete the file".to_owned())?;
        return self.show_again();
    }

    /// Deletes the current folder with everything in it, and shows the one above it. Not the top
    /// folder of a drive, which has none.
    pub fn delete_folder(&mut self) -> Result<(), String> {
        let Some(parent) = self.path.parent().map(Path::to_path_buf) else {
            return Err("Can't delete the top folder".to_owned());
        };
        fs::remove_dir_all(&self.path).map_err(|_| "Can't delete the folder".to_owned())?;
        return self
            .open(parent)
            .map_err(|_| "Can't read the folder".to_owned());
    }

    /// Whether the current folder has nothing in it.
    pub fn is_empty(&self) -> bool {
        return fs::read_dir(&self.path).is_ok_and(|mut entries| entries.next().is_none());
    }

    // the same folder again, with the file that was selected still selected if it's there
    fn show_again(&mut self) -> Result<(), String> {
        let selected = self.selected_file.take();
        let shown = self.open(self.path.clone());
        self.selected_file =
            selected.filter(|name| self.files.iter().any(|file| &file.name == name));
        return shown.map_err(|_| "Can't read the folder".to_owned());
    }

    /// Adds what the folder's reading has found since the last time.
    pub fn poll(&mut self) {
        let Some(incoming) = self.loading.take() else {
            return;
        };
        let mut arrived = false;
        let mut done = false;
        loop {
            match incoming.try_recv() {
                Ok(batch) => {
                    self.folders.extend(batch.folders);
                    self.files.extend(batch.files);
                    arrived = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if arrived {
            let mut all = FolderContents {
                folders: std::mem::take(&mut self.folders),
                files: std::mem::take(&mut self.files),
            };
            all.sort();
            self.folders = all.folders;
            self.files = all.files;
        }
        self.loading = (!done).then_some(incoming);
    }

    /// Whether the folder still has entries to come.
    pub fn is_loading(&self) -> bool {
        return self.loading.is_some();
    }

    pub fn add_shortcut(&mut self, shortcut: Shortcut) {
        self.shortcuts.push(shortcut);
    }

    /// Moves a shortcut one place, as the list it's shown in does.
    pub fn reorder_shortcut(&mut self, from: usize, to: usize) {
        if from.max(to) < self.shortcuts.len() {
            self.shortcuts.swap(from, to);
        }
    }

    pub fn save_shortcuts(&self) -> io::Result<()> {
        return files::shortcuts::save_user_shortcuts(&self.shortcuts);
    }

    /// Takes out a user shortcut that has no name or no path, like one that was just added and
    /// never filled in.
    pub fn discard_blank_shortcut(&mut self, index: usize) {
        let blank = self.shortcuts.get(index).is_some_and(|shortcut| {
            matches!(shortcut.kind, files::shortcuts::ShortcutKind::User { .. })
                && (shortcut.name.trim().is_empty() || shortcut.path.as_os_str().is_empty())
        });
        if blank {
            self.shortcuts.remove(index);
        }
    }

    pub fn remove_user_shortcut(&mut self, i: usize) {
        if i >= self.shortcuts.len() {
            return;
        }
        let Shortcut {
            kind: files::shortcuts::ShortcutKind::User { .. },
            ..
        } = self.shortcuts[i]
        else {
            return;
        };

        self.shortcuts.remove(i);
    }

    pub fn update_user_shortcut(&mut self, index: usize, name: impl Into<String>, path: PathBuf) {
        let Some(shortcut) = self.shortcuts.get_mut(index) else {
            return;
        };
        if !matches!(shortcut.kind, files::shortcuts::ShortcutKind::User { .. }) {
            return;
        }
        shortcut.name = name.into();
        shortcut.path = path;
    }
}

impl FolderContents {
    fn sort(&mut self) {
        self.folders.sort_by_cached_key(|name| name.to_lowercase());
        self.files
            .sort_by_cached_key(|file| file.name.to_lowercase());
    }
}

// up to `count` entries, and whether that was all of them. fs::metadata follows links, so a link
// to a folder is listed as a folder
fn read_batch(entries: &mut fs::ReadDir, count: usize) -> (FolderContents, bool) {
    let mut contents = FolderContents::default();
    let mut read = 0;
    for entry in entries.by_ref().take(count) {
        read += 1;
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if metadata.is_dir() {
            contents.folders.push(name);
        } else {
            let bytes = metadata.len();
            contents.files.push(FileEntry { name, bytes });
        }
    }
    return (contents, read < count);
}

// reads on its own thread, which stops when the browser stops listening
fn read_the_rest(mut entries: fs::ReadDir) -> Receiver<FolderContents> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        loop {
            let (batch, exhausted) = read_batch(&mut entries, LATER_BATCH);
            if sender.send(batch).is_err() || exhausted {
                return;
            }
        }
    });
    return receiver;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("octamedic-browser-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            return Self(path);
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn starts_in_projects() {
        let browser = Browser::new();
        if let Some(projects) = files::get_projects_directory_root() {
            assert_eq!(browser.path(), projects);
        }
    }

    #[test]
    fn folders_and_files_sorted() {
        let temp = TempFolder::new("sorted");
        for folder in ["songs", "Bass", "drums"] {
            fs::create_dir(temp.0.join(folder)).unwrap();
        }
        fs::write(temp.0.join("tune.mmd1"), [0; 1843]).unwrap();
        fs::write(temp.0.join("Intro.mmd0"), []).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        assert_eq!(browser.path(), temp.0);
        assert_eq!(browser.folders(), ["Bass", "drums", "songs"]);
        let file = |name: &str, bytes| FileEntry {
            name: name.to_owned(),
            bytes,
        };
        assert_eq!(
            browser.files(),
            [file("Intro.mmd0", 0), file("tune.mmd1", 1843)]
        );
    }

    #[test]
    fn a_big_folder_shows_its_start_and_fills_in() {
        let temp = TempFolder::new("big");
        let total = FIRST_BATCH * 3 + 7;
        for number in 0..total {
            fs::write(temp.0.join(format!("sample{number:04}")), [0; 4]).unwrap();
        }
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        assert_eq!(browser.files().len(), FIRST_BATCH);
        assert!(browser.is_loading());
        let started = std::time::Instant::now();
        while browser.is_loading() {
            assert!(started.elapsed().as_secs() < 10, "never finished");
            browser.poll();
            thread::yield_now();
        }
        let names: Vec<&str> = browser
            .files()
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names.len(), total);
        assert_eq!(names, sorted);
    }

    #[test]
    fn a_new_folder_is_made_and_shown() {
        let temp = TempFolder::new("create");
        fs::write(temp.0.join("keep.mmd1"), []).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        browser.select_file(Some("keep.mmd1".to_owned()));
        assert_eq!(browser.create_folder("  Drums "), Ok(()));
        assert!(temp.0.join("Drums").is_dir());
        assert_eq!(browser.folders(), ["Drums"]);
        assert_eq!(browser.selected_file(), Some("keep.mmd1"));
    }

    #[test]
    fn a_new_folder_needs_a_name_that_is_new_and_plain() {
        let temp = TempFolder::new("create-bad");
        fs::create_dir(temp.0.join("taken")).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        assert_eq!(browser.create_folder("   "), Err("Enter a name".to_owned()));
        for name in ["a/b", "..", ".", "a\\b"] {
            assert!(browser.create_folder(name).is_err(), "{name}");
        }
        assert_eq!(
            browser.create_folder("taken"),
            Err("That already exists".to_owned())
        );
        assert_eq!(browser.folders(), ["taken"]);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
    }

    #[test]
    fn a_file_is_deleted_and_the_list_follows() {
        let temp = TempFolder::new("delete-file");
        fs::write(temp.0.join("a"), []).unwrap();
        fs::write(temp.0.join("b"), []).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        browser.select_file(Some("a".to_owned()));
        assert_eq!(browser.delete_file("a"), Ok(()));
        assert!(!temp.0.join("a").exists());
        assert_eq!(browser.files().len(), 1);
        assert_eq!(browser.selected_file(), None);
        assert!(browser.delete_file("a").is_err());
        assert!(browser.delete_file("../a").is_err());
        assert!(browser.delete_file("").is_err());
    }

    #[test]
    fn deleting_a_folder_takes_what_is_in_it_and_goes_up() {
        let temp = TempFolder::new("delete-folder");
        let inner = temp.0.join("inner");
        fs::create_dir_all(inner.join("deeper")).unwrap();
        fs::write(inner.join("deeper").join("file"), [1]).unwrap();
        let mut browser = Browser::new();
        browser.open(&inner).unwrap();
        assert!(!browser.is_empty());
        assert_eq!(browser.delete_folder(), Ok(()));
        assert!(!inner.exists());
        assert_eq!(browser.path(), temp.0);
        assert!(browser.folders().is_empty());
    }

    #[cfg(not(windows))]
    #[test]
    fn the_top_folder_cant_be_deleted() {
        let mut browser = Browser::new();
        browser.open("/").unwrap();
        assert!(browser.delete_folder().is_err());
    }

    #[test]
    fn a_small_folder_is_all_there_at_once() {
        let temp = TempFolder::new("small");
        fs::write(temp.0.join("one"), []).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        assert!(!browser.is_loading());
        assert_eq!(browser.files().len(), 1);
    }

    #[test]
    fn opening_another_folder_drops_the_one_still_loading() {
        let big = TempFolder::new("dropped-big");
        for number in 0..FIRST_BATCH * 2 {
            fs::write(big.0.join(format!("f{number}")), []).unwrap();
        }
        let small = TempFolder::new("dropped-small");
        let mut browser = Browser::new();
        browser.open(&big.0).unwrap();
        assert!(browser.is_loading());
        browser.open(&small.0).unwrap();
        assert!(!browser.is_loading());
        browser.poll();
        assert!(browser.files().is_empty());
    }

    #[test]
    fn percent_full() {
        let space = |total, available| DiskSpace { total, available };
        assert_eq!(space(1000, 10).percent_full(), 99);
        assert_eq!(space(1000, 1000).percent_full(), 0);
        assert_eq!(space(0, 0).percent_full(), 0);
        assert_eq!(space(u64::MAX, 0).percent_full(), 100);
    }

    #[test]
    fn disk_space_of_open_folder() {
        let temp = TempFolder::new("disk");
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        let space = browser.disk_space().unwrap();
        assert!(space.total > 0 && space.available <= space.total);
    }

    #[test]
    fn opening_clears_selection() {
        let temp = TempFolder::new("selection");
        let mut browser = Browser::new();
        browser.select_file(Some("tune.mmd1".to_owned()));
        browser.open(&temp.0).unwrap();
        assert_eq!(browser.selected_file(), None);
    }

    #[test]
    fn unreadable_folder_keeps_the_old_one() {
        let temp = TempFolder::new("stays");
        fs::create_dir(temp.0.join("inside")).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp.0).unwrap();
        assert!(browser.open(temp.0.join("missing")).is_err());
        assert_eq!(browser.path(), temp.0);
        assert_eq!(browser.folders(), ["inside"]);
    }
}
