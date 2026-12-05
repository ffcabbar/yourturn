//! The worker: the part that actually notifies and plays.
//!
//! A hook must return immediately, but a song can last minutes. So the hook
//! starts this worker as a separate, detached process and exits.

use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::audio::{self, Sound};
use crate::config::Config;
use crate::event::Event;
use crate::{hook, log, notify, paths, speakers};

/// One event to announce.
pub struct Job {
    pub event: Event,
    /// Short agent name: "claude" or "codex".
    pub agent: String,
    /// The folder the agent works in, or empty when unknown.
    pub cwd: String,
    /// The agent's session id, or empty when unknown.
    pub session: String,
}

impl Job {
    /// The project's folder name, used in notifications and the log.
    pub fn project(&self) -> String {
        Path::new(&self.cwd)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Starts a detached worker process and returns without waiting for it.
pub fn spawn(job: &Job) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("cannot find myself: {err}"))?;

    let mut command = Command::new(exe);
    command
        .args([
            "__worker",
            job.event.name(),
            &job.agent,
            &job.cwd,
            &job.session,
        ])
        // The agent waits while anything holds the hook's output pipes open,
        // so the worker must not inherit them.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    detach(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("cannot start the player: {err}"))
}

/// Puts the child in its own session, so it survives when the hook's process
/// group is cleaned up after the hook returns.
#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: the closure runs in the child between fork and exec. It only
    // calls setsid(), which is async-signal-safe and touches no shared memory.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn detach(_command: &mut Command) {}

/// Runs a job in this process: notify first, then play.
pub fn run(job: &Job) -> Result<(), String> {
    let started = SystemTime::now();
    // A typo in the config file should not cost you the notification:
    // say so in the log and carry on with the defaults.
    let config = Config::load().unwrap_or_else(|err| {
        log::write(&format!("{err}; using the default settings"));
        Config::default()
    });

    // The notification runs on its own thread so the sound starts right away.
    let notifier = wants_notification(job.event, &config).then(|| {
        let (title, body) = notification_text(job);
        thread::spawn(move || match notify::send(&title, &body) {
            Ok(how) => log::write(&format!("notified via {how}")),
            Err(err) => log::write(&format!("notification failed: {err}")),
        })
    });

    let played = if config.sound {
        play(job, &config, started)
    } else {
        Ok(())
    };

    if let Some(notifier) = notifier {
        let _ = notifier.join();
    }
    played
}

/// A `working` event never notifies, whatever `notify` says: the agent only
/// paused, and a "your turn" banner would not be true.
fn wants_notification(event: Event, config: &Config) -> bool {
    config.notify && event != Event::Working
}

fn play(job: &Job, config: &Config, started: SystemTime) -> Result<(), String> {
    let (configured, rule) = config.sound_for(job.event, &job.cwd);
    let default = audio::default_built_in(job.event);
    let fallback = Sound::BuiltIn(default);
    let sound = match configured {
        // A built-in sound, chosen by name.
        Some(name) if audio::is_built_in(name) => {
            Sound::BuiltIn(audio::built_in(name).unwrap_or(default))
        }
        // A file, a folder of files, or the name of a system sound.
        Some(path) => match resolve_file(path) {
            Ok(file) => Sound::File(file),
            Err(err) => {
                // A missing or damaged file should not mean silence.
                log::write(&format!("{err}; playing the default sound instead"));
                Sound::BuiltIn(default)
            }
        },
        None => Sound::BuiltIn(default),
    };
    let what = match &sound {
        Sound::File(path) => path.display().to_string(),
        Sound::BuiltIn(name) => format!("the built-in {name}"),
    };
    let project = job.project();
    log::write(&format!("chose {what} ({rule}) for cwd={:?}", job.cwd));

    // A `working` sound only says "not your turn yet". It is not worth
    // waiting for, and it must never cut off another session's song, which
    // waiting would do after 15 seconds. So when the speakers are busy it
    // is skipped. The speakers can still become busy between this check and
    // the claim below; then the tick waits like any other sound. That is
    // rare enough to accept, so there is no lock around the two steps.
    if job.event == Event::Working && speakers::busy() {
        log::write(&format!(
            "skipped the working sound for {project:?}: another sound is playing"
        ));
        return Ok(());
    }

    // Wait for our turn on the speakers.
    let Some(ticket) = speakers::claim(&job.session, started)? else {
        log::write(&format!(
            "skipped {what} for {project:?}: a prompt was sent first"
        ));
        return Ok(());
    };

    log::write(&format!("playing {what} for {project:?}"));
    let max = (config.max_seconds > 0).then(|| Duration::from_secs(config.max_seconds));
    let volume = config.volume();
    let mut result = audio::play(&sound, volume, max, || ticket.is_valid());
    // A file that turns out to be unplayable should not mean silence either.
    if let (Sound::File(_), Err(err)) = (&sound, &result) {
        log::write(&format!("{err}; playing the default sound instead"));
        result = audio::play(&fallback, volume, max, || ticket.is_valid());
    }
    ticket.release();

    let outcome = result?;
    log::write(&format!("playback ended for {project:?}: {outcome:?}"));
    Ok(())
}

fn notification_text(job: &Job) -> (String, String) {
    let agent = hook::display_name(&job.agent);
    let project = job.project();

    let title = match job.event {
        Event::Attention => format!("{agent} needs you"),
        // `Working` is listed only to make the match complete; `run` never
        // asks for its text.
        Event::Done | Event::Working | Event::Prompt => format!("{agent} is done"),
    };
    let body = match (job.event, project.is_empty()) {
        (Event::Attention, true) => "Waiting for your answer.".to_string(),
        (Event::Attention, false) => format!("Waiting for your answer in {project}."),
        (_, true) => "Your turn.".to_string(),
        (_, false) => format!("Your turn in {project}."),
    };
    (title, body)
}

/// Turns a configured sound into one file that is known to play.
fn resolve_file(configured: &str) -> Result<std::path::PathBuf, String> {
    let path = paths::expand_tilde(configured);
    let file = match audio::find_system_sound(configured) {
        Some(system_sound) if !path.exists() => system_sound,
        _ => audio::pick_file(&path)?,
    };
    audio::check_playable(&file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_working_event_never_notifies() {
        let config = Config::default();
        assert!(config.notify);
        assert!(wants_notification(Event::Done, &config));
        assert!(wants_notification(Event::Attention, &config));
        assert!(!wants_notification(Event::Working, &config));
    }

    #[test]
    fn notify_off_silences_every_notification() {
        let config = Config {
            notify: false,
            ..Config::default()
        };
        assert!(!wants_notification(Event::Done, &config));
        assert!(!wants_notification(Event::Attention, &config));
        assert!(!wants_notification(Event::Working, &config));
    }
}
