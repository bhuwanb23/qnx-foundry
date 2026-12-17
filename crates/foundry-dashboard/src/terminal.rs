//! Terminal plumbing (spec 10.11): raw mode + alternate screen
//! guard with Drop restore, panic hook, and the suspend/resume
//! sequence used to hand the terminal to foreground subprocesses
//! (SSH shells, `less`, foundry subcommands).

use std::io::{self, Write as _};

use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};

/// Owns raw mode + alternate screen. `Drop` restores the terminal
/// even on panic unwind, so a crash never leaves the user's shell
/// in raw mode (spec 10.11).
pub struct TerminalGuard {
    active: bool,
}

impl TerminalGuard {
    /// Enters raw mode and the alternate screen.
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        crossterm::execute!(io::stdout(), EnterAlternateScreen)?;
        Ok(Self { active: true })
    }

    /// Leaves alternate screen + raw mode (idempotent). Used before
    /// running a foreground subprocess (spec 10.8 suspend/resume).
    pub fn suspend(&mut self) -> io::Result<()> {
        if self.active {
            let _ = io::stdout().flush();
            disable_raw_mode()?;
            crossterm::execute!(io::stdout(), LeaveAlternateScreen)?;
            self.active = false;
        }
        Ok(())
    }

    /// Re-enters raw mode + alternate screen after a subprocess.
    pub fn resume(&mut self) -> io::Result<()> {
        if !self.active {
            enable_raw_mode()?;
            crossterm::execute!(io::stdout(), EnterAlternateScreen)?;
            self.active = true;
        }
        Ok(())
    }

    /// Best-effort restore (never panics).
    pub fn restore(&mut self) {
        let _ = self.suspend();
    }

    /// Whether the guard currently owns the terminal.
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Installs a panic hook that restores the terminal before the
/// default hook prints the panic (spec 10.11). Idempotent restores
/// (guard Drop) make the double-restore harmless.
pub fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = crossterm::execute!(io::stdout(), LeaveAlternateScreen);
        original(info);
    }));
}

/// Spawns the blocking crossterm event reader thread feeding a
/// Tokio channel. This replaces crossterm's async `EventStream`
/// (spec channel 1) with an externally identical producer: the
/// render loop sees the same key/resize events, without pulling in
/// the `futures` traits (documented deviation).
pub fn spawn_key_reader(tx: tokio::sync::mpsc::Sender<crossterm::event::Event>) {
    std::thread::spawn(move || loop {
        match crossterm::event::read() {
            Ok(event) => {
                if tx.blocking_send(event).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_drop_suspends_idempotently() {
        // No real terminal in the harness: construct inactive and
        // confirm suspend/resume are no-ops rather than errors.
        let mut guard = TerminalGuard { active: false };
        assert!(!guard.is_active());
        guard.suspend().unwrap(); // no-op, inactive
        guard.restore(); // no-op
        assert!(!guard.is_active());
    }
}
