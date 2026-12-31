use rustuition::{
    gadgets::{button, dialog, link, reorderable_list, slider, stepped_slider, textbox},
    palette::Pen,
};

use crate::{
    app::{pens, state::AppState},
    framework::event::Event,
};

pub mod audio_view;
pub mod symbols;
pub mod toggle_group;

pub use toggle_group::ToggleGroup;

// rustuition's gadgets with the app's state filled in, so handlers know what they get
pub type Button = button::Button<AppState, Event>;
pub type Dialog = dialog::Dialog<AppState, Event>;
pub type DialogFields<'a> = dialog::DialogFields<'a, AppState, Event>;
pub type Link = link::Link<AppState>;
pub type Slider = slider::Slider<AppState, Event>;
pub type SteppedSlider = stepped_slider::SteppedSlider<AppState, Event>;
pub type Textbox = textbox::Textbox<AppState, Event>;
pub type ReorderableList = reorderable_list::ReorderableList<AppState, Event>;

/// A text box the way OctaMED draws them: the cursor and selection in pink, and the text over
/// them in pink and white mixed, which is blush.
pub fn textbox() -> Textbox {
    return Textbox::new()
        .pens(Pen::BACKGROUND, Pen::SHINE, pens::PINK, pens::PINK)
        .mix_pens();
}

/// Keeps clicking while held, its `update` has to run before `clicked`.
pub fn repeating(button: Button) -> Button {
    return button.repeat(
        button::DEFAULT_REPEAT_DELAY,
        button::DEFAULT_REPEAT_INTERVAL,
    );
}
