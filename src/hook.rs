//! The hook entry point: `yourturn hook <agent> <event>`.
//!
//! Agents run this command when something happens. The rules for a hook:
//!
//! * be fast: start the worker and leave,
//! * print nothing: agents may feed a hook's output to the model,
//! * always succeed: a failing hook must never block the agent.
//!
//! So every problem goes to the log file instead of the terminal.

use std::io::{IsTerminal, Read};

use serde_json::Value;

use crate::event::Event;
use crate::worker::{self, Job};
use crate::{log, speakers};

pub fn run(agent: &str, event: Event) {
    let payload = read_payload();
    let job = Job {
        event,
        agent: agent.to_string(),
        cwd: text_field(&payload, "cwd"),
        session: text_field(&payload, "session_id"),
    };
    let project = job.project();

    if event == Event::Prompt {
        let stopped = speakers::stop_session(&job.session);
        log::write(&format!(
            "hook {agent} prompt project={project:?} stopped_playback={stopped}"
        ));
        return;
    }

    match worker::spawn(&job) {
        Ok(()) => log::write(&format!(
            "hook {agent} {} project={project:?}",
            event.name()
        )),
        Err(err) => log::write(&format!("hook {agent} {} failed: {err}", event.name())),
    }
}

/// Agents send a JSON description of the event on standard input.
fn read_payload() -> Value {
    let mut stdin = std::io::stdin();
    // Run by hand in a terminal there is no payload, and reading would wait forever.
    if stdin.is_terminal() {
        return Value::Null;
    }
    let mut text = String::new();
    if stdin.read_to_string(&mut text).is_err() {
        return Value::Null;
    }
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

fn text_field(payload: &Value, name: &str) -> String {
    payload
        .get(name)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string()
}

pub fn display_name(agent: &str) -> String {
    match agent {
        "claude" => "Claude Code".to_string(),
        "codex" => "Codex".to_string(),
        other => other.to_string(),
    }
}
