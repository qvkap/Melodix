mod app;
mod media;

use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, rc::Rc, time::Duration};

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    let window = MainWindow::new()?;
    window.show()?;
    let player = Rc::new(RefCell::new(app::App::new(&window)?));
    app::App::connect(&player, &window);
    let timer = Timer::default();
    let weak = window.as_weak();
    let state = player.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        if let Some(window) = weak.upgrade() {
            state.borrow_mut().tick(&window);
        }
    });
    slint::run_event_loop()?;
    player.borrow_mut().flush();
    Ok(())
}
