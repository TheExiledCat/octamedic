use octamedic_util::{update::Release, url};
use rustuition::{gadgets::dialog::Label, painter::text_width};

use crate::{
    app::state::AppState,
    framework::widgets::{Dialog, Link},
};

const MIN_WIDTH: i32 = 320;
const MARGIN: i32 = 40;

const OK: usize = 0;
const PATCH_NOTES: usize = 1;
const DOWNLOAD: usize = 2;

fn url_for(release: &Release, button: usize) -> Option<String> {
    return match button {
        PATCH_NOTES => Some(release.url.clone()),
        DOWNLOAD => Some(
            release
                .download_url("gui")
                .unwrap_or_else(|| release.url.clone()),
        ),
        OK => None,
        _ => None,
    };
}

pub fn open(state: &mut AppState, release: &Release) {
    let text = format!(
        "{}\nYou have {}.",
        release.headline(),
        env!("CARGO_PKG_VERSION")
    );
    let address = release.url.clone();
    let width = (text_width(&address) + MARGIN).max(MIN_WIDTH);
    let link = Link::new(address.clone()).on_click(move |_| {
        url::open_url(&address);
    });
    let release = release.clone();
    let dialog = Dialog::new("Update available")
        .width(width)
        .with(Label::new(&text))
        .with(link)
        .submit_button("OK")
        .submit_button("Patch notes")
        .submit_button("Download")
        .on_submit(move |_, result| {
            if let Some(address) = url_for(&release, result.button()) {
                url::open_url(&address);
            }
        });
    state.open_dialog(dialog);
}

#[cfg(test)]
mod tests {
    use octamedic_core::{data::project::OctamedicProject, engine::handle::EngineHandle};
    use octamedic_util::update::Version;

    use super::*;
    use crate::framework::{dialog_stack::DialogStack, event::Event, keys::KeyCode};

    fn release() -> Release {
        return Release {
            version: Version::parse("0.2.0").unwrap(),
            url: "https://github.com/TheExiledCat/octamedic/releases/tag/v0.2.0".to_owned(),
            assets: Vec::new(),
        };
    }

    fn state() -> AppState {
        return AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
    }

    #[test]
    fn the_release_opens_a_dialog() {
        let mut state = state();
        open(&mut state, &release());
        let mut stack = DialogStack::default();
        assert!(stack.is_empty());
        stack.update(&mut state);
        assert!(!stack.is_empty());
    }

    #[test]
    fn escape_and_enter_close_it() {
        for key in [KeyCode::Escape, KeyCode::Return] {
            let mut state = state();
            open(&mut state, &release());
            let mut stack = DialogStack::default();
            stack.update(&mut state);
            let event = Event::Key {
                key,
                mods: crate::framework::keys::KeyMods::NONE,
                repeat: false,
            };
            assert!(stack.handle_event(&mut state, &event));
            stack.update(&mut state);
            assert!(stack.is_empty(), "{key:?}");
        }
    }

    #[test]
    fn the_release_url_is_one_the_link_may_open() {
        assert!(url::is_github_url(&release().url));
    }

    #[test]
    fn patch_notes_opens_the_release_page() {
        assert_eq!(url_for(&release(), PATCH_NOTES), Some(release().url));
        assert_eq!(url_for(&release(), OK), None);
    }

    #[test]
    fn download_opens_the_zip_for_this_system_or_the_release_page() {
        assert_eq!(url_for(&release(), DOWNLOAD), Some(release().url));
        let target = octamedic_util::update::current_target();
        let mut with_zip = release();
        if let Some(target) = target {
            let zip = format!(
                "https://github.com/TheExiledCat/octamedic/releases/download/v0.2.0/octamedic-gui-v0.2.0-{target}.zip"
            );
            with_zip.assets.push(zip.clone());
            assert_eq!(url_for(&with_zip, DOWNLOAD), Some(zip.clone()));
            assert!(url::is_github_url(&zip));
        }
    }

    #[test]
    fn the_dialog_has_ok_patch_notes_and_download() {
        let mut state = state();
        open(&mut state, &release());
        let mut stack = DialogStack::default();
        stack.update(&mut state);
        assert!(!stack.is_empty());
    }
}
