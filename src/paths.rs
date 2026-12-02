//! Where yourturn keeps its files.
//!
//! Everything lives under one folder so it is easy to find and easy to delete:
//!
//! ```text
//! ~/.config/yourturn/
//!   config.toml     settings the user edits
//!   now-playing     token of the player that currently owns the speakers
//!   yourturn.log    one line per hook call
//! ```

use std::path::{Path, PathBuf};

/// The user's home directory.
pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    PathBuf::from(home.unwrap_or_default())
}

/// `~/.config/yourturn`, or `$YOURTURN_HOME` when set (used by tests).
pub fn base_dir() -> PathBuf {
    match std::env::var_os("YOURTURN_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => home().join(".config").join("yourturn"),
    }
}

pub fn config_file() -> PathBuf {
    base_dir().join("config.toml")
}

pub fn now_playing_file() -> PathBuf {
    base_dir().join("now-playing")
}

pub fn log_file() -> PathBuf {
    base_dir().join("yourturn.log")
}

/// Turns `~/Music/a.mp3` into `/Users/you/Music/a.mp3`.
pub fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        return home();
    }
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}

/// The path with symlinks resolved. A path that does not exist is returned
/// unchanged.
pub fn real_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
