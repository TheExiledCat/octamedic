use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use bytesize::ByteSize;
use rustuition::{
    event::{MouseButton, MouseEvent, PointerEvent},
    gadget::Gadget,
    gadgets::{
        dialog::TextField,
        reorderable_list::{ListEvent, ListItem, ListOptions},
    },
    painter::{CHAR_HEIGHT, CHAR_WIDTH, Painter, Pen, text_width},
    rect::{Point, Rect},
};

use crate::{
    app::{
        files::{
            Shortcut, browser::Browser, load_instrument::preview_file, shortcuts::ShortcutKind,
        },
        fonts,
        header::labels::{Picture, picture},
        main::list_scroller::{ListScroller, SCROLLER_WIDTH},
        state::AppState,
    },
    framework::{
        event::Event,
        marquee::Marquee,
        widgets::{Button, Dialog, ReorderableList},
    },
};

// from the screen's top left. the lists take the height that's left, so they still fit when NTSC
// cuts the screen short
const DISK_USAGE: [i32; 2] = [8, 3];
const LISTS_TOP: i32 = 11;
const LISTS_BOTTOM_MARGIN: i32 = 3;
// x, width
const FILE_LIST: [i32; 2] = [6, 428];
const SHORTCUT_LIST: [i32; 2] = [454, 164];
// the button under the shortcut list, which is that much shorter
const BUTTON_HEIGHT: i32 = 11;
const BUTTON_GAP: i32 = 2;
// from the list's top left
const ENTRY_OFFSET: [i32; 2] = [3, 1];
const SIZE_RIGHT_MARGIN: i32 = 2;
const PARENT_ENTRY: &str = "(dir) / Parent Dir";
const FOLDER_PREFIX: &str = "(dir) ";
const EDIT_SHORTCUTS: &str = "EDIT SHORTCUTS";
// in the strip above the file list, ending at its right edge
const NEW_BUTTON: Rect = Rect::new(406, 1, 28, 10);
const DELETE_FILE_BUTTON: Rect = Rect::new(374, 1, 28, 10);
const DELETE_FOLDER_BUTTON: Rect = Rect::new(332, 1, 38, 10);

// 6 lines in a button that has 8 inside its frame, every pixel two wide for the tall screen pixels
static NEW_FOLDER_ICON: Picture = Picture {
    at: [8, 2],
    rows: &[
        "....####....",
        "....####....",
        "############",
        "############",
        "....####....",
        "....####....",
    ],
};

static DELETE_FILE_ICON: Picture = Picture {
    at: [5, 2],
    rows: &[
        "......######......",
        "##################",
        "..##..##..##..##..",
        "..##..##..##..##..",
        "..##..##..##..##..",
        "..##############..",
    ],
};

static DELETE_FOLDER_ICON: Picture = Picture {
    at: [3, 2],
    rows: &[
        "......######....................",
        "##################..............",
        "..##..##..##..##....####........",
        "..##..##..##..##....############",
        "..##..##..##..##....##........##",
        "..##############....############",
    ],
};
// so a long list's handle can still be grabbed

// index of the file list in the two lists, the shortcuts are the other one
const FILES: usize = 0;

/// The FILES screen: the current folder on the left, shortcuts on the right.
pub struct FileBrowser {
    scrollers: [ListScroller; 2],
    scrolled_folder: Option<PathBuf>,
    // the selected file's name slides when it's too long, from when the selection or the folder
    // last changed
    marquee: Marquee,
    marquee_started: Instant,
    marquee_selected: Option<String>,
    // from the last render, for clicks
    list_areas: [Rect; 2],
    // not hooked up to anything yet
    add_shortcut: Button,
    new_folder: Button,
    delete_file: Button,
    delete_folder: Button,
}

impl FileBrowser {
    pub fn new() -> Self {
        return Self {
            scrollers: [ListScroller::new(), ListScroller::new()],
            scrolled_folder: None,
            marquee: Marquee::default(),
            marquee_started: Instant::now(),
            marquee_selected: None,
            list_areas: [Rect::default(); 2],
            add_shortcut: Button::new(EDIT_SHORTCUTS).font(fonts::LABEL),
            new_folder: Button::new(picture(&NEW_FOLDER_ICON))
                .on_click(|state, _| open_new_folder_dialog(state)),
            delete_file: Button::new(picture(&DELETE_FILE_ICON))
                .on_click(|state, _| open_delete_file_dialog(state)),
            delete_folder: Button::new(picture(&DELETE_FOLDER_ICON))
                .on_click(|state, _| open_delete_folder_dialog(state)),
        };
    }

    fn entry_under(&self, pos: Point) -> Option<(usize, usize)> {
        let list = self.list_areas.iter().position(|area| area.contains(pos))?;
        let line = (pos.y - self.list_areas[list].y - ENTRY_OFFSET[1]).max(0) / CHAR_HEIGHT;
        return Some((
            list,
            self.scrollers[list].first_visible_entry + line as usize,
        ));
    }

    fn click(&self, state: &mut AppState, pos: Point, button: MouseButton) -> bool {
        let Some((list, index)) = self.entry_under(pos) else {
            return false;
        };
        let lists = list_entries(&state.browser);
        if let Some(entry) = lists[list].get(index) {
            match button {
                MouseButton::Left => entry.target.clone().click(state),
                MouseButton::Right => entry.target.clone().preview(state),
            }
        }
        return true;
    }
}

impl Gadget<AppState, Event> for FileBrowser {
    fn update(&mut self, state: &mut AppState) {
        let browser = &state.browser;
        let folder_changed = self.scrolled_folder.as_deref() != Some(browser.path());
        if folder_changed {
            self.scrollers[FILES].first_visible_entry = 0;
            self.scrolled_folder = Some(browser.path().to_path_buf());
        }
        let totals = [file_entry_count(browser), browser.shortcuts().len()];
        for (scroller, total) in self.scrollers.iter_mut().zip(totals) {
            scroller.update(state, total);
        }
        let selected = state.browser.selected_file();
        if folder_changed || selected != self.marquee_selected.as_deref() {
            self.marquee_selected = selected.map(str::to_owned);
            self.marquee_started = Instant::now();
        }
    }

    fn handle_event(&mut self, state: &mut AppState, event: &Event) -> bool {
        if self.add_shortcut.handle_event(state, event)
            || self.new_folder.handle_event(state, event)
            || self.delete_file.handle_event(state, event)
            || self.delete_folder.handle_event(state, event)
        {
            return true;
        }
        if self
            .scrollers
            .iter_mut()
            .any(|scroller| scroller.handle_event(state, event))
        {
            return true;
        }
        if let Some(b) = self.add_shortcut.clicked()
            && b.button == MouseButton::Left
        {
            open_shortcut_dialog(state);
            return true;
        }
        return match event.mouse() {
            Some(MouseEvent::Down { pos, button }) => self.click(state, pos, button),
            _ => false,
        };
    }

    fn render(&mut self, state: &AppState, area: Rect, painter: &mut Painter) {
        painter.fill(area, Pen::FILL);
        painter.frame(area, 1);
        if let Some(usage) = disk_usage(&state.browser) {
            let [x, y] = DISK_USAGE;
            painter.text(area.x + x, area.y + y, &usage, Pen::BACKGROUND);
        }
        let height = area.h - LISTS_TOP - LISTS_BOTTOM_MARGIN;
        let lists = [FILE_LIST, SHORTCUT_LIST]
            .into_iter()
            .zip(list_entries(&state.browser))
            .zip(&mut self.list_areas);
        for (index, ((([x, w], entries), list_area), scroller)) in
            lists.zip(&mut self.scrollers).enumerate()
        {
            let height = match index == FILES {
                true => height,
                false => height - BUTTON_HEIGHT - BUTTON_GAP,
            };
            let list = Rect::new(x, LISTS_TOP, w, height).within(area);
            *list_area = list;
            let inside = painter.frame(list, 1);
            scroller.lines_that_fit = (inside.h / CHAR_HEIGHT) as usize;
            scroller.list_area = list;
            let shown = &entries[scroller.first_visible_entry.min(entries.len())..];
            let selected = state.browser.selected_file().filter(|_| index == FILES);
            let sliding = (&self.marquee, self.marquee_started.elapsed());
            render_entries(painter, list, inside, shown, selected, sliding);
            let scroller_area = Rect::new(list.right(), list.y, SCROLLER_WIDTH, height);
            scroller.render(state, scroller_area, entries.len(), painter);
        }
        let [x, w] = SHORTCUT_LIST;
        let button_top = LISTS_TOP + height - BUTTON_HEIGHT;
        let button = Rect::new(x, button_top, w, BUTTON_HEIGHT).within(area);
        self.add_shortcut.render(state, button, painter);
        let buttons = [
            (&mut self.new_folder, NEW_BUTTON),
            (&mut self.delete_file, DELETE_FILE_BUTTON),
            (&mut self.delete_folder, DELETE_FOLDER_BUTTON),
        ];
        for (button, rect) in buttons {
            button.render(state, rect.within(area), painter);
        }
    }
}

// OctaMED's wording, with the free space in KiB, MiB and so on rather than bytes
fn disk_usage(browser: &Browser) -> Option<String> {
    let space = browser.disk_space()?;
    let free = ByteSize(space.available);
    return Some(format!(
        "Disk {:>3} % full ({free} free)",
        space.percent_full()
    ));
}

fn shortcut_items(browser: &Browser) -> Vec<ListItem> {
    return browser
        .shortcuts()
        .iter()
        .map(|shortcut| {
            let item = ListItem::text(&shortcut.name);
            return match shortcut.kind {
                ShortcutKind::System => item.read_only(),
                ShortcutKind::User { .. } => item,
            };
        })
        .collect();
}

// every shortcut's name in the order they're listed, the system ones read-only. each change is
// made to the browser's shortcuts, which the list follows, and saved
fn open_shortcut_dialog(state: &mut AppState) {
    let list = ReorderableList::new(ListOptions::Label)
        .items(&shortcut_items(&state.browser))
        .follow(|state: &AppState| shortcut_items(&state.browser))
        .can_add(true)
        .can_remove(true)
        .can_edit(true)
        .on_event(|state, event| match event {
            ListEvent::Add => {
                state.browser.add_shortcut(Shortcut {
                    name: String::new(),
                    path: PathBuf::default(),
                    kind: ShortcutKind::User {
                        priority: usize::MAX,
                    },
                });
                // thrown out again if it's closed without a name and a path
                let index = state.browser.shortcuts().len() - 1;
                open_shortcut_edit_dialog(state, index);
            }
            ListEvent::Remove(index) => {
                state.browser.remove_user_shortcut(index);
                save_shortcuts(state);
            }
            ListEvent::Move { from, to } => {
                state.browser.reorder_shortcut(from, to);
                save_shortcuts(state);
            }
            ListEvent::Edit(index) => open_shortcut_edit_dialog(state, index),
            _ => (),
        });
    let mut dialog = Dialog::new("Shortcuts").width(350).submit_button("Close");
    dialog.add_field(list);
    state.open_dialog(dialog);
}

fn open_new_folder_dialog(state: &mut AppState) {
    let mut dialog = Dialog::new("New folder")
        .submit_button("OK")
        .cancel_button("Cancel");
    let name = dialog.add_field(TextField::new("Name").focused());
    let dialog = dialog.on_submit_checked(move |state, result| {
        return state.browser.create_folder(result.get(name));
    });
    state.open_dialog(dialog);
}

// dialog text doesn't wrap: what fits on a line, with room for the question mark
const MAX_NAME_CHARS: usize = 36;

fn fit_line(name: &str) -> String {
    if name.chars().count() <= MAX_NAME_CHARS {
        return name.to_owned();
    }
    let kept: String = name.chars().take(MAX_NAME_CHARS - 3).collect();
    return kept + "...";
}

fn open_delete_file_dialog(state: &mut AppState) {
    let Some(name) = state.browser.selected_file().map(str::to_owned) else {
        state.notify("Select a file to delete first");
        return;
    };
    let text = format!("Delete the file\n{}?", fit_line(&name));
    let dialog = Dialog::confirm("Delete file", &text).on_submit(move |state, _| {
        if let Err(error) = state.browser.delete_file(&name) {
            state.notify(error);
        }
    });
    state.open_dialog(dialog);
}

fn open_delete_folder_dialog(state: &mut AppState) {
    let name = state.browser.path().file_name();
    let Some(name) = name.map(|name| name.to_string_lossy().into_owned()) else {
        state.notify("Can't delete the top folder");
        return;
    };
    let name = fit_line(&name);
    let text = if state.browser.is_empty() {
        format!("Delete the empty folder\n{name}?")
    } else {
        format!("Delete the folder\n{name}\nand everything in it?")
    };
    let dialog = Dialog::confirm("Delete folder", &text).on_submit(|state, _| {
        if let Err(error) = state.browser.delete_folder() {
            state.notify(error);
        }
    });
    state.open_dialog(dialog);
}

fn save_shortcuts(state: &mut AppState) {
    if state.browser.save_shortcuts().is_err() {
        state.notify("Can't save shortcuts");
    }
}

fn discard_blank_shortcut(state: &mut AppState, index: usize) {
    state.browser.discard_blank_shortcut(index);
    save_shortcuts(state);
}

fn open_shortcut_edit_dialog(state: &mut AppState, index: usize) {
    let Some(shortcut) = state.browser.shortcuts().get(index) else {
        return;
    };
    let mut dialog = Dialog::new("Edit").submit_button("Close");
    let name = dialog.add_field(TextField::new("Name").text(&shortcut.name));
    let path = dialog.add_field(TextField::new("Path").text(&shortcut.path.to_string_lossy()));
    let dialog = dialog
        .on_change(move |state, fields| {
            state.browser.update_user_shortcut(
                index,
                fields.get(name),
                PathBuf::from(fields.get(path)),
            );
            save_shortcuts(state);
        })
        .on_submit(move |state, _| discard_blank_shortcut(state, index))
        .on_cancel(move |state| discard_blank_shortcut(state, index));
    state.open_dialog(dialog);
}

fn has_parent(browser: &Browser) -> bool {
    return browser.path().parent().is_some();
}

fn file_entry_count(browser: &Browser) -> usize {
    return has_parent(browser) as usize + browser.folders().len() + browser.files().len();
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    text: String,
    target: ClickTarget,
}

impl Entry {
    fn bytes(&self) -> Option<u64> {
        return match self.target {
            ClickTarget::File {
                size_bytes: bytes, ..
            } => Some(bytes),
            _ => None,
        };
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ClickTarget {
    Parent,
    Folder(String),
    File { name: String, size_bytes: u64 },
    Shortcut(PathBuf),
}

impl ClickTarget {
    fn click(self, state: &mut AppState) {
        let current = state.browser.path().to_path_buf();
        match self {
            ClickTarget::Parent => open_or_notify(state, current.parent().unwrap_or(&current)),
            ClickTarget::Folder(name) => open_or_notify(state, &current.join(name)),
            ClickTarget::File { name, .. } => state.browser.select_file(Some(name)),
            ClickTarget::Shortcut(path) => open_or_notify(state, &path),
        }
    }
    fn preview(self, state: &mut AppState) {
        let current = state.browser.path().to_path_buf();
        let ClickTarget::File { name, .. } = self else {
            return;
        };
        let full_path = current.join(name);

        preview_as_instrument(state, &full_path);
    }
}

fn open_or_notify(state: &mut AppState, path: &Path) {
    if state.browser.open(path).is_err() {
        state.notify("Can't open folder");
    }
}

fn list_entries(browser: &Browser) -> [Vec<Entry>; 2] {
    let shortcuts = browser.shortcuts().iter().map(|shortcut| Entry {
        text: shortcut.name.clone(),
        target: ClickTarget::Shortcut(shortcut.path.clone()),
    });
    return [file_entries(browser), shortcuts.collect()];
}

fn file_entries(browser: &Browser) -> Vec<Entry> {
    let parent = has_parent(browser).then(|| Entry {
        text: PARENT_ENTRY.to_owned(),
        target: ClickTarget::Parent,
    });
    let folders = browser.folders().iter().map(|folder| Entry {
        text: format!("{FOLDER_PREFIX}{folder}"),
        target: ClickTarget::Folder(folder.clone()),
    });
    let files = browser.files().iter().map(|file| Entry {
        text: file.name.clone(),
        target: ClickTarget::File {
            name: file.name.clone(),
            size_bytes: file.bytes,
        },
    });
    return parent.into_iter().chain(folders).chain(files).collect();
}

// a long name is cut off a char before its size
fn render_entries(
    painter: &mut Painter,
    list: Rect,
    inside: Rect,
    entries: &[Entry],
    selected: Option<&str>,
    (marquee, elapsed): (&Marquee, Duration),
) {
    let [x, y] = ENTRY_OFFSET;
    for (line, entry) in entries.iter().enumerate() {
        let top = list.y + y + line as i32 * CHAR_HEIGHT;
        if top >= list.bottom() {
            break;
        }
        let is_selected = matches!(
            (&entry.target, selected),
            (ClickTarget::File { name, .. }, Some(selected)) if name == selected
        );
        let (text_pen, background) = match is_selected {
            true => (Pen::FILL, Pen::SHADOW),
            false => (Pen::SHADOW, Pen::FILL),
        };
        if is_selected {
            let row = Rect::new(inside.x, top, inside.w, CHAR_HEIGHT);
            painter.fill(row.intersection(inside), background);
        }
        let mut name_right = inside.right();
        if let Some(bytes) = entry.bytes() {
            let bytes = ByteSize(bytes).to_string();
            let bytes_x = list.right() - SIZE_RIGHT_MARGIN - text_width(&bytes);
            painter.clipped(inside, |painter| {
                painter.text(bytes_x, top, &bytes, text_pen)
            });
            name_right = bytes_x - CHAR_WIDTH;
        }
        let name_area = Rect::new(inside.x, inside.y, name_right - inside.x, inside.h);
        let name_x = list.x + x;
        let overflow = text_width(&entry.text) - (name_area.right() - name_x);
        let slid = match is_selected {
            true => marquee.offset(overflow, elapsed),
            false => 0,
        };
        painter.clipped(name_area.intersection(inside), |painter| {
            painter.text(name_x - slid, top, &entry.text, text_pen);
        });
    }
}

fn preview_as_instrument(state: &mut AppState, file: &Path) {
    preview_file(state, file);
}

#[cfg(test)]
mod tests {
    use std::fs;

    use octamedic_core::{data::project::OctamedicProject, engine::handle::EngineHandle};
    use rustuition::target::Framebuffer;

    use super::*;
    use crate::framework::event::Wheel;

    const SCREEN_AREA: Rect = Rect::new(0, 77, 640, 120);
    const SHORTCUTS: usize = 1;

    fn state() -> AppState {
        return AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
    }

    fn temp_folder_with(name: &str, folder_count: usize) -> PathBuf {
        let path = std::env::temp_dir().join(format!("octamedic-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        for index in 0..folder_count {
            fs::create_dir_all(path.join(index.to_string())).unwrap();
        }
        return path;
    }

    #[test]
    fn parent_folders_then_files() {
        let temp = temp_folder_with("entries", 0);
        fs::create_dir_all(temp.join("songs")).unwrap();
        fs::create_dir_all(temp.join("Bass")).unwrap();
        fs::write(temp.join("tune.mmd1"), [0; 1843]).unwrap();
        let mut browser = Browser::new();
        browser.open(&temp).unwrap();
        let entries = file_entries(&browser);
        let _ = fs::remove_dir_all(&temp);
        let texts: Vec<&str> = entries.iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "(dir) / Parent Dir",
                "(dir) Bass",
                "(dir) songs",
                "tune.mmd1"
            ]
        );
        let bytes: Vec<Option<u64>> = entries.iter().map(Entry::bytes).collect();
        assert_eq!(bytes, [None, None, None, Some(1843)]);
    }

    #[cfg(not(windows))]
    #[test]
    fn no_parent_at_root() {
        let mut browser = Browser::new();
        browser.open("/").unwrap();
        let entries = file_entries(&browser);
        assert!(entries.iter().all(|entry| entry.text != PARENT_ENTRY));
        let folders = entries.iter().filter(|entry| entry.bytes().is_none());
        assert!(
            folders
                .into_iter()
                .all(|entry| entry.text.starts_with(FOLDER_PREFIX))
        );
    }

    #[test]
    fn disk_usage_text() {
        // a folder that exists, since the projects folder Browser::new starts in may not yet
        let temp = temp_folder_with("disk-usage", 0);
        let mut browser = Browser::new();
        browser.open(&temp).unwrap();
        let usage = disk_usage(&browser);
        let _ = fs::remove_dir_all(&temp);
        let usage = usage.unwrap();
        assert!(usage.starts_with("Disk "), "{usage}");
        assert!(
            usage.contains(" % full (") && usage.ends_with("iB free)"),
            "{usage}"
        );
    }

    #[test]
    fn new_folder_scrolls_to_top() {
        let mut state = state();
        let [first, second] = ["scroll-a", "scroll-b"].map(|name| temp_folder_with(name, 20));
        let mut browser = FileBrowser::new();
        state.browser.open(&first).unwrap();
        browser.update(&mut state);
        browser.scrollers[FILES].first_visible_entry = 3;
        browser.update(&mut state);
        assert_eq!(browser.scrollers[FILES].first_visible_entry, 3);
        state.browser.open(&second).unwrap();
        browser.update(&mut state);
        let _ = [first, second].map(fs::remove_dir_all);
        assert_eq!(browser.scrollers[FILES].first_visible_entry, 0);
    }

    fn render(browser: &mut FileBrowser, state: &mut AppState) {
        let mut screen = Framebuffer::new(640, 256);
        browser.update(state);
        browser.render(
            state,
            SCREEN_AREA,
            &mut Painter::new(&mut screen, &state.palette),
        );
    }

    fn click(browser: &mut FileBrowser, state: &mut AppState, list: usize, line: i32) {
        let x = if list == FILES {
            FILE_LIST[0]
        } else {
            SHORTCUT_LIST[0]
        } + 20;
        let y = SCREEN_AREA.y + LISTS_TOP + ENTRY_OFFSET[1] + line * CHAR_HEIGHT + 3;
        let press = Event::MouseDown {
            pos: Point::new(x, y),
            button: MouseButton::Left,
        };
        assert!(browser.handle_event(state, &press));
        render(browser, state);
    }

    fn click_button(browser: &mut FileBrowser, state: &mut AppState, button: Rect) {
        render(browser, state);
        let area = button.within(SCREEN_AREA);
        let pos = Point::new(area.x + area.w / 2, area.y + area.h / 2);
        for event in [
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
            },
            Event::MouseUp {
                pos,
                button: MouseButton::Left,
            },
        ] {
            browser.handle_event(state, &event);
        }
    }

    #[test]
    fn the_new_button_sits_above_the_file_list_at_its_right() {
        assert!(NEW_BUTTON.bottom() <= LISTS_TOP);
        let [files_x, files_width] = FILE_LIST;
        assert_eq!(NEW_BUTTON.right(), files_x + files_width);
        assert!(NEW_BUTTON.right() < SHORTCUT_LIST[0]);
        let [usage_x, _] = DISK_USAGE;
        let usage_width = text_width(&"Disk 100 % full (999.9 GiB free)");
        assert!(usage_x + usage_width < DELETE_FOLDER_BUTTON.x);
    }

    #[test]
    fn the_buttons_are_in_a_row_with_room_for_their_pictures() {
        let buttons = [
            (DELETE_FOLDER_BUTTON, &DELETE_FOLDER_ICON),
            (DELETE_FILE_BUTTON, &DELETE_FILE_ICON),
            (NEW_BUTTON, &NEW_FOLDER_ICON),
        ];
        for pair in buttons.windows(2) {
            assert!(pair[0].0.right() < pair[1].0.x);
        }
        for (button, icon) in buttons {
            let width = icon.rows[0].len() as i32;
            assert!(icon.rows.iter().all(|row| row.len() as i32 == width));
            assert!(icon.at[0] >= 2 && icon.at[0] + width <= button.w - 2);
            assert!(icon.at[1] >= 2 && icon.at[1] + icon.rows.len() as i32 <= button.h - 2);
        }
    }

    #[test]
    fn new_asks_for_a_name_and_makes_the_folder() {
        let mut state = state();
        let temp = temp_folder_with("new-folder", 0);
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        click_button(&mut browser, &mut state, NEW_BUTTON);
        let mut dialogs = state.take_pending_dialogs();
        assert_eq!(dialogs.len(), 1);
        let mut dialog = dialogs.remove(0);
        let enter = Event::Key {
            key: ggez::input::keyboard::KeyCode::Return,
            mods: ggez::input::keyboard::KeyMods::NONE,
            repeat: false,
        };
        dialog.handle_event(&mut state, &enter);
        assert!(!dialog.is_closed());
        assert!(state.browser.folders().is_empty());
        for character in "Drums".chars() {
            let text = Event::Text {
                character,
                mods: ggez::input::keyboard::KeyMods::NONE,
                repeat: false,
            };
            dialog.handle_event(&mut state, &text);
        }
        dialog.handle_event(&mut state, &enter);
        let made = temp.join("Drums").is_dir();
        let shown = state.browser.folders().to_vec();
        let _ = fs::remove_dir_all(&temp);
        assert!(dialog.is_closed());
        assert!(made);
        assert_eq!(shown, ["Drums"]);
    }

    fn press(dialog: &mut Dialog, state: &mut AppState, key: ggez::input::keyboard::KeyCode) {
        let key = Event::Key {
            key,
            mods: ggez::input::keyboard::KeyMods::NONE,
            repeat: false,
        };
        dialog.handle_event(state, &key);
    }

    #[test]
    fn the_selected_file_is_drawn_inverted() {
        let mut state = state();
        let temp = temp_folder_with("inverted", 0);
        fs::write(temp.join("a"), [0; 10]).unwrap();
        fs::write(temp.join("b"), [0; 10]).unwrap();
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        let mut screen = Framebuffer::new(640, 256);
        let mut draw = |state: &mut AppState| {
            browser.update(state);
            let mut painter = Painter::new(&mut screen, &state.palette);
            browser.render(state, SCREEN_AREA, &mut painter);
            return screen.clone();
        };
        let spot = |line: i32| {
            let x = FILE_LIST[0] + 1 + 1;
            let y = SCREEN_AREA.y + LISTS_TOP + ENTRY_OFFSET[1] + line * CHAR_HEIGHT + 1;
            return (x, y);
        };
        let before = draw(&mut state);
        state.browser.select_file(Some("b".to_owned()));
        let after = draw(&mut state);
        let _ = fs::remove_dir_all(&temp);
        let (x, y) = spot(2);
        assert_ne!(before.pixel(x, y), after.pixel(x, y));
        for line in [0, 1] {
            let (x, y) = spot(line);
            assert_eq!(before.pixel(x, y), after.pixel(x, y));
        }
        let end = FILE_LIST[0] + FILE_LIST[1] - 6;
        assert_eq!(after.pixel(end, y), after.pixel(x, y));
    }

    fn draw_browser(browser: &mut FileBrowser, state: &mut AppState) -> Framebuffer {
        let mut screen = Framebuffer::new(640, 256);
        browser.update(state);
        let mut painter = Painter::new(&mut screen, &state.palette);
        browser.render(state, SCREEN_AREA, &mut painter);
        return screen;
    }

    // the names' part of a line, left of where the sizes start
    fn name_pixels(screen: &Framebuffer, line: i32) -> Vec<Option<[u8; 3]>> {
        let y = SCREEN_AREA.y + LISTS_TOP + ENTRY_OFFSET[1] + line * CHAR_HEIGHT + 3;
        return (FILE_LIST[0] + 2..FILE_LIST[0] + 150)
            .map(|x| screen.pixel(x, y))
            .collect();
    }

    #[test]
    fn names_too_long_to_fit_slide_after_a_pause() {
        let mut state = state();
        let temp = temp_folder_with("sliding", 0);
        let long = "zabcdefghij".repeat(20);
        fs::write(temp.join("a"), [0; 10]).unwrap();
        fs::write(temp.join(&long), [0; 10]).unwrap();
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        state.browser.select_file(Some(long.clone()));
        let start = draw_browser(&mut browser, &mut state);
        browser.marquee_started = Instant::now() - Duration::from_millis(500);
        let waiting = draw_browser(&mut browser, &mut state);
        browser.marquee_started = Instant::now() - Duration::from_millis(2500);
        let sliding = draw_browser(&mut browser, &mut state);
        let _ = fs::remove_dir_all(&temp);
        assert_eq!(name_pixels(&start, 2), name_pixels(&waiting, 2));
        assert_ne!(name_pixels(&start, 2), name_pixels(&sliding, 2));
        // a name that fits stays where it is
        assert_eq!(name_pixels(&start, 1), name_pixels(&sliding, 1));
    }

    #[test]
    fn only_the_selected_name_slides() {
        let mut state = state();
        let temp = temp_folder_with("sliding-selected", 0);
        let long = "zabcdefghij".repeat(20);
        fs::write(temp.join("a"), [0; 10]).unwrap();
        fs::write(temp.join(&long), [0; 10]).unwrap();
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        let start = draw_browser(&mut browser, &mut state);
        browser.marquee_started = Instant::now() - Duration::from_millis(2500);
        let later = draw_browser(&mut browser, &mut state);
        let _ = fs::remove_dir_all(&temp);
        assert_eq!(name_pixels(&start, 2), name_pixels(&later, 2));
    }

    #[test]
    fn sizes_are_shown_in_kib_and_mib() {
        let mut state = state();
        let temp = temp_folder_with("sizes", 0);
        // the same to the tenth of a KiB, so only a rounded size draws them alike
        fs::write(temp.join("a"), vec![0; 2048]).unwrap();
        fs::write(temp.join("b"), vec![0; 2049]).unwrap();
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        let screen = draw_browser(&mut browser, &mut state);
        let _ = fs::remove_dir_all(&temp);
        let size_pixels = |line: i32| {
            let y = SCREEN_AREA.y + LISTS_TOP + ENTRY_OFFSET[1] + line * CHAR_HEIGHT + 3;
            return (FILE_LIST[0] + FILE_LIST[1] - 80..FILE_LIST[0] + FILE_LIST[1])
                .map(|x| screen.pixel(x, y))
                .collect::<Vec<_>>();
        };
        assert_eq!(size_pixels(1), size_pixels(2));
    }

    #[test]
    fn long_names_are_cut_to_fit_a_dialog_line() {
        assert_eq!(fit_line("kick"), "kick");
        let long = "x".repeat(100);
        let fitted = fit_line(&long);
        assert!(fitted.chars().count() <= MAX_NAME_CHARS);
        assert!(fitted.ends_with("..."));
        let exact = "y".repeat(MAX_NAME_CHARS);
        assert_eq!(fit_line(&exact), exact);
        assert!((MAX_NAME_CHARS as i32 + 1) * CHAR_WIDTH + 2 * 8 <= 320);
    }

    #[test]
    fn the_delete_file_button_asks_first_and_deletes_the_selected_file() {
        use ggez::input::keyboard::KeyCode;
        let mut state = state();
        let temp = temp_folder_with("delete-file-button", 0);
        fs::write(temp.join("keep"), []).unwrap();
        fs::write(temp.join("gone"), []).unwrap();
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        click_button(&mut browser, &mut state, DELETE_FILE_BUTTON);
        assert!(state.take_pending_dialogs().is_empty());
        assert_eq!(
            state.notification.as_deref(),
            Some("Select a file to delete first")
        );
        state.browser.select_file(Some("gone".to_owned()));
        click_button(&mut browser, &mut state, DELETE_FILE_BUTTON);
        let mut dialog = state.take_pending_dialogs().remove(0);
        assert!(temp.join("gone").exists());
        press(&mut dialog, &mut state, KeyCode::Escape);
        assert!(temp.join("gone").exists());
        click_button(&mut browser, &mut state, DELETE_FILE_BUTTON);
        let mut dialog = state.take_pending_dialogs().remove(0);
        press(&mut dialog, &mut state, KeyCode::Return);
        let (gone, kept) = (temp.join("gone").exists(), temp.join("keep").exists());
        let _ = fs::remove_dir_all(&temp);
        assert!(!gone && kept);
        assert_eq!(state.browser.files().len(), 1);
    }

    #[test]
    fn the_delete_folder_button_asks_first_and_deletes_the_current_folder() {
        use ggez::input::keyboard::KeyCode;
        let mut state = state();
        let temp = temp_folder_with("delete-folder-button", 0);
        let inner = temp.join("inner");
        fs::create_dir_all(&inner).unwrap();
        fs::write(inner.join("file"), [1]).unwrap();
        state.browser.open(&inner).unwrap();
        let mut browser = FileBrowser::new();
        click_button(&mut browser, &mut state, DELETE_FOLDER_BUTTON);
        let mut dialog = state.take_pending_dialogs().remove(0);
        press(&mut dialog, &mut state, KeyCode::Escape);
        assert!(inner.exists());
        click_button(&mut browser, &mut state, DELETE_FOLDER_BUTTON);
        let mut dialog = state.take_pending_dialogs().remove(0);
        press(&mut dialog, &mut state, KeyCode::Return);
        let (gone, now_in) = (!inner.exists(), state.browser.path().to_path_buf());
        let _ = fs::remove_dir_all(&temp);
        assert!(gone);
        assert_eq!(now_in, temp);
    }

    #[test]
    fn clicking_entries() {
        let mut state = state();
        let temp = temp_folder_with("clicks", 0);
        fs::create_dir_all(temp.join("songs")).unwrap();
        fs::write(temp.join("tune.mmd1"), [0; 10]).unwrap();
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        render(&mut browser, &mut state);
        // parent, songs, tune.mmd1
        click(&mut browser, &mut state, FILES, 1);
        assert_eq!(state.browser.path(), temp.join("songs"));
        click(&mut browser, &mut state, FILES, 0);
        assert_eq!(state.browser.path(), temp);
        click(&mut browser, &mut state, FILES, 2);
        assert_eq!(state.browser.selected_file(), Some("tune.mmd1"));
        // past the last entry
        click(&mut browser, &mut state, FILES, 5);
        assert_eq!(state.browser.path(), temp);
        let first_shortcut = state.browser.shortcuts()[0].path.clone();
        click(&mut browser, &mut state, SHORTCUTS, 0);
        let _ = fs::remove_dir_all(&temp);
        assert_eq!(state.browser.path(), first_shortcut);
    }

    #[test]
    fn wheel_scrolls_the_list_under_the_pointer() {
        let mut state = state();
        let temp = temp_folder_with("wheel", 40);
        state.browser.open(&temp).unwrap();
        let mut browser = FileBrowser::new();
        render(&mut browser, &mut state);
        // two notches towards you
        let notch = Event::Wheel(Wheel {
            pos: Point::new(FILE_LIST[0] + 20, SCREEN_AREA.y + LISTS_TOP + 20),
            delta: [0.0, -1.0],
        });
        for _ in 0..2 {
            assert!(browser.handle_event(&mut state, &notch));
        }
        render(&mut browser, &mut state);
        let _ = fs::remove_dir_all(&temp);
        assert_eq!(browser.scrollers[FILES].first_visible_entry, 2);
        assert_eq!(browser.scrollers[SHORTCUTS].first_visible_entry, 0);
    }
}
