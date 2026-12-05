//! The hook entry point: `yourturn hook <agent> <event>`.
//!
//! Agents run this command when something happens. The rules for a hook:
//!
//! * be fast: start the worker and leave,
//! * print nothing: agents may feed a hook's output to the model,
//! * always succeed: a failing hook must never block the agent.
//!
//! So every problem goes to the log file instead of the terminal.
//!
//! A `done` call is not always your turn. Claude Code also stops while its
//! background agents are still working, and stops again each time one of
//! them reports back. The payload says which kind of stop it is, so the hook
//! reads it and decides (`classify`, then `decide`). Every decision is
//! logged, because staying silent on purpose must be explainable afterwards.

use std::io::{IsTerminal, Read};

use serde_json::Value;

use crate::config::{Config, WhileWorking};
use crate::event::Event;
use crate::worker::{self, Job};
use crate::{log, speakers};

/// What a `done` call really is, read from its payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The agent finished and it is your turn.
    Finished,
    /// The agent paused, but this many of its background agents still run.
    /// It will wake up and stop again when they report back.
    StillWorking(usize),
    /// A subagent stopped, not the agent you are talking to.
    FromSubagent,
}

/// What the hook does about a `done` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing: no sound, no notification.
    Skip,
    /// Start the worker for this event.
    Announce(Event),
}

/// The kinds of background task that mean "the agent is not finished".
/// A background shell command (a dev server, a watcher) is left out on
/// purpose: it can run for the whole session, and would silence every stop.
const AGENT_TASKS: [&str; 2] = ["subagent", "workflow"];

pub fn run(agent: &str, event: Event) {
    let payload = read_payload();
    let mut job = Job {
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

    // The line written to the log once the worker has started.
    let mut started = format!("hook {agent} {} project={project:?}", event.name());

    if event == Event::Done {
        let stop = classify(&payload);
        // Only an in-between stop needs the config file. A normal stop does
        // not read it here, so it stays as fast as it always was.
        let setting = match stop {
            Stop::StillWorking(_) => while_working_setting(),
            Stop::Finished | Stop::FromSubagent => WhileWorking::default(),
        };
        let line = done_log_line(agent, &project, stop, setting);
        match decide(stop, setting) {
            Action::Skip => {
                log::write(&line);
                return;
            }
            Action::Announce(announced) => {
                job.event = announced;
                started = line;
            }
        }
    }

    match worker::spawn(&job) {
        Ok(()) => log::write(&started),
        Err(err) => log::write(&format!("hook {agent} {} failed: {err}", job.event.name())),
    }
}

/// Reads from a `done` payload which kind of stop this is.
///
/// The rule is "when in doubt, it is your turn": a payload that is missing,
/// from an older agent version, or in a shape we do not know counts as
/// `Finished`. Ringing once too often is better than never ringing.
pub fn classify(payload: &Value) -> Stop {
    // A subagent's own stop carries the subagent's id. (`agent_type` alone
    // proves nothing: a session started with `claude --agent` has it too.)
    let from_subagent = !str_field(payload, "agent_id").is_empty()
        || str_field(payload, "hook_event_name") == "SubagentStop";
    if from_subagent {
        return Stop::FromSubagent;
    }

    // Claude Code lists what still runs in the background. A finished task
    // is removed from the list, so an empty list means "all done".
    let tasks = payload.get("background_tasks").and_then(Value::as_array);
    let running = match tasks {
        Some(tasks) => tasks.iter().filter(|task| is_running_agent(task)).count(),
        None => 0,
    };
    match running {
        0 => Stop::Finished,
        count => Stop::StillWorking(count),
    }
}

/// True for a background task that will wake the agent up again:
/// `{ "type": "subagent", "status": "running", ... }`.
fn is_running_agent(task: &Value) -> bool {
    AGENT_TASKS.contains(&str_field(task, "type")) && str_field(task, "status") == "running"
}

/// Turns the kind of stop and the `while_working` setting into what to do.
pub fn decide(stop: Stop, setting: WhileWorking) -> Action {
    match (stop, setting) {
        (Stop::FromSubagent, _) => Action::Skip,
        (Stop::Finished, _) => Action::Announce(Event::Done),
        (Stop::StillWorking(_), WhileWorking::Silent) => Action::Skip,
        (Stop::StillWorking(_), WhileWorking::Sound) => Action::Announce(Event::Working),
        (Stop::StillWorking(_), WhileWorking::Done) => Action::Announce(Event::Done),
    }
}

/// The log line for a `done` call. It says what was decided and why, so
/// "why did nothing ring?" has an answer in the log.
fn done_log_line(agent: &str, project: &str, stop: Stop, setting: WhileWorking) -> String {
    match (stop, setting) {
        (Stop::Finished, _) => format!("hook {agent} done project={project:?}"),
        (Stop::FromSubagent, _) => {
            format!("hook {agent} done skipped: sent from inside a subagent project={project:?}")
        }
        (Stop::StillWorking(count), WhileWorking::Silent) => format!(
            "hook {agent} done skipped: {} still working (while_working = silent) \
             project={project:?}",
            background_agents(count)
        ),
        (Stop::StillWorking(count), WhileWorking::Sound) => format!(
            "hook {agent} working project={project:?} ({} still working)",
            background_agents(count)
        ),
        (Stop::StillWorking(count), WhileWorking::Done) => format!(
            "hook {agent} done project={project:?} ({} still working, while_working = done)",
            background_agents(count)
        ),
    }
}

/// "1 background agent" or "2 background agents".
fn background_agents(count: usize) -> String {
    if count == 1 {
        "1 background agent".to_string()
    } else {
        format!("{count} background agents")
    }
}

/// The `while_working` setting from the config file.
fn while_working_setting() -> WhileWorking {
    // A typo in the config file must not break the hook: say so in the log
    // and carry on with the defaults, as the worker does.
    let config = Config::load().unwrap_or_else(|err| {
        log::write(&format!("{err}; using the default settings"));
        Config::default()
    });
    config.while_working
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

/// A text field of the payload, or "" when it is missing or not text.
fn str_field<'a>(payload: &'a Value, name: &str) -> &'a str {
    payload
        .get(name)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
}

fn text_field(payload: &Value, name: &str) -> String {
    str_field(payload, name).to_string()
}

pub fn display_name(agent: &str) -> String {
    match agent {
        "claude" => "Claude Code".to_string(),
        "codex" => "Codex".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A top-level `Stop` payload in the shape Claude Code sends, with the
    /// given background tasks.
    fn stop_payload(background_tasks: Value) -> Value {
        json!({
            "session_id": "session-1",
            "transcript_path": "/tmp/transcript.jsonl",
            "cwd": "/work/shop",
            "prompt_id": "prompt-1",
            "permission_mode": "default",
            "effort": { "level": "medium" },
            "hook_event_name": "Stop",
            "stop_hook_active": false,
            "last_assistant_message": "Waiting for the agents.",
            "background_tasks": background_tasks,
            "session_crons": []
        })
    }

    fn subagent(id: &str, status: &str) -> Value {
        json!({
            "id": id,
            "type": "subagent",
            "status": status,
            "description": "Look into the tests",
            "agent_type": "general-purpose"
        })
    }

    fn shell(id: &str) -> Value {
        json!({
            "id": id,
            "type": "shell",
            "status": "running",
            "description": "npm run dev",
            "command": "npm run dev"
        })
    }

    // --- finished: it is your turn ---------------------------------------

    #[test]
    fn no_background_tasks_is_finished() {
        assert_eq!(classify(&stop_payload(json!([]))), Stop::Finished);
    }

    #[test]
    fn a_payload_without_the_field_is_finished() {
        // Older Claude Code versions do not send `background_tasks`.
        let payload = json!({
            "session_id": "session-1",
            "cwd": "/work/shop",
            "hook_event_name": "Stop",
            "stop_hook_active": false
        });
        assert_eq!(classify(&payload), Stop::Finished);
    }

    #[test]
    fn no_payload_at_all_is_finished() {
        assert_eq!(classify(&Value::Null), Stop::Finished);
    }

    #[test]
    fn a_payload_that_is_not_an_object_is_finished() {
        assert_eq!(classify(&json!("done")), Stop::Finished);
        assert_eq!(classify(&json!([1, 2, 3])), Stop::Finished);
        assert_eq!(classify(&json!(42)), Stop::Finished);
    }

    #[test]
    fn background_tasks_that_is_not_a_list_is_finished() {
        for odd in [
            json!(null),
            json!("subagent"),
            json!(2),
            json!(true),
            json!({ "type": "subagent", "status": "running" }),
        ] {
            assert_eq!(
                classify(&stop_payload(odd.clone())),
                Stop::Finished,
                "{odd}"
            );
        }
    }

    #[test]
    fn entries_that_are_not_objects_are_ignored() {
        let tasks = json!(["subagent", "running", 7, null, true, ["subagent"]]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::Finished);
    }

    #[test]
    fn a_background_shell_command_alone_is_finished() {
        // A dev server stays in the list for the whole session. If it
        // counted, yourturn would never ring again.
        let tasks = json!([shell("shell-1")]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::Finished);
    }

    #[test]
    fn task_types_we_do_not_count_are_finished() {
        for kind in [
            "monitor",
            "teammate",
            "cloud session",
            "MCP task",
            "something new",
        ] {
            let tasks = json!([{ "id": "task-1", "type": kind, "status": "running" }]);
            assert_eq!(classify(&stop_payload(tasks)), Stop::Finished, "{kind}");
        }
        // Exactly "subagent": other spellings are unknown types.
        for kind in ["Subagent", "subagents", " subagent", ""] {
            let tasks = json!([{ "id": "task-1", "type": kind, "status": "running" }]);
            assert_eq!(classify(&stop_payload(tasks)), Stop::Finished, "{kind:?}");
        }
    }

    #[test]
    fn a_subagent_that_is_not_running_is_finished() {
        for status in ["completed", "failed", "stopped", "Running", ""] {
            let tasks = json!([subagent("agent-1", status)]);
            assert_eq!(classify(&stop_payload(tasks)), Stop::Finished, "{status:?}");
        }
        // No status, or one that is not text.
        let tasks = json!([
            { "id": "agent-1", "type": "subagent" },
            { "id": "agent-2", "type": "subagent", "status": true },
            { "id": "agent-3", "type": 5, "status": "running" }
        ]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::Finished);
    }

    #[test]
    fn a_workflow_that_is_not_running_is_finished() {
        for status in ["completed", "failed", "stopped", "Running", ""] {
            let tasks = json!([{
                "id": "workflow-1",
                "type": "workflow",
                "status": status,
                "description": "Review every module"
            }]);
            assert_eq!(classify(&stop_payload(tasks)), Stop::Finished, "{status:?}");
        }
        // No status at all.
        let tasks = json!([{ "id": "workflow-1", "type": "workflow" }]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::Finished);
    }

    #[test]
    fn scheduled_wakeups_are_ignored() {
        let mut payload = stop_payload(json!([]));
        payload["session_crons"] = json!([{
            "id": "cron-1",
            "schedule": "* * * * *",
            "recurring": false,
            "prompt": "check the build"
        }]);
        assert_eq!(classify(&payload), Stop::Finished);

        // Together with a shell command, as Claude Code really sends it.
        payload["background_tasks"] = json!([shell("shell-1")]);
        assert_eq!(classify(&payload), Stop::Finished);
    }

    #[test]
    fn a_codex_stop_is_finished() {
        // Codex sends no `background_tasks` at all.
        let payload = json!({
            "cwd": "/work/shop",
            "hook_event_name": "Stop",
            "last_assistant_message": "All done.",
            "model": "some-model",
            "permission_mode": "default",
            "session_id": "session-2",
            "stop_hook_active": false,
            "transcript_path": "/tmp/rollout.jsonl",
            "turn_id": "turn-1"
        });
        assert_eq!(classify(&payload), Stop::Finished);
    }

    #[test]
    fn agent_type_alone_does_not_make_it_a_subagent() {
        // A session started with `claude --agent reviewer` has `agent_type`
        // but no `agent_id`. It is still the agent you are talking to.
        let mut payload = stop_payload(json!([]));
        payload["agent_type"] = json!("reviewer");
        assert_eq!(classify(&payload), Stop::Finished);

        // An empty id, or one that is not text, is no id.
        payload["agent_id"] = json!("");
        assert_eq!(classify(&payload), Stop::Finished);
        payload["agent_id"] = json!(null);
        assert_eq!(classify(&payload), Stop::Finished);
    }

    #[test]
    fn an_agent_id_that_is_not_text_does_not_make_it_a_subagent() {
        // A real subagent id is text. A number or an object in that place
        // is a shape we do not know, and when in doubt it is your turn.
        for odd in [
            json!(7),
            json!(0),
            json!({ "id": "agent-1" }),
            json!(["agent-1"]),
            json!(true),
        ] {
            let mut payload = stop_payload(json!([]));
            payload["agent_id"] = odd.clone();
            assert_eq!(classify(&payload), Stop::Finished, "{odd}");

            // It does not hide the background agents either.
            let mut payload = stop_payload(json!([subagent("agent-1", "running")]));
            payload["agent_id"] = odd.clone();
            assert_eq!(classify(&payload), Stop::StillWorking(1), "{odd}");
        }
    }

    // --- still working: an in-between stop -------------------------------

    #[test]
    fn two_running_subagents_are_still_working() {
        let tasks = json!([
            subagent("agent-1", "running"),
            subagent("agent-2", "running")
        ]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::StillWorking(2));
    }

    #[test]
    fn a_subagent_next_to_a_shell_command_counts_once() {
        let tasks = json!([subagent("agent-1", "running"), shell("shell-1")]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::StillWorking(1));
    }

    #[test]
    fn a_running_workflow_is_still_working() {
        let tasks = json!([{
            "id": "workflow-1",
            "type": "workflow",
            "status": "running",
            "description": "Review every module"
        }]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::StillWorking(1));
    }

    #[test]
    fn only_the_running_agents_are_counted() {
        let tasks = json!([
            subagent("agent-1", "running"),
            subagent("agent-2", "completed"),
            "noise",
            shell("shell-1"),
            { "id": "workflow-1", "type": "workflow", "status": "running" }
        ]);
        assert_eq!(classify(&stop_payload(tasks)), Stop::StillWorking(2));
    }

    #[test]
    fn a_top_level_agent_session_with_running_subagents_is_still_working() {
        let mut payload = stop_payload(json!([subagent("agent-1", "running")]));
        payload["agent_type"] = json!("reviewer");
        assert_eq!(classify(&payload), Stop::StillWorking(1));
    }

    // --- from a subagent -------------------------------------------------

    #[test]
    fn a_payload_with_an_agent_id_is_from_a_subagent() {
        let mut payload = stop_payload(json!([]));
        payload["agent_id"] = json!("agent-1");
        payload["agent_type"] = json!("general-purpose");
        assert_eq!(classify(&payload), Stop::FromSubagent);
    }

    #[test]
    fn a_subagent_stop_event_is_from_a_subagent() {
        let mut payload = stop_payload(json!([]));
        payload["hook_event_name"] = json!("SubagentStop");
        assert_eq!(classify(&payload), Stop::FromSubagent);
    }

    #[test]
    fn from_a_subagent_wins_over_running_background_agents() {
        // The real shape: a subagent's stop lists itself as still running.
        let mut payload = stop_payload(json!([
            subagent("agent-1", "running"),
            subagent("agent-2", "running"),
            shell("shell-1")
        ]));
        payload["agent_id"] = json!("agent-2");
        payload["agent_type"] = json!("general-purpose");
        payload["hook_event_name"] = json!("SubagentStop");
        payload["agent_transcript_path"] = json!("/tmp/agent-2.jsonl");
        assert_eq!(classify(&payload), Stop::FromSubagent);

        // Either sign alone is enough.
        let mut payload = stop_payload(json!([subagent("agent-1", "running")]));
        payload["agent_id"] = json!("agent-1");
        assert_eq!(classify(&payload), Stop::FromSubagent);
        let mut payload = stop_payload(json!([subagent("agent-1", "running")]));
        payload["hook_event_name"] = json!("SubagentStop");
        assert_eq!(classify(&payload), Stop::FromSubagent);
    }

    // --- what to do about it ---------------------------------------------

    const SETTINGS: [WhileWorking; 3] = [
        WhileWorking::Silent,
        WhileWorking::Sound,
        WhileWorking::Done,
    ];

    #[test]
    fn a_finished_stop_always_announces_done() {
        for setting in SETTINGS {
            assert_eq!(
                decide(Stop::Finished, setting),
                Action::Announce(Event::Done),
                "{setting:?}"
            );
        }
    }

    #[test]
    fn a_subagent_stop_is_always_skipped() {
        for setting in SETTINGS {
            assert_eq!(
                decide(Stop::FromSubagent, setting),
                Action::Skip,
                "{setting:?}"
            );
        }
    }

    #[test]
    fn an_in_between_stop_follows_the_setting() {
        for count in [1, 2, 30] {
            let stop = Stop::StillWorking(count);
            assert_eq!(decide(stop, WhileWorking::Silent), Action::Skip);
            assert_eq!(
                decide(stop, WhileWorking::Sound),
                Action::Announce(Event::Working)
            );
            assert_eq!(
                decide(stop, WhileWorking::Done),
                Action::Announce(Event::Done)
            );
        }
    }

    #[test]
    fn the_default_setting_keeps_an_in_between_stop_quiet() {
        assert_eq!(
            decide(Stop::StillWorking(1), WhileWorking::default()),
            Action::Skip
        );
    }

    // --- the log ---------------------------------------------------------

    #[test]
    fn the_log_says_why_a_stop_was_skipped() {
        assert_eq!(
            done_log_line(
                "claude",
                "shop",
                Stop::StillWorking(2),
                WhileWorking::Silent
            ),
            "hook claude done skipped: 2 background agents still working \
             (while_working = silent) project=\"shop\""
        );
        assert_eq!(
            done_log_line("claude", "shop", Stop::FromSubagent, WhileWorking::Sound),
            "hook claude done skipped: sent from inside a subagent project=\"shop\""
        );
    }

    #[test]
    fn the_log_says_what_an_in_between_stop_played() {
        assert_eq!(
            done_log_line("claude", "shop", Stop::StillWorking(2), WhileWorking::Sound),
            "hook claude working project=\"shop\" (2 background agents still working)"
        );
        assert_eq!(
            done_log_line("claude", "shop", Stop::StillWorking(2), WhileWorking::Done),
            "hook claude done project=\"shop\" \
             (2 background agents still working, while_working = done)"
        );
    }

    #[test]
    fn the_log_line_of_a_finished_stop_is_unchanged() {
        for setting in SETTINGS {
            assert_eq!(
                done_log_line("codex", "shop", Stop::Finished, setting),
                "hook codex done project=\"shop\""
            );
        }
    }

    #[test]
    fn one_background_agent_is_singular() {
        assert_eq!(background_agents(1), "1 background agent");
        assert_eq!(background_agents(2), "2 background agents");
        assert_eq!(
            done_log_line(
                "claude",
                "shop",
                Stop::StillWorking(1),
                WhileWorking::Silent
            ),
            "hook claude done skipped: 1 background agent still working \
             (while_working = silent) project=\"shop\""
        );
    }

    #[test]
    fn the_log_line_matches_the_decision() {
        // A line that says "skipped" must belong to a skip, and the other
        // way round, for every combination.
        let stops = [Stop::Finished, Stop::StillWorking(1), Stop::FromSubagent];
        for stop in stops {
            for setting in SETTINGS {
                let line = done_log_line("claude", "shop", stop, setting);
                let skipped = decide(stop, setting) == Action::Skip;
                assert_eq!(line.contains("skipped"), skipped, "{line}");
                if let Action::Announce(event) = decide(stop, setting) {
                    let start = format!("hook claude {} ", event.name());
                    assert!(line.starts_with(&start), "{line}");
                }
            }
        }
    }
}
