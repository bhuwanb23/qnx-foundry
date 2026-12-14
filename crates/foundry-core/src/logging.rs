//! Structured logging.
//!
//! Logs go to stderr so stdout stays clean for report output and `--json`.
//! Levels map one to one onto [`crate::config::Level`].

use anyhow::Result;

use crate::config::Level;

/// Maps a config level onto a `tracing` level.
pub fn subscriber_level(level: Level) -> tracing::Level {
    match level {
        Level::Error => tracing::Level::ERROR,
        Level::Warn => tracing::Level::WARN,
        Level::Info => tracing::Level::INFO,
        Level::Debug => tracing::Level::DEBUG,
        Level::Trace => tracing::Level::TRACE,
    }
}

/// Starts the global logger.
///
/// Calling this twice is not an error; the first call wins.
pub fn init(level: Level, json: bool) -> Result<()> {
    let max_level = subscriber_level(level);
    if json {
        let _ = tracing_subscriber::fmt()
            .with_max_level(max_level)
            .with_writer(std::io::stderr)
            .json()
            .flatten_event(true)
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt()
            .with_max_level(max_level)
            .with_writer(std::io::stderr)
            .with_target(false)
            .try_init();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_map_in_order() {
        assert_eq!(subscriber_level(Level::Error), tracing::Level::ERROR);
        assert_eq!(subscriber_level(Level::Trace), tracing::Level::TRACE);
    }

    #[test]
    fn init_is_idempotent() {
        init(Level::Warn, false).unwrap();
        init(Level::Warn, false).unwrap();
    }
}
