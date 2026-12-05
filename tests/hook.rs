//! The hook from start to finish.
//!
//! These tests run the real `yourturn` program the way an agent does, with a
//! JSON payload on standard input, and then read the log to see what the
//! hook decided. Every call must keep the hook's promises: it succeeds and
//! it prints nothing.
//!
//! Nothing here may ring or pop up, on your machine or on CI:
//!
//! * every test has its own `YOURTURN_HOME` folder under the temp folder,
//! * its `config.toml` turns sound and notifications off,
//! * the two tests that need sound on first mark the speakers as busy, so
//!   the `working` sound is skipped before an audio device is opened. That
//!   holds when the code is right. Their config also sets the volume to
//!   zero, so the sound stays inaudible when the code is wrong.
//!
//! All ids and paths are made up.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The program under test. Cargo builds it before the tests run.
const YOURTURN: &str = env!("CARGO_BIN_EXE_yourturn");

/// A config file that can neither ring nor notify.
const QUIET: &str = "sound = false\nnotify = false\n";

/// Sound on, and an in-between stop plays the `working` sound. Only used
/// together with `occupy_speakers`: the busy speakers keep the sound from
/// playing when the code is right. The volume of zero keeps it inaudible
/// when the code is wrong, because the detached worker would then really
/// play it, even after the test has ended.
const WORKING_SOUND_ON: &str =
    "sound = true\nvolume = 0.0\nnotify = false\nwhile_working = \"sound\"\n";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Makes an empty home folder for one test and writes its `config.toml`.
/// Tests run at the same time, so each one passes its own name.
fn temp_home(test: &str, config: &str) -> PathBuf {
    let name = format!("yourturn-hook-test-{}-{test}", std::process::id());
    let home = std::env::temp_dir().join(name);
    // A folder left behind by an earlier run would bring its old log along.
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("config.toml"), config).unwrap();
    home
}

/// Removes a test's home folder, once no worker can need it any more.
fn remove_home(home: &Path) {
    wait_for_workers();
    fs::remove_dir_all(home).unwrap();
}

/// Runs `yourturn hook claude <event>` with `payload` on standard input.
/// Returns the exit code and what the hook printed (stdout, stderr).
fn run_hook(home: &Path, event: &str, payload: &[u8]) -> (Option<i32>, String, String) {
    let mut child = Command::new(YOURTURN)
        .args(["hook", "claude", event])
        .env("YOURTURN_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Send the payload, then close the pipe by dropping it, so the hook sees
    // the end of its input. A hook that leaves without reading makes the
    // write fail, and that is fine.
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(payload);
    drop(stdin);

    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Runs the hook and checks the promises every hook call keeps: it exits
/// with 0 and prints nothing, whatever happened inside.
fn hook(home: &Path, event: &str, payload: &[u8]) {
    let (exit_code, stdout, stderr) = run_hook(home, event, payload);
    assert_eq!(exit_code, Some(0), "exit code of 'hook claude {event}'");
    assert_eq!(stdout, "", "stdout of 'hook claude {event}'");
    assert_eq!(stderr, "", "stderr of 'hook claude {event}'");
}

/// The log of one home folder: one entry per line, without the timestamp
/// each line starts with.
fn log_lines(home: &Path) -> Vec<String> {
    let text = fs::read_to_string(home.join("yourturn.log")).unwrap_or_default();
    text.lines()
        .map(|line| match line.split_once(' ') {
            Some((_timestamp, message)) => message.to_string(),
            None => line.to_string(),
        })
        .collect()
}

/// Waits up to five seconds for a line to show up in the log. The worker is
/// a detached process, so its lines arrive after the hook has returned.
fn wait_for_log_line(home: &Path, expected: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if log_lines(home).iter().any(|line| line == expected) {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Waits until every worker started by these tests has exited.
///
/// The hook starts a worker and returns at once. The worker reads
/// `config.toml` a moment later. If the test had removed its home folder by
/// then, the worker would find no config, use the defaults, and really ring
/// and notify. So a home folder is only removed after this.
fn wait_for_workers() {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match a_worker_is_running() {
            Some(false) => return,
            Some(true) => thread::sleep(Duration::from_millis(50)),
            None => {
                // `ps` could not tell us. A worker with nothing to play is
                // gone within milliseconds, so this is a generous wait.
                thread::sleep(Duration::from_secs(2));
                return;
            }
        }
    }
    panic!("a worker started by these tests is still running after 5 seconds");
}

/// Asks `ps` whether a worker of the program under test is running.
/// `None` means `ps` could not be run.
fn a_worker_is_running() -> Option<bool> {
    // Every running process with its full command line, one per line.
    let output = Command::new("ps")
        .args(["-A", "-ww", "-o", "args="])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let processes = String::from_utf8_lossy(&output.stdout);

    // A worker's command line is the program's path, then `__worker`.
    // Depending on the system that path is as we ran it or has its symlinks
    // resolved, so look for both.
    let resolved = fs::canonicalize(YOURTURN).unwrap_or_else(|_| PathBuf::from(YOURTURN));
    let resolved = resolved.to_string_lossy();
    let found = processes.lines().any(|line| {
        line.contains(" __worker ") && (line.contains(YOURTURN) || line.contains(&*resolved))
    });
    Some(found)
}

/// Writes a `now-playing` file that names this test process as the owner of
/// the speakers, in the format `speakers.rs` writes: the process id, a
/// number and the session, on three lines. The test process is alive, so
/// yourturn sees the speakers as busy. Returns what was written.
fn occupy_speakers(home: &Path) -> String {
    let ticket = format!("{}\n{}\n{}", std::process::id(), 1, "another-session");
    fs::write(home.join("now-playing"), &ticket).unwrap();
    ticket
}

/// A payload in the shape Claude Code sends, with the given background tasks.
fn payload(hook_event_name: &str, background_tasks: Value) -> Vec<u8> {
    let payload = json!({
        "session_id": "session-1",
        "transcript_path": "/tmp/transcript.jsonl",
        "cwd": "/work/shop",
        "permission_mode": "default",
        "hook_event_name": hook_event_name,
        "stop_hook_active": false,
        "background_tasks": background_tasks
    });
    payload.to_string().into_bytes()
}

/// This many background agents that are still running.
fn running_agents(count: usize) -> Value {
    let agents: Vec<Value> = (1..=count)
        .map(|number| {
            json!({
                "id": format!("agent-{number}"),
                "type": "subagent",
                "status": "running",
                "description": "Look into the tests",
                "agent_type": "general-purpose"
            })
        })
        .collect();
    Value::Array(agents)
}

// ---------------------------------------------------------------------------
// A `done` call
// ---------------------------------------------------------------------------

#[test]
fn a_finished_stop_is_announced() {
    let home = temp_home("finished", QUIET);
    hook(&home, "done", &payload("Stop", json!([])));
    assert_eq!(log_lines(&home), ["hook claude done project=\"shop\""]);
    remove_home(&home);
}

#[test]
fn an_in_between_stop_is_skipped_when_the_setting_is_absent() {
    // `QUIET` does not mention `while_working`, so the default applies.
    let home = temp_home("absent", QUIET);
    hook(&home, "done", &payload("Stop", running_agents(1)));
    hook(&home, "done", &payload("Stop", running_agents(2)));
    assert_eq!(
        log_lines(&home),
        [
            "hook claude done skipped: 1 background agent still working \
             (while_working = silent) project=\"shop\"",
            "hook claude done skipped: 2 background agents still working \
             (while_working = silent) project=\"shop\"",
        ]
    );
    remove_home(&home);
}

#[test]
fn an_in_between_stop_is_skipped_in_silent_mode() {
    let config = format!("{QUIET}while_working = \"silent\"\n");
    let home = temp_home("silent", &config);
    hook(&home, "done", &payload("Stop", running_agents(1)));
    hook(&home, "done", &payload("Stop", running_agents(2)));
    assert_eq!(
        log_lines(&home),
        [
            "hook claude done skipped: 1 background agent still working \
             (while_working = silent) project=\"shop\"",
            "hook claude done skipped: 2 background agents still working \
             (while_working = silent) project=\"shop\"",
        ]
    );
    remove_home(&home);
}

#[test]
fn an_in_between_stop_becomes_working_in_sound_mode() {
    // `sound = false` wins in the worker, so nothing is played here. The
    // hook's own decision is what this test reads from the log.
    let config = format!("{QUIET}while_working = \"sound\"\n");
    let home = temp_home("sound", &config);
    hook(&home, "done", &payload("Stop", running_agents(1)));
    hook(&home, "done", &payload("Stop", running_agents(2)));
    assert_eq!(
        log_lines(&home),
        [
            "hook claude working project=\"shop\" (1 background agent still working)",
            "hook claude working project=\"shop\" (2 background agents still working)",
        ]
    );
    remove_home(&home);
}

#[test]
fn an_in_between_stop_is_announced_in_done_mode() {
    let config = format!("{QUIET}while_working = \"done\"\n");
    let home = temp_home("done", &config);
    hook(&home, "done", &payload("Stop", running_agents(1)));
    hook(&home, "done", &payload("Stop", running_agents(2)));
    assert_eq!(
        log_lines(&home),
        [
            "hook claude done project=\"shop\" \
             (1 background agent still working, while_working = done)",
            "hook claude done project=\"shop\" \
             (2 background agents still working, while_working = done)",
        ]
    );
    remove_home(&home);
}

#[test]
fn a_stop_from_inside_a_subagent_is_skipped() {
    // Even in the mode that rings on every stop.
    let config = format!("{QUIET}while_working = \"done\"\n");
    let home = temp_home("subagent", &config);

    // The real shape: a subagent's stop names the subagent, and lists it as
    // still running.
    let payload = json!({
        "session_id": "session-1",
        "cwd": "/work/shop",
        "hook_event_name": "SubagentStop",
        "stop_hook_active": false,
        "agent_id": "agent-2",
        "agent_type": "general-purpose",
        "background_tasks": running_agents(2)
    });
    hook(&home, "done", payload.to_string().as_bytes());
    assert_eq!(
        log_lines(&home),
        ["hook claude done skipped: sent from inside a subagent project=\"shop\""]
    );
    remove_home(&home);
}

#[test]
fn a_broken_config_keeps_an_in_between_stop_silent() {
    // The key is misspelled, so the whole file is refused. The hook says so
    // in the log and carries on with the default, which is silent.
    let config = format!("{QUIET}while_workin = \"sound\"\n");
    let home = temp_home("broken-config", &config);
    hook(&home, "done", &payload("Stop", running_agents(1)));

    let lines = log_lines(&home);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("config.toml is not valid"), "{lines:?}");
    assert!(lines[0].contains("while_workin"), "{lines:?}");
    assert!(
        lines[0].ends_with("; using the default settings"),
        "{lines:?}"
    );
    assert_eq!(
        lines[1],
        "hook claude done skipped: 1 background agent still working \
         (while_working = silent) project=\"shop\""
    );
    remove_home(&home);
}

#[test]
fn a_done_call_without_a_payload_is_announced() {
    // Nothing on standard input at all. When in doubt, it is your turn.
    let home = temp_home("empty-stdin", QUIET);
    hook(&home, "done", b"");
    assert_eq!(log_lines(&home), ["hook claude done project=\"\""]);
    remove_home(&home);
}

#[test]
fn a_done_call_with_garbage_as_payload_is_announced() {
    let home = temp_home("garbage", QUIET);
    // Bytes that are not even text, and text that is not JSON.
    hook(&home, "done", &[0xff, 0xfe, 0x00, b'{', 0x80, b'\n']);
    hook(&home, "done", b"{ \"background_tasks\": [ this is not JSON");
    assert_eq!(
        log_lines(&home),
        [
            "hook claude done project=\"\"",
            "hook claude done project=\"\"",
        ]
    );
    remove_home(&home);
}

// ---------------------------------------------------------------------------
// The other events
// ---------------------------------------------------------------------------

#[test]
fn attention_does_not_care_about_background_agents() {
    let home = temp_home("attention", QUIET);
    hook(&home, "attention", &payload("Notification", json!([])));
    hook(
        &home,
        "attention",
        &payload("Notification", running_agents(2)),
    );
    // The same line with and without running background agents.
    assert_eq!(
        log_lines(&home),
        [
            "hook claude attention project=\"shop\"",
            "hook claude attention project=\"shop\"",
        ]
    );
    remove_home(&home);
}

#[test]
fn prompt_does_not_care_about_background_agents() {
    let home = temp_home("prompt", QUIET);
    hook(&home, "prompt", &payload("UserPromptSubmit", json!([])));
    hook(
        &home,
        "prompt",
        &payload("UserPromptSubmit", running_agents(2)),
    );
    // The same line with and without running background agents.
    assert_eq!(
        log_lines(&home),
        [
            "hook claude prompt project=\"shop\" stopped_playback=false",
            "hook claude prompt project=\"shop\" stopped_playback=false",
        ]
    );
    remove_home(&home);
}

#[test]
fn working_is_not_an_event_an_agent_can_send() {
    // Sound is on and the speakers are busy. If this call wrongly started a
    // worker, the worker would log which sound it chose and that it skipped
    // it, without opening an audio device. So the log would give it away.
    let home = temp_home("working-event", WORKING_SOUND_ON);
    occupy_speakers(&home);
    hook(&home, "working", &payload("Stop", running_agents(1)));

    // Give a worker, if there is one, the time to write its lines.
    thread::sleep(Duration::from_millis(300));
    wait_for_workers();
    assert_eq!(log_lines(&home), ["hook claude: unknown event 'working'"]);

    fs::remove_file(home.join("now-playing")).unwrap();
    remove_home(&home);
}

// ---------------------------------------------------------------------------
// The speakers
// ---------------------------------------------------------------------------

#[test]
fn a_working_sound_is_skipped_while_another_sound_plays() {
    let home = temp_home("speakers-busy", WORKING_SOUND_ON);
    let ticket = occupy_speakers(&home);
    hook(&home, "done", &payload("Stop", running_agents(1)));

    // The worker writes its lines after the hook has returned.
    let skipped = "skipped the working sound for \"shop\": another sound is playing";
    assert!(wait_for_log_line(&home, skipped), "{:?}", log_lines(&home));
    wait_for_workers();

    // The hook and the worker are two processes, so the order of their
    // lines is not fixed. Check that these three are there, and no others.
    let lines = log_lines(&home);
    let expected = [
        "hook claude working project=\"shop\" (1 background agent still working)",
        "chose the built-in default tick (no sound set) for cwd=\"/work/shop\"",
        skipped,
    ];
    for line in expected {
        assert!(lines.iter().any(|logged| logged == line), "{lines:?}");
    }
    assert_eq!(lines.len(), expected.len(), "{lines:?}");

    // The other sound still owns the speakers: the tick did not take over.
    let now_playing = fs::read_to_string(home.join("now-playing")).unwrap();
    assert_eq!(now_playing, ticket);

    fs::remove_file(home.join("now-playing")).unwrap();
    remove_home(&home);
}
