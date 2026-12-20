use crate::{
    clickable::{Click, Clickable},
    event::{MouseButton, PointerEvent},
    gadget::Gadget,
    gadgets::dialog::DialogComponent,
    painter::{CHAR_HEIGHT, Painter, Pen, text_width},
    rect::Rect,
    target::Rgba,
};

/// What a link calls when it's clicked.
pub trait LinkHandler<S>: FnMut(&mut S) + 'static {}

impl<S, F: FnMut(&mut S) + 'static> LinkHandler<S> for F {}

/// Text that underlines and turns blue under the pointer, and clicks when the left button is
/// pressed on it. What a click does is up to the app, rustuition never opens anything itself.
pub struct Link<S> {
    text: String,
    clickable: Clickable,
    on_click: Option<Box<dyn LinkHandler<S>>>,
    pen: Pen,
    hover_color: Rgba,
    area: Rect,
}

impl<S> Link<S> {
    /// A link showing `text`, in the background pen until the pointer's on it.
    pub fn new(text: impl Into<String>) -> Self {
        return Self {
            text: text.into(),
            clickable: Clickable::default(),
            on_click: None,
            pen: Pen::BACKGROUND,
            hover_color: Self::HOVER_COLOR,
            area: Rect::default(),
        };
    }

    /// Runs `handler` on a left click.
    pub fn on_click(mut self, handler: impl LinkHandler<S>) -> Self {
        self.on_click = Some(Box::new(handler));
        return self;
    }

    /// Draws the text in `pen` when the pointer's not on it.
    pub fn pen(mut self, pen: Pen) -> Self {
        self.pen = pen;
        return self;
    }

    /// Draws the text in `color` when the pointer's on it.
    pub fn hover_color(mut self, color: Rgba) -> Self {
        self.hover_color = color;
        return self;
    }

    /// Whether the pointer was on it at the last event.
    pub fn is_hovered(&self) -> bool {
        return self.clickable.is_hovered();
    }

    const HOVER_COLOR: Rgba = Rgba::rgb(64, 128, 255);

    fn text_area(&self, area: Rect) -> Rect {
        let width = text_width(&self.text).min(area.w);
        return Rect::new(area.x, area.y, width, CHAR_HEIGHT);
    }
}

impl<S, E: PointerEvent> Gadget<S, E> for Link<S> {
    fn handle_event(&mut self, state: &mut S, event: &E) -> bool {
        let click = self.clickable.handle(event);
        if let Click::Clicked {
            button: MouseButton::Left,
            ..
        } = click
        {
            if let Some(handler) = &mut self.on_click {
                handler(state);
            }
        }
        return click.handled();
    }

    fn render(&mut self, _state: &S, area: Rect, painter: &mut Painter) {
        let text = self.text_area(area);
        self.area = text;
        self.clickable.set_area(text);
        painter.clipped(area, |painter| {
            if self.clickable.is_hovered() {
                painter.text_colored(text.x, text.y, &self.text, self.hover_color);
                let underline = Rect::new(text.x, text.bottom() - 1, text.w, 1);
                painter.fill_color(underline, self.hover_color);
            } else {
                painter.text(text.x, text.y, &self.text, self.pen);
            }
        });
    }
}

impl<S, E: PointerEvent> DialogComponent<S, E> for Link<S> {
    fn height(&self) -> i32 {
        return CHAR_HEIGHT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{event::MouseEvent, rect::Point};

    type Clicks = u32;

    fn link() -> Link<Clicks> {
        let mut link = Link::new("github").on_click(|clicks: &mut Clicks| *clicks += 1);
        let text = link.text_area(Rect::new(10, 10, 100, 20));
        link.area = text;
        link.clickable.set_area(text);
        return link;
    }

    fn mouse_move(x: i32, y: i32) -> MouseEvent {
        return MouseEvent::Move {
            pos: Point::new(x, y),
        };
    }

    fn press(x: i32, y: i32, button: MouseButton) -> MouseEvent {
        return MouseEvent::Down {
            pos: Point::new(x, y),
            button,
        };
    }

    #[test]
    fn hovered_only_while_the_pointer_is_on_the_text() {
        let mut link = link();
        let mut clicks = 0;
        assert!(!link.is_hovered());
        link.handle_event(&mut clicks, &mouse_move(12, 12));
        assert!(link.is_hovered());
        link.handle_event(&mut clicks, &mouse_move(90, 12));
        assert!(!link.is_hovered());
        link.handle_event(&mut clicks, &mouse_move(12, 25));
        assert!(!link.is_hovered());
    }

    #[test]
    fn a_left_click_on_it_runs_the_handler() {
        let mut link = link();
        let mut clicks = 0;
        assert!(link.handle_event(&mut clicks, &press(12, 12, MouseButton::Left)));
        assert_eq!(clicks, 1);
    }

    #[test]
    fn other_buttons_and_clicks_beside_it_do_nothing() {
        let mut link = link();
        let mut clicks = 0;
        link.handle_event(&mut clicks, &press(12, 12, MouseButton::Right));
        assert!(!link.handle_event(&mut clicks, &press(90, 12, MouseButton::Left)));
        assert_eq!(clicks, 0);
    }

    #[test]
    fn it_is_as_wide_as_its_text() {
        let link = link();
        assert_eq!(
            link.area,
            Rect::new(10, 10, text_width("github"), CHAR_HEIGHT)
        );
    }
}
