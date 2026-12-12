mod app;
mod document;
mod environment;
mod launch;
mod pickers;
mod store;
mod system;
mod ui;

use std::{io, time::Duration};

use octamedic_config::Config;
use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyEventKind},
};

use crate::{app::App, environment::Environment, system::SystemLauncher};

fn main() -> io::Result<()> {
    let loaded = Config::load();
    let environment = Environment::detect();
    let app = App::new(
        loaded,
        environment,
        launch::find_app(),
        Box::new(SystemLauncher),
    );
    let mut terminal = ratatui::init();
    // after init, so a failure to enable it can't leave the terminal half set up
    let _ = ratatui::crossterm::execute!(io::stdout(), event::EnableMouseCapture);
    let result = run(&mut terminal, app);
    let _ = ratatui::crossterm::execute!(io::stdout(), event::DisableMouseCapture);
    ratatui::restore();
    return result;
}

fn run(terminal: &mut DefaultTerminal, mut app: App) -> io::Result<()> {
    while !app.should_quit() {
        let mut hits = Vec::new();
        terminal.draw(|frame| hits = ui::draw(frame, &mut app))?;
        if !event::poll(Duration::from_millis(250))? {
            continue;
        }
        match event::read()? {
            // Windows also reports key releases, which would act twice
            Event::Key(key) if key.kind != KeyEventKind::Release => app.handle_key(key),
            Event::Mouse(mouse) => app.handle_mouse(mouse, &hits),
            _ => {}
        }
    }
    return Ok(());
}
