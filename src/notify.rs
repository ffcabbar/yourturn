//! Desktop notifications.
//!
//! For now this asks a tool the operating system already has. It sits behind
//! one function so the mechanism can be swapped without touching callers.

use std::io::ErrorKind;
use std::process::{Command, Stdio};

/// Shows a notification. Returns which mechanism was used, for the log.
pub fn send(title: &str, body: &str) -> Result<&'static str, String> {
    if cfg!(target_os = "macos") {
        send_macos(title, body)
    } else if cfg!(target_os = "linux") {
        run("notify-send", &[title, body])?;
        Ok("notify-send")
    } else {
        Err("notifications are not supported on this platform yet".to_string())
    }
}

fn send_macos(title: &str, body: &str) -> Result<&'static str, String> {
    // terminal-notifier looks nicer and supports click actions; use it when installed.
    match run(
        "terminal-notifier",
        &["-title", title, "-message", body, "-group", "yourturn"],
    ) {
        Ok(()) => return Ok("terminal-notifier"),
        Err(RunError::NotInstalled) => {}
        Err(RunError::Failed(reason)) => return Err(reason),
    }

    // Built into macOS. The texts are passed as arguments, never pasted into
    // the script, so quotes in a project name cannot break or inject anything.
    let script = [
        "-e",
        "on run argv",
        "-e",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e",
        "end run",
        title,
        body,
    ];
    run("osascript", &script)?;
    Ok("osascript")
}

enum RunError {
    NotInstalled,
    Failed(String),
}

impl From<RunError> for String {
    fn from(err: RunError) -> String {
        match err {
            RunError::NotInstalled => "the notification tool is not installed".to_string(),
            RunError::Failed(reason) => reason,
        }
    }
}

/// Runs a helper program quietly and waits for it.
fn run(program: &str, args: &[&str]) -> Result<(), RunError> {
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(RunError::Failed(format!("{program} exited with {status}"))),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(RunError::NotInstalled),
        Err(err) => Err(RunError::Failed(format!("cannot run {program}: {err}"))),
    }
}
