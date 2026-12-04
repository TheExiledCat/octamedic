use rustuition::{
    font::Font,
    gadget::Gadget,
    gadgets::{
        button::{ContentArea, Triangle},
        slider::SliderDirection,
    },
    painter::{Painter, Pen},
    rect::Rect,
    shape::Direction,
};

use crate::{
    app::{
        fonts,
        header::labels::{Words, draw_words, placed},
        midi_devices,
        state::AppState,
    },
    framework::{
        event::Event,
        widgets::{self, Button, SteppedSlider, Textbox},
    },
};

// from the page's top left, measured from OctaMED. The page is two panels: the settings, and under
// them the system exclusive messages, which take the height that's left
// the page is measured for PAL's 120 lines, and stretched to the height it's given: NTSC has fewer
const PAGE_HEIGHT: i32 = 120;
const SETTINGS: Rect = Rect::new(0, 0, 640, 60);
const MESSAGES_TOP: i32 = 60;
const MESSAGES_BOTTOM_MARGIN: i32 = 1;

const NO_MIDI: Rect = Rect::new(55, 2, 58, 11);
const CHANNELS_LEFT: i32 = 113;
const CHANNEL_WIDTH: i32 = 16;
const CHANNEL_HEIGHT: i32 = 11;
const CHANNEL_TOP: i32 = 2;
const CHANNEL_COUNT: i32 = 16;

const PRESET_BOX: Rect = Rect::new(113, 13, 36, 11);
// the arrows are 20 wide and the knob 5
const PRESET_SLIDER: Rect = Rect::new(149, 13, 220, 11);
const PRESET_ARROW: [i32; 2] = [8, 7];
const PRESET_ARROW_WIDTH: i32 = 20;
const PRESET_KNOB: i32 = 5;
const PRESET_MAX: u16 = 127;
const CHANNEL_BOX: Rect = Rect::new(203, 25, 28, 11);

// the controllers' numbers, in two columns of grey text
const NUMBER_COLUMNS: [(Rect, [&str; 6]); 2] = [
    (
        Rect::new(405, 4, 24, 51),
        ["00", "01", "02", "03", "04", "05"],
    ),
    (
        Rect::new(431, 4, 32, 51),
        ["000", "001", "002", "003", "004", "005"],
    ),
];
const NUMBER_ROW: i32 = 8;
// the digits from the box's inside
const NUMBER_TEXT: [i32; 2] = [2, 1];

// the little arrow buttons: one each way for the function, the message and its size
const ARROWS: [(Rect, Direction); 6] = [
    (Rect::new(599, 34, 18, 9), Direction::Left),
    (Rect::new(617, 34, 18, 9), Direction::Right),
    (Rect::new(530, 64, 18, 11), Direction::Left),
    (Rect::new(548, 64, 18, 11), Direction::Right),
    (Rect::new(589, 86, 18, 10), Direction::Left),
    (Rect::new(607, 86, 18, 10), Direction::Right),
];
// the scrollers: a slider with an arrow under each end, the list's with smaller arrows than the
// song list's and the message's smaller still
const SCROLLER_WIDTH: i32 = 20;
const SCROLLER_ARROW_HEIGHT: i32 = 10;
const SCROLLER_MIN_KNOB: i32 = 4;
const FUNCTIONS_ARROW: [i32; 2] = [8, 4];
const MESSAGE_ARROW: [i32; 2] = [6, 3];

const FUNCTIONS: Rect = Rect::new(465, 4, 94, 51);
const FUNCTIONS_SCROLLER: Rect = Rect::new(559, 4, SCROLLER_WIDTH, 51);
// the entry that's picked, from inside the list
const PICKED: Rect = Rect::new(0, 1, 90, 8);

const MESSAGE_TEXT: Rect = Rect::new(36, 64, 382, 51);
const MESSAGE_SCROLLER: Rect = Rect::new(418, 64, SCROLLER_WIDTH, 51);
// the cursor, from inside the text
const MESSAGE_CURSOR: Rect = Rect::new(2, 1, 8, 8);
const MESSAGE_NUMBER_BOX: Rect = Rect::new(494, 64, 36, 11);
const MESSAGE_COUNT_BOX: Rect = Rect::new(580, 64, 36, 11);
const MESSAGE_SIZE_BOX: Rect = Rect::new(537, 86, 52, 10);
const NAME_BOX: Rect = Rect::new(488, 107, 149, 11);

// each word's first pixel from the page's left and its top. OctaMED's # is wider than the font's
// letters and its slash is the interface font's, so those are drawn apart
const LABELS: &[(Font, Words, i32)] = &[
    (fonts::LABEL, &[(7, "MIDI CH:")], 5),
    (
        fonts::LABEL,
        &[(7, "MIDI PRESET"), (88, "#"), (103, ":")],
        16,
    ),
    (fonts::SMALL, &[(378, "LOC.")], 2),
    (fonts::NARROW_LABEL, &[(377, "CTRL")], 8),
    (fonts::NARROW_LABEL, &[(152, "CHANNEL")], 28),
    (fonts::NARROW_LABEL, &[(252, "ALL OFF:")], 39),
    (fonts::LABEL, &[(55, "READ:")], 50),
    (fonts::LABEL, &[(256, "RESET:")], 50),
    (fonts::LABEL, &[(589, "FUNCT:")], 28),
    (fonts::LABEL, &[(447, "MSG"), (475, "#"), (488, ":")], 67),
    (fonts::LABEL, &[(473, "MSG SIZE:")], 89),
    (fonts::LABEL, &[(448, "NAME:")], 110),
];
const SLASH: (&str, [i32; 2]) = ("/", [569, 66]);

// what a button says: the font, and where each word starts from the button's left
struct Lettering {
    font: Font,
    words: Words,
}

const fn letters(font: Font, words: Words) -> Lettering {
    return Lettering { font, words };
}

// with whether they're pressed in and what clicking one does. Most of them don't do anything yet
static BUTTONS: &[(Rect, Lettering, bool, Option<fn(&mut AppState)>)] = &[
    (
        Rect::new(4, 24, 91, 12),
        letters(fonts::PANEL, &[(6, "MIDI"), (37, "ACTIVE")]),
        false,
        Some(midi_devices::open_output_dialog),
    ),
    (
        Rect::new(95, 24, 54, 12),
        letters(fonts::PANEL, &[(6, "INPUT")]),
        false,
        Some(midi_devices::open_input_dialog),
    ),
    (
        Rect::new(231, 25, 58, 11),
        letters(fonts::NARROW_LABEL, &[(4, "SEND"), (35, "OUT")]),
        false,
        None,
    ),
    (
        Rect::new(289, 25, 86, 11),
        letters(fonts::NARROW_LABEL, &[(6, "SUPPR."), (47, "N.OFF")]),
        false,
        None,
    ),
    (
        Rect::new(376, 14, 28, 11),
        letters(fonts::LABEL, &[(6, "ON")]),
        false,
        None,
    ),
    (
        Rect::new(376, 25, 28, 11),
        letters(fonts::LABEL, &[(4, "OFF")]),
        false,
        None,
    ),
    (
        Rect::new(4, 36, 86, 11),
        letters(fonts::LABEL, &[(10, "SEND"), (48, "SYNC")]),
        false,
        None,
    ),
    (
        Rect::new(90, 36, 74, 11),
        letters(fonts::LABEL, &[(8, "EXT"), (37, "SYNC")]),
        false,
        None,
    ),
    (
        Rect::new(164, 36, 84, 11),
        letters(fonts::NARROW_LABEL, &[(6, "ACT."), (33, "SENSING")]),
        true,
        None,
    ),
    (
        Rect::new(298, 36, 58, 11),
        letters(fonts::NARROW_LABEL, &[(5, "$BX7B00")]),
        false,
        None,
    ),
    (
        Rect::new(356, 36, 48, 11),
        letters(fonts::NARROW_LABEL, &[(5, "N.OFF:S")]),
        true,
        None,
    ),
    (
        Rect::new(90, 47, 74, 11),
        letters(fonts::LABEL, &[(15, "KEY-UP")]),
        false,
        None,
    ),
    (
        Rect::new(164, 47, 84, 11),
        letters(fonts::LABEL, &[(19, "VOLUME")]),
        false,
        None,
    ),
    (
        Rect::new(298, 47, 58, 11),
        letters(fonts::LABEL, &[(4, "PB+PRES")]),
        false,
        None,
    ),
    (
        Rect::new(356, 47, 48, 11),
        letters(fonts::NARROW_LABEL, &[(15, "$FF")]),
        false,
        None,
    ),
    (
        Rect::new(581, 4, 54, 11),
        letters(fonts::LABEL, &[(7, "ACTIVE")]),
        true,
        None,
    ),
    (
        Rect::new(581, 15, 54, 11),
        letters(fonts::LABEL, &[(10, "RESET")]),
        false,
        None,
    ),
    (
        Rect::new(581, 34, 18, 9),
        letters(fonts::LABEL, &[(6, "N")]),
        false,
        None,
    ),
    (
        Rect::new(581, 44, 27, 11),
        letters(fonts::NARROW_LABEL, &[(3, "NEW")]),
        false,
        None,
    ),
    (
        Rect::new(608, 44, 27, 11),
        letters(fonts::NARROW_LABEL, &[(5, "DEL")]),
        false,
        None,
    ),
    (
        Rect::new(438, 75, 50, 11),
        letters(fonts::LABEL, &[(13, "NEW")]),
        false,
        None,
    ),
    (
        Rect::new(488, 75, 50, 11),
        letters(fonts::LABEL, &[(5, "N.HERE")]),
        false,
        None,
    ),
    (
        Rect::new(538, 75, 50, 11),
        letters(fonts::LABEL, &[(15, "DEL")]),
        false,
        None,
    ),
    (
        Rect::new(588, 75, 52, 11),
        letters(fonts::LABEL, &[(8, "CLEAR")]),
        false,
        None,
    ),
    (
        Rect::new(438, 97, 50, 11),
        letters(fonts::LABEL, &[(10, "CAPT.")]),
        false,
        None,
    ),
    (
        Rect::new(488, 97, 50, 11),
        letters(fonts::LABEL, &[(10, "SEND")]),
        false,
        None,
    ),
    (
        Rect::new(538, 97, 102, 11),
        letters(fonts::NARROW_LABEL, &[(5, "AUTO-TERMINATE")]),
        true,
        None,
    ),
];

// where things go when the page is stretched to `height` lines. Both edges of a rectangle are
// stretched, so what touches stays touching, and one that has text in it keeps the lines the text
// needs, so nothing is ever cut off
#[derive(Clone, Copy)]
struct Fit {
    height: i32,
}

impl Fit {
    fn y(self, y: i32) -> i32 {
        return (y * self.height + PAGE_HEIGHT / 2) / PAGE_HEIGHT;
    }

    // `smallest` is the fewest lines it may have
    fn rect(self, rect: Rect, smallest: i32) -> Rect {
        let top = self.y(rect.y);
        let lines = (self.y(rect.bottom()) - top).max(smallest.min(rect.h));
        return Rect::new(rect.x, top, rect.w, lines);
    }

    // 5 lines of lettering fit in 9, with the button's frame
    fn button(self, rect: Rect) -> Rect {
        return self.rect(rect, if rect.h > 10 { rect.h - 2 } else { 9 });
    }

    // 8 lines of digits fit in 10, with the box's frame
    fn field(self, rect: Rect) -> Rect {
        return self.rect(rect, 10);
    }

    // as big as it was, for what has a list of lines in it
    fn kept(self, rect: Rect) -> Rect {
        return self.rect(rect, rect.h);
    }

    fn free(self, rect: Rect) -> Rect {
        return self.rect(rect, 0);
    }
}

// a scroller with nothing to scroll: the list's is for a long list so its knob is as small as it
// gets, and the message's, for a short one, fills its track
struct Scroller {
    slider: SteppedSlider,
    long: bool,
}

impl Scroller {
    fn new(arrow: [i32; 2], long: bool) -> Self {
        let slider = SteppedSlider::new(
            SliderDirection::Vertical,
            0,
            0,
            arrow,
            SCROLLER_ARROW_HEIGHT,
        );
        return Self { slider, long };
    }

    fn update(&mut self, state: &mut AppState) {
        self.slider.update(state, 0);
    }

    fn render(&mut self, state: &AppState, area: Rect, painter: &mut Painter) {
        let track = area.h - 2 * SCROLLER_ARROW_HEIGHT - 2;
        let knob = if self.long { SCROLLER_MIN_KNOB } else { track };
        self.slider.set_handle(Some(knob));
        self.slider.render(state, area, painter);
    }
}

// which of BUTTONS they are
const MIDI_ACTIVE: usize = 0;
const INPUT: usize = 1;

pub struct Midi {
    channels: Vec<(Button, Rect)>,
    buttons: Vec<(Button, Rect)>,
    arrows: Vec<(Button, Rect)>,
    // the preset, channel and message number, the message's size and its name
    boxes: [(Textbox, Rect); 5],
    preset: SteppedSlider,
    functions: Scroller,
    messages: Scroller,
}

impl Midi {
    pub fn new() -> Self {
        let channel = |text: String, rect: Rect, pressed: bool| {
            // two digits only fit in the small font
            let two_digits = text.len() == 2 && text.chars().all(|c| c.is_ascii_digit());
            let font = if two_digits {
                fonts::SMALL
            } else {
                fonts::LABEL
            };
            let mut button = Button::new(text).font(font).enabled(false);
            button.set_toggled(pressed);
            return (button, rect);
        };
        let numbered = (1..=CHANNEL_COUNT).map(|number| {
            let x = CHANNELS_LEFT + (number - 1) * CHANNEL_WIDTH;
            let rect = Rect::new(x, CHANNEL_TOP, CHANNEL_WIDTH, CHANNEL_HEIGHT);
            return channel(number.to_string(), rect, false);
        });
        let channels = std::iter::once(channel("NO MIDI".to_owned(), NO_MIDI, true))
            .chain(numbered)
            .collect();
        let buttons = BUTTONS
            .iter()
            .map(|(rect, lettering, pressed, action)| {
                let mut button = Button::new(lettered(lettering)).enabled(action.is_some());
                if let Some(action) = *action {
                    button = button.on_click(move |state, _| action(state));
                }
                button.set_toggled(*pressed);
                return (button, *rect);
            })
            .collect();
        let arrows = ARROWS
            .into_iter()
            .map(|(rect, direction)| {
                let button = Button::new(Triangle::arrow(direction)).enabled(false);
                return (button, rect);
            })
            .collect();
        let field = |text: &str, rect: Rect| {
            let mut field = widgets::textbox()
                .font(fonts::INTERFACE)
                .padding(0)
                .sunken();
            field.set_text(text);
            field.set_enabled(false);
            return (field, rect);
        };
        return Self {
            channels,
            buttons,
            arrows,
            boxes: [
                field("0", PRESET_BOX),
                field("0", CHANNEL_BOX),
                field("0", MESSAGE_NUMBER_BOX),
                field("0", MESSAGE_SIZE_BOX),
                field("", NAME_BOX),
            ],
            preset: SteppedSlider::new(
                SliderDirection::Horizontal,
                0,
                PRESET_MAX,
                PRESET_ARROW,
                PRESET_ARROW_WIDTH,
            )
            .fixed_handle(PRESET_KNOB),
            functions: Scroller::new(FUNCTIONS_ARROW, true),
            messages: Scroller::new(MESSAGE_ARROW, false),
        };
    }

    fn draw(&mut self, state: &AppState, area: Rect, painter: &mut Painter) {
        let fit = Fit { height: area.h };
        painter.fill(area, Pen::FILL);
        painter.frame(fit.free(SETTINGS).within(area), 1);
        let top = fit.y(MESSAGES_TOP);
        let height = (area.h - top - MESSAGES_BOTTOM_MARGIN).max(0);
        painter.frame(Rect::new(0, top, area.w, height).within(area), 1);

        for &(font, words, y) in LABELS {
            let origin = [area.x, area.y + fit.y(y)];
            draw_words(painter, font, origin, words, Pen::BACKGROUND);
        }
        let (slash, [x, y]) = SLASH;
        let (x, y) = (area.x + x, area.y + fit.y(y));
        painter.text_in_font(x, y, slash, Pen::BACKGROUND, fonts::INTERFACE);

        let all = self.channels.iter_mut();
        for (button, rect) in all.chain(&mut self.buttons).chain(&mut self.arrows) {
            button.render(state, fit.button(*rect).within(area), painter);
        }
        for (field, rect) in &mut self.boxes {
            field.render(state, fit.field(*rect).within(area), painter);
        }
        let slider = fit.button(PRESET_SLIDER).within(area);
        self.preset.render(state, slider, painter);

        for (rect, numbers) in NUMBER_COLUMNS {
            let inside = painter.frame_inverted(fit.kept(rect).within(area), 1);
            for (row, number) in numbers.into_iter().enumerate() {
                let [x, y] = NUMBER_TEXT;
                let y = inside.y + y + row as i32 * NUMBER_ROW;
                painter.text(inside.x + x, y, number, Pen::SHADOW);
            }
        }
        let functions = painter.frame_inverted(fit.kept(FUNCTIONS).within(area), 1);
        painter.fill(PICKED.within(functions), Pen::SHINE);
        let scroller = fit.kept(FUNCTIONS_SCROLLER).within(area);
        self.functions.render(state, scroller, painter);

        let text = painter.frame_inverted(fit.free(MESSAGE_TEXT).within(area), 1);
        painter.fill(MESSAGE_CURSOR.within(text), Pen::SHINE);
        let scroller = fit.free(MESSAGE_SCROLLER).within(area);
        self.messages.render(state, scroller, painter);
        let count = painter.frame_inverted(fit.field(MESSAGE_COUNT_BOX).within(area), 1);
        painter.text_in_font(
            count.x,
            count.y + 1,
            "0000",
            Pen::BACKGROUND,
            fonts::INTERFACE,
        );
    }
}

// the words a button says, over its face
fn lettered(lettering: &'static Lettering) -> impl Fn(ContentArea, Pen, &mut Painter) {
    return placed(lettering.font, lettering.words);
}

impl Gadget<AppState, Event> for Midi {
    fn handle_event(&mut self, state: &mut AppState, event: &Event) -> bool {
        return self
            .buttons
            .iter_mut()
            .any(|(button, _)| button.handle_event(state, event));
    }

    fn update(&mut self, state: &mut AppState) {
        // pressed in while there's a port, like OctaMED's
        self.buttons[INPUT].0.set_toggled(state.midi_input_active());
        let output = state.midi_output_device().is_some();
        self.buttons[MIDI_ACTIVE].0.set_toggled(output);
        self.preset.update(state, 0);
        self.functions.update(state);
        self.messages.update(state);
    }

    fn render(&mut self, state: &AppState, area: Rect, painter: &mut Painter) {
        self.draw(state, area, painter);
    }
}

#[cfg(test)]
mod tests {
    use octamedic_core::{data::project::OctamedicProject, engine::handle::EngineHandle};
    use rustuition::target::Framebuffer;

    use super::*;

    const PAGE: Rect = Rect::new(0, 0, 640, 120);

    fn every_button() -> Vec<Rect> {
        let page = Midi::new();
        let all = page
            .channels
            .iter()
            .chain(&page.buttons)
            .chain(&page.arrows);
        return all.map(|(_, rect)| *rect).collect();
    }

    fn render(area: Rect) -> Framebuffer {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        // taller than any area, to see what's drawn past it
        let mut screen = Framebuffer::new(640, 200);
        let mut page = Midi::new();
        page.update(&mut state);
        page.render(&state, area, &mut Painter::new(&mut screen, &state.palette));
        return screen;
    }

    #[test]
    fn buttons_fit_and_dont_overlap() {
        let rects = every_button();
        // NO MIDI and 16 channels, then everything else
        assert_eq!(rects.len(), 17 + BUTTONS.len() + ARROWS.len());
        for (index, rect) in rects.iter().enumerate() {
            assert_eq!(rect.intersection(PAGE), *rect, "{rect:?}");
            for other in &rects[index + 1..] {
                let shared = rect.intersection(*other);
                assert!(shared.w <= 0 || shared.h <= 0, "{rect:?} and {other:?}");
            }
        }
    }

    #[test]
    fn the_buttons_that_are_pressed_in() {
        let page = Midi::new();
        let all = page.channels.iter().chain(&page.buttons);
        let pressed: Vec<Rect> = all
            .filter(|(button, _)| button.is_toggled())
            .map(|(_, rect)| *rect)
            .collect();
        // NO MIDI, ACT.SENSING, N.OFF:S, ACTIVE and AUTO-TERMINATE
        assert_eq!(
            pressed,
            [
                NO_MIDI,
                Rect::new(164, 36, 84, 11),
                Rect::new(356, 36, 48, 11),
                Rect::new(581, 4, 54, 11),
                Rect::new(538, 97, 102, 11),
            ]
        );
    }

    #[test]
    fn the_label_fonts_have_what_the_page_says() {
        for c in "9#$-".chars() {
            let glyph = fonts::LABEL.glyph(c);
            assert!(glyph.is_some_and(|glyph| glyph.ink() != 0), "{c}");
        }
        assert!(
            fonts::NARROW_LABEL
                .glyph('$')
                .is_some_and(|glyph| glyph.ink() != 0)
        );
        // everything any label or button on the page says
        let mut said = String::new();
        for (_, words, _) in LABELS {
            said.extend(words.iter().map(|(_, word)| *word));
        }
        for (_, lettering, _, _) in BUTTONS {
            said.extend(lettering.words.iter().map(|(_, word)| *word));
        }
        for c in said.chars().filter(|c| *c != ' ') {
            let missing = !fonts::LABEL.glyph(c).is_some()
                && !fonts::NARROW_LABEL.glyph(c).is_some()
                && !fonts::PANEL.glyph(c).is_some()
                && !fonts::SMALL.glyph(c).is_some();
            assert!(!missing, "{c}");
        }
    }

    #[test]
    fn only_the_port_buttons_are_hooked_up() {
        let page = Midi::new();
        let enabled: Vec<usize> = (0..page.buttons.len())
            .filter(|&index| page.buttons[index].0.is_enabled())
            .collect();
        assert_eq!(enabled, [MIDI_ACTIVE, INPUT]);
        let rest = page.channels.iter().chain(&page.arrows);
        assert!(rest.into_iter().all(|(button, _)| !button.is_enabled()));
        // the indexes are the buttons they say
        let says =
            |index: usize, word: &str| BUTTONS[index].1.words.iter().any(|&(_, said)| said == word);
        assert!(says(MIDI_ACTIVE, "ACTIVE") && says(INPUT, "INPUT"));
    }

    fn click(page: &mut Midi, state: &mut AppState, button: usize) {
        use rustuition::rect::Point;

        use crate::framework::event::MouseButton;

        // drawn once, so the button knows where it is
        let area = Rect::new(0, 77, 640, 120);
        let mut screen = rustuition::target::Framebuffer::new(640, 200);
        page.render(state, area, &mut Painter::new(&mut screen, &state.palette));
        let rect = Fit { height: 120 }.button(BUTTONS[button].0).within(area);
        let pos = Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2);
        let left = MouseButton::Left;
        page.handle_event(state, &Event::MouseDown { pos, button: left });
        page.handle_event(state, &Event::MouseUp { pos, button: left });
        page.update(state);
    }

    #[test]
    fn the_port_buttons_open_their_dialogs() {
        for button in [INPUT, MIDI_ACTIVE] {
            let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
            let mut page = Midi::new();
            click(&mut page, &mut state, button);
            assert_eq!(state.take_pending_dialogs().len(), 1);
        }
    }

    #[test]
    fn the_others_open_nothing() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut page = Midi::new();
        // SEND SYNC, which isn't hooked up
        click(&mut page, &mut state, 6);
        assert!(state.take_pending_dialogs().is_empty());
    }

    #[test]
    fn the_buttons_are_pressed_in_while_there_is_a_port() {
        let mut state = AppState::new(OctamedicProject::new(), EngineHandle::disconnected());
        let mut page = Midi::new();
        page.update(&mut state);
        assert!(!page.buttons[MIDI_ACTIVE].0.is_toggled());
        assert!(!page.buttons[INPUT].0.is_toggled());
        state.set_midi_output_device(Some("Synth".to_owned()));
        page.update(&mut state);
        assert!(page.buttons[MIDI_ACTIVE].0.is_toggled());
        state.set_midi_output_device(None);
        page.update(&mut state);
        assert!(!page.buttons[MIDI_ACTIVE].0.is_toggled());
    }

    // the page as it's drawn for a main area `height` lines tall: the buttons and arrows, then the
    // text boxes
    fn stretched(height: i32) -> (Vec<Rect>, Vec<Rect>) {
        let page = Midi::new();
        let fit = Fit { height };
        let all = page
            .channels
            .iter()
            .chain(&page.buttons)
            .chain(&page.arrows);
        let buttons = all.map(|(_, rect)| fit.button(*rect)).collect();
        let fields = page
            .boxes
            .iter()
            .map(|(_, rect)| fit.field(*rect))
            .collect();
        return (buttons, fields);
    }

    #[test]
    fn pal_isnt_stretched() {
        let page = Midi::new();
        let fit = Fit {
            height: PAGE_HEIGHT,
        };
        let all = page
            .channels
            .iter()
            .chain(&page.buttons)
            .chain(&page.arrows);
        let boxes = page.boxes.iter().map(|(_, rect)| rect);
        for rect in all.map(|(_, rect)| rect).chain(boxes) {
            assert_eq!(fit.free(*rect), *rect);
            assert_eq!(fit.button(*rect), *rect);
        }
        for rect in [MESSAGE_TEXT, FUNCTIONS, SETTINGS] {
            assert_eq!(fit.free(rect), rect);
        }
    }

    #[test]
    fn stretched_to_ntsc_everything_is_inside_and_has_room_for_its_text() {
        // the main area under NTSC's 200 lines, with the info row kept
        for height in [113, 110] {
            let (buttons, fields) = stretched(height);
            for rect in buttons.iter().chain(&fields) {
                // the last row of the page is the panel's own bottom edge
                assert!(
                    rect.y >= 0 && rect.bottom() <= height - 2,
                    "{height}: {rect:?}"
                );
            }
            // lettering is 5 lines, with a frame above and below and room for the letters' tops
            assert!(buttons.iter().all(|rect| rect.h >= 9), "{height}");
            // digits are 8 lines with a frame
            assert!(fields.iter().all(|rect| rect.h >= 10), "{height}");
            // rows still follow each other, and only touch where they already did
            for (index, rect) in buttons.iter().enumerate() {
                for other in &buttons[index + 1..] {
                    let shared = rect.intersection(*other);
                    assert!(
                        shared.w <= 0 || shared.h <= 2,
                        "{height}: {rect:?} {other:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn nothing_is_drawn_past_the_area_or_cut_off_inside_it() {
        // PAL's main area and NTSC's
        for height in [120, 113] {
            let area = Rect::new(0, 77, 640, height);
            let screen = render(area);
            let below = (area.bottom()..200).flat_map(|y| (0..640).map(move |x| (x, y)));
            let drawn: Vec<(i32, i32)> = below
                .filter(|&(x, y)| screen.pixel(x, y) != Some([0, 0, 0]))
                .collect();
            assert!(drawn.is_empty(), "{height}: {drawn:?}");
            assert_ne!(screen.pixel(300, area.y + 2), Some([0, 0, 0]), "{height}");
            // the lower panel's bottom edge is in the page's last rows, not cut off
            let edge = screen.pixel(100, area.bottom() - 2);
            assert_eq!(edge, Some([0x66, 0x66, 0x77]), "{height}");
        }
    }

    #[test]
    fn the_labels_are_where_octamed_has_them() {
        let screen = render(Rect::new(0, 77, 640, 120));
        let black = |x: i32, y: i32| screen.pixel(x, 77 + y) == Some([0, 0, 0]);
        // the first letter of MIDI CH: and the left of the slash after MSG #
        assert!((5..10).any(|y| black(7, y)));
        assert!((569..577).any(|x| black(x, 69)));
    }
}
