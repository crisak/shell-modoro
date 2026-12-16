//! Keyboard-driven terminal interface.
//!
//! [`run`] starts the screen with the profile runtime. [`run_with`] accepts
//! a runtime for callers that provide their own environment.
//! [`App`] and [`run_loop`] are public so the screen can be driven by a test
//! backend and scripted events.
mod app;
mod form;
pub mod runtime;
mod ui;

pub use app::{App, Tab};

use crossterm::{
    cursor::Show,
    event::{self, DisableMouseCapture, EnableMouseCapture, Event},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::{Backend, CrosstermBackend},
};
use runtime::Runtime;
use std::{
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI32, Ordering},
    },
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(250);

/// Why the screen closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Quit,
    /// SIGINT, SIGTERM or SIGHUP arrived; exit with 128 plus this number.
    Signal(i32),
}

/// Open the interface for a profile.
pub fn run(profile: &Path) -> io::Result<Exit> {
    let is_default = crate::profile::data_dir(None)
        .ok()
        .is_some_and(|default| std::path::absolute(profile).is_ok_and(|path| path == default));
    let runtime = crate::tui_bridge::LiveRuntime::new(profile, is_default);
    run_with(profile, Box::new(runtime))
}

/// Open the interface with a connected runtime. The terminal is restored on
/// every return path, on panic and on SIGINT, SIGTERM and SIGHUP.
pub fn run_with(profile: &Path, runtime: Box<dyn Runtime>) -> io::Result<Exit> {
    struct SignalHandlers(Vec<signal_hook::SigId>);
    impl Drop for SignalHandlers {
        fn drop(&mut self) {
            for signal in self.0.drain(..) {
                signal_hook::low_level::unregister(signal);
            }
        }
    }
    let mut handlers = SignalHandlers(Vec::new());
    let signal = Arc::new(AtomicI32::new(0));
    for number in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ] {
        let flag = Arc::clone(&signal);
        // SAFETY: the handler only stores into an atomic integer.
        let handler = unsafe {
            signal_hook::low_level::register(number, move || flag.store(number, Ordering::SeqCst))?
        };
        handlers.0.push(handler);
    }
    let _guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut app = App::new(profile, runtime);
    let stop = AtomicBool::new(false);
    let result = run_loop(
        &mut terminal,
        &mut app,
        |timeout| {
            if signal.load(Ordering::SeqCst) != 0 {
                stop.store(true, Ordering::SeqCst);
            }
            if event::poll(timeout)? {
                event::read().map(Some)
            } else {
                Ok(None)
            }
        },
        &stop,
    );
    result?;
    Ok(match signal.load(Ordering::SeqCst) {
        0 => Exit::Quit,
        n => Exit::Signal(n),
    })
}

/// Draw, read events and refresh until the app quits or `stop` is set.
/// `next_event` waits up to the given time for one event.
pub fn run_loop<B: Backend>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    mut next_event: impl FnMut(Duration) -> io::Result<Option<Event>>,
    stop: &AtomicBool,
) -> io::Result<()>
where
    B::Error: std::error::Error + Send + Sync + 'static,
{
    while !app.should_quit() && !stop.load(Ordering::SeqCst) {
        terminal
            .draw(|frame| app.draw(frame))
            .map_err(io::Error::other)?;
        if let Some(event) = next_event(POLL)? {
            app.handle_event(event);
        }
        app.tick(Instant::now());
    }
    Ok(())
}

impl App {
    pub fn draw(&mut self, frame: &mut ratatui::Frame) {
        ui::draw(self, frame);
    }
}

/// Puts the terminal in raw, alternate-screen, mouse-capture mode and undoes
/// all of it on drop or panic. Restoring is idempotent.
struct TerminalGuard;

fn restore() {
    let _ = execute!(
        io::stdout(),
        DisableMouseCapture,
        LeaveAlternateScreen,
        Show
    );
    let _ = disable_raw_mode();
}

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            previous(info);
        }));
        let guard = Self; // from here on, drop restores whatever was applied
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore();
    }
}
