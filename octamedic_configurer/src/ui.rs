use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line as Text, Span},
    widgets::{Block, Clear, Paragraph, Wrap},
};

use crate::app::{
    App, ConfirmDialog, HitAreas, HitTarget, InputMode, ListItem, ListLine, Picker, Question,
    StatusTone, TextEdit, keep_visible,
};

const LABEL_WIDTH: usize = 22;
const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;

const START_LABEL: &str = "[R] Start OctaMEDIC";
const FOLDER_LABEL: &str = "[O] Open settings folder";

fn selected_style() -> Style {
    return Style::new().add_modifier(Modifier::REVERSED);
}

fn grey() -> Style {
    return Style::new().fg(Color::DarkGray);
}

pub fn draw(frame: &mut Frame, app: &mut App) -> HitAreas {
    let mut hits = HitAreas::new();
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!("Please make this window at least {MIN_WIDTH} by {MIN_HEIGHT}.");
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
        return hits;
    }
    let mut block = Block::bordered()
        .border_style(Style::new().fg(Color::Cyan))
        .title(Text::styled(
            " OctaMEDIC Configurer ",
            Style::new().add_modifier(Modifier::BOLD),
        ));
    if app.dirty() {
        block = block.title(
            Text::styled(" unsaved changes ", Style::new().fg(Color::Yellow)).right_aligned(),
        );
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [note, buttons, folder, list, help, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(3),
        Constraint::Length(1),
    ])
    .areas(inner);

    let warning = Style::new().fg(Color::Yellow);
    frame.render_widget(
        Paragraph::new(" Close OctaMEDIC before changing settings.").style(warning),
        note,
    );
    draw_buttons(frame, app, buttons, &mut hits);
    let folder_text = match app.folder() {
        Some(folder) => format!(" Settings folder: {}", folder.display()),
        None => " Settings folder: not found".to_owned(),
    };
    frame.render_widget(
        Paragraph::new(truncate(&folder_text, folder.width as usize)),
        folder,
    );
    draw_list(frame, app, list, &mut hits);

    let (text, style) = match &app.status {
        Some(status) if status.tone == StatusTone::Good => {
            (status.text.clone(), Style::new().fg(Color::Green))
        }
        Some(status) => (status.text.clone(), Style::new().fg(Color::Red)),
        None => (app.help(), Style::new()),
    };
    frame.render_widget(
        Paragraph::new(format!(" {text}"))
            .style(style)
            .wrap(Wrap { trim: false }),
        help,
    );
    let hint = match &app.mode {
        InputMode::Browse => " Arrows move | Enter change | S save | R start | O folder | Q quit",
        InputMode::Pick(_) => " Up/Down choose | Enter pick | Esc cancel",
        InputMode::Edit(edit) if edit.number => {
            " Type a number | Up/Down change by 1 | Enter ok | Esc cancel"
        }
        InputMode::Edit(_) => " Type the new text | Enter ok | Esc cancel",
        InputMode::Confirm(_) => " Left/Right choose | Enter ok | Esc cancel",
    };
    frame.render_widget(Paragraph::new(hint).style(grey()), keys);

    match app.mode.clone() {
        InputMode::Browse => {}
        InputMode::Pick(picker) => draw_picker(frame, &picker, inner, &mut hits),
        InputMode::Edit(edit) => draw_edit(frame, app, &edit, inner),
        InputMode::Confirm(confirm) => draw_confirm(frame, app, &confirm, inner, &mut hits),
    }
    return hits;
}

fn draw_buttons(frame: &mut Frame, app: &App, area: Rect, hits: &mut HitAreas) {
    let start_label = if app.can_start() {
        START_LABEL.to_owned()
    } else {
        format!("{START_LABEL} (not found)")
    };
    let selected = app.selected_item();
    let mut x = area.x + 1;
    let buttons = [
        (ListItem::Start, 0, start_label, app.can_start()),
        (ListItem::OpenFolder, 1, FOLDER_LABEL.to_owned(), true),
    ];
    for (item, index, label, usable) in buttons {
        let width = label.len() as u16;
        let rect = Rect::new(x, area.y, width.min(area.right().saturating_sub(x)), 1);
        let mut style = if usable {
            Style::new().fg(Color::Green)
        } else {
            grey()
        };
        if selected == item {
            style = style.patch(selected_style());
        }
        frame.render_widget(Paragraph::new(label).style(style), rect);
        hits.push((rect, HitTarget::Item(index)));
        x += width + 2;
    }
}

fn draw_list(frame: &mut Frame, app: &mut App, area: Rect, hits: &mut HitAreas) {
    let lines = app.lines().to_vec();
    let height = area.height as usize;
    let selected_line = lines
        .iter()
        .position(|line| *line == ListLine::Row(app.selected));
    if let Some(mut at) = selected_line {
        // the heading stays with its first row when scrolling up
        if at > 0 && matches!(lines[at - 1], ListLine::Heading(_)) {
            at -= 1;
        }
        app.scroll = keep_visible(app.scroll, at, height);
    }
    app.scroll = app.scroll.min(lines.len().saturating_sub(height));
    let width = area.width as usize;
    for (row, line) in lines.iter().skip(app.scroll).take(height).enumerate() {
        let rect = Rect::new(area.x, area.y + row as u16, area.width, 1);
        match line {
            ListLine::Heading(name) => {
                let style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
                frame.render_widget(Paragraph::new(format!(" {name}")).style(style), rect);
            }
            ListLine::NoFilters => {
                frame.render_widget(Paragraph::new("   None set up yet.").style(grey()), rect);
            }
            ListLine::Row(index) => {
                let item = &app.items()[*index];
                let name = truncate(&app.label_text(item), LABEL_WIDTH);
                let label = format!("   {name:<LABEL_WIDTH$}");
                let value = truncate(&app.value_text(item), width.saturating_sub(label.len() + 1));
                let style = if app.selected == *index {
                    selected_style()
                } else {
                    Style::new()
                };
                let text = Text::from(vec![Span::raw(label), Span::raw(value)]);
                frame.render_widget(Paragraph::new(text).style(style), rect);
                hits.push((rect, HitTarget::Item(*index)));
            }
        }
    }
}

fn draw_picker(frame: &mut Frame, picker: &Picker, inner: Rect, hits: &mut HitAreas) {
    let longest = picker
        .choices
        .iter()
        .map(|c| c.label.chars().count())
        .max()
        .unwrap_or(10);
    let width = ((longest + 6) as u16).clamp(34, inner.width);
    let height = (picker.choices.len() as u16 + 2).min(inner.height.min(14));
    let area = centered(inner, width, height);
    let title = format!(" {} ", picker.key);
    let block = Block::bordered()
        .border_style(Style::new().fg(Color::Cyan))
        .title(title);
    let body = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let visible = body.height as usize;
    let scroll = keep_visible(0, picker.cursor, visible);
    for (row, (index, choice)) in picker
        .choices
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible)
        .enumerate()
    {
        let rect = Rect::new(body.x, body.y + row as u16, body.width, 1);
        let style = if index == picker.cursor {
            selected_style()
        } else {
            Style::new()
        };
        let text = truncate(&format!(" {}", choice.label), body.width as usize);
        frame.render_widget(Paragraph::new(text).style(style), rect);
        hits.push((rect, HitTarget::Choice(index)));
    }
}

fn draw_edit(frame: &mut Frame, app: &App, edit: &TextEdit, inner: Rect) {
    let area = centered(inner, 44, 5);
    let block = Block::bordered()
        .border_style(Style::new().fg(Color::Cyan))
        .title(format!(" {} ", edit.key));
    let body = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let limits = app
        .number_range(&edit.key)
        .map(|(low, high)| format!("From {} to {}.", low as f32, high as f32));
    let lines = vec![
        Text::from(format!(" Value: {}_", edit.text)),
        Text::styled(format!(" {}", limits.unwrap_or_default()), grey()),
    ];
    frame.render_widget(Paragraph::new(lines), body);
}

fn draw_confirm(
    frame: &mut Frame,
    app: &App,
    confirm: &ConfirmDialog,
    inner: Rect,
    hits: &mut HitAreas,
) {
    let error = match confirm.ask {
        Question::UseDefaults => app.load_error_text(),
        _ => None,
    };
    let height = if error.is_some() { 11 } else { 6 };
    let area = centered(inner, 62.min(inner.width), height.min(inner.height));
    let block = Block::bordered().border_style(Style::new().fg(Color::Yellow));
    let body = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let mut lines = vec![Text::styled(
        confirm.ask.message(),
        Style::new().add_modifier(Modifier::BOLD),
    )];
    if let Some(error) = error {
        lines.push(Text::raw(""));
        lines.push(Text::styled(error, Style::new().fg(Color::Red)));
    }
    let text_area = Rect::new(
        body.x + 1,
        body.y,
        body.width.saturating_sub(2),
        body.height.saturating_sub(2),
    );
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), text_area);
    let mut x = body.x + 1;
    let y = body.bottom().saturating_sub(1);
    for (index, name) in confirm.ask.buttons().iter().enumerate() {
        let label = format!("[ {name} ]");
        let rect = Rect::new(x, y, label.len() as u16, 1);
        let style = if index == confirm.selected {
            selected_style()
        } else {
            Style::new()
        };
        frame.render_widget(Paragraph::new(label).style(style), rect);
        hits.push((rect, HitTarget::Button(index)));
        x += rect.width + 2;
    }
}

fn centered(inside: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(inside.width);
    let height = height.min(inside.height);
    return Rect::new(
        inside.x + (inside.width - width) / 2,
        inside.y + (inside.height - height) / 2,
        width,
        height,
    );
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let kept: String = text.chars().take(width.saturating_sub(3)).collect();
    return format!("{kept}...");
}

#[cfg(test)]
mod tests {
    use octamedic_config::{Config, FilterConfig};
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;
    use crate::app::tests::{app_with, setting};

    fn render(app: &mut App, width: u16, height: u16) -> (String, HitAreas) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut hits = HitAreas::new();
        terminal.draw(|frame| hits = draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut text = String::new();
        for y in 0..height {
            for x in 0..width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        return (text, hits);
    }

    fn filters(count: usize) -> Config {
        let mut config = Config::default();
        for i in 0..count {
            config.filters.push(FilterConfig {
                kind: format!("filter{i}"),
                enabled: i % 2 == 0,
                settings: Default::default(),
            });
        }
        return config;
    }

    #[test]
    fn the_main_screen_fits_80_by_24() {
        let (mut app, _) = app_with(
            filters(2),
            Some("/home/me/octamedic/config.toml".into()),
            true,
        );
        let (text, hits) = render(&mut app, 80, 24);
        for wanted in [
            "Close OctaMEDIC before changing settings.",
            "[R] Start OctaMEDIC",
            "[O] Open settings folder",
            "/home/me/octamedic",
            "[input]",
            "output.preview_gain",
            "PAL is 50 Hz",
            "S save",
            "Q quit",
        ] {
            assert!(text.contains(wanted), "missing {wanted:?} in\n{text}");
        }
        assert!(hits.iter().any(|(_, target)| *target == HitTarget::Item(0)));
        assert!(hits.iter().any(|(_, target)| *target == HitTarget::Item(1)));
    }

    #[test]
    fn selecting_further_down_scrolls_to_it() {
        let (mut app, _) = app_with(filters(3), None, true);
        press_end(&mut app);
        let (text, hits) = render(&mut app, 80, 24);
        assert!(text.contains("filter2"), "{text}");
        assert!(!text.contains("video"), "{text}");
        let last = app.items().len() - 1;
        assert!(
            hits.iter()
                .any(|(_, target)| *target == HitTarget::Item(last))
        );
    }

    fn press_end(app: &mut App) {
        app.selected = app.items().len() - 1;
    }

    #[test]
    fn a_missing_app_is_greyed_with_its_reason() {
        let (mut app, _) = app_with(Config::default(), None, false);
        app.selected = 0;
        let (text, _) = render(&mut app, 80, 24);
        assert!(text.contains("(not found)"));
        assert!(text.contains("OctaMEDIC wasn't found in this folder"));
    }

    fn item_of(app: &App, key: &str) -> usize {
        let item = setting(key);
        return app.items().iter().position(|other| *other == item).unwrap();
    }

    #[test]
    fn the_popups_fit_80_by_24() {
        let (mut app, _) = app_with(Config::default(), None, true);
        app.selected = item_of(&app, "output.device");
        app.activate();
        let (text, hits) = render(&mut app, 80, 24);
        assert!(text.contains("Speakers"), "{text}");
        assert!(hits.iter().any(|(_, t)| matches!(t, HitTarget::Choice(_))));

        let (mut app, _) = app_with(Config::default(), None, true);
        app.selected = item_of(&app, "output.preview_gain");
        app.activate();
        let (text, _) = render(&mut app, 80, 24);
        assert!(text.contains("From -40 to 0."), "{text}");

        let (mut app, _) = app_with(Config::default(), None, true);
        app.document
            .set("output.mono", Some(toml::Value::Boolean(true)));
        app.request_quit();
        let (text, hits) = render(&mut app, 80, 24);
        assert!(
            text.contains("Save your changes") && text.contains("Don't save"),
            "{text}"
        );
        assert_eq!(
            hits.iter()
                .filter(|(_, t)| matches!(t, HitTarget::Button(_)))
                .count(),
            3
        );
    }

    #[test]
    fn the_load_error_question_shows_the_error() {
        let loaded = octamedic_config::LoadedConfig {
            config: Config::default(),
            path: None,
            error: Some("Couldn't parse config.toml: expected a value".into()),
        };
        let (mut app, _) = app_with(Config::default(), None, true);
        app.load_error = loaded.error;
        app.mode = crate::app::InputMode::Confirm(crate::app::ConfirmDialog {
            ask: Question::UseDefaults,
            selected: 0,
        });
        let (text, _) = render(&mut app, 80, 24);
        assert!(text.contains("Couldn't parse config.toml"), "{text}");
        assert!(text.contains("Use defaults"), "{text}");
    }

    #[test]
    fn a_tiny_window_asks_for_more_room() {
        let (mut app, _) = app_with(Config::default(), None, true);
        let (text, hits) = render(&mut app, 40, 10);
        assert!(text.contains("make this window"));
        assert!(hits.is_empty());
    }
}
