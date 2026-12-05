//! Who may use the speakers right now.
//!
//! Several agents can finish close together. Their sounds must not play on
//! top of each other, so only one player owns the speakers at a time:
//!
//! * The owner writes a ticket into the `now-playing` file and plays for as
//!   long as that file still holds its ticket.
//! * A player that finds the speakers busy waits its turn. If the wait gets
//!   long, it takes over and the older sound fades out.
//! * A `working` sound is the exception: it does not wait behind a sound
//!   that is playing. It is skipped (see `busy`).
//! * Sending a prompt in a session silences that session's sound, playing or
//!   still waiting. Other sessions are left alone.
//!
//! Everything is plain files, so it works the same on every platform and
//! there is no background service.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::paths;

/// How long a sound may keep the speakers while another one is waiting.
const MAX_SHARE: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(150);
/// Stop markers older than this are deleted.
const MARKER_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// Proof that this process owns the speakers.
pub struct Ticket {
    text: String,
}

/// Waits for the speakers and claims them for `session`.
///
/// Returns `None` when the sound is no longer wanted: the user already sent
/// a prompt in that session (or ran `yourturn stop`) after `since`.
pub fn claim(session: &str, since: SystemTime) -> Result<Option<Ticket>, String> {
    fs::create_dir_all(paths::base_dir()).map_err(|err| err.to_string())?;
    let text = format!("{}\n{}\n{}", std::process::id(), unique_number(), session);
    let path = paths::now_playing_file();

    loop {
        if was_stopped(session, since) {
            return Ok(None);
        }

        // `create_new` succeeds only if the file does not exist, so two
        // players can never both think they got the speakers.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())
                    .map_err(|err| err.to_string())?;
                return Ok(Some(Ticket { text }));
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(format!("cannot claim the speakers: {err}")),
        }

        // Busy. Wait, unless the owner crashed or has had the speakers for
        // long enough. Timing the owner (not our own wait) means that when
        // several sounds queue up, each one still gets its full share.
        if owner_is_gone() || owner_age().is_some_and(|age| age >= MAX_SHARE) {
            fs::write(&path, &text).map_err(|err| err.to_string())?;
            // Another waiting player may have taken over at the same moment.
            // The last writer wins; give it a moment, then check it was us.
            thread::sleep(POLL);
            if fs::read_to_string(&path).is_ok_and(|current| current == text) {
                return Ok(Some(Ticket { text }));
            }
            continue;
        }
        thread::sleep(POLL);
    }
}

/// True when another sound owns the speakers right now.
///
/// A `now-playing` file left behind by a player that crashed does not count:
/// nothing is playing then, and the next player may take the speakers. That
/// needs a way to ask whether a process exists, which only the unix build
/// has. Elsewhere a leftover file counts as busy until the next `done` or
/// `attention` sound takes it over.
pub fn busy() -> bool {
    current_owner().is_some_and(|owner| process_exists(owner.pid))
}

impl Ticket {
    /// True while nobody stopped us or took over.
    pub fn is_valid(&self) -> bool {
        fs::read_to_string(paths::now_playing_file()).is_ok_and(|current| current == self.text)
    }

    /// Frees the speakers for the next player.
    pub fn release(self) {
        if self.is_valid() {
            let _ = fs::remove_file(paths::now_playing_file());
        }
    }
}

/// Silences the sound of one session. Returns true if it was playing.
/// An empty session means "unknown", which silences everything.
pub fn stop_session(session: &str) -> bool {
    if session.is_empty() {
        return stop_all();
    }
    leave_marker(session);
    let playing = current_owner().is_some_and(|owner| owner.session == session);
    if playing {
        let _ = fs::remove_file(paths::now_playing_file());
    }
    playing
}

/// Silences everything. Returns true if something was playing.
pub fn stop_all() -> bool {
    leave_marker(ALL_SESSIONS);
    fs::remove_file(paths::now_playing_file()).is_ok()
}

// ---------------------------------------------------------------------------
// Stop markers: an empty file per session, whose modification time says
// "a stop was requested at this moment". Waiting players check it.
// ---------------------------------------------------------------------------

const ALL_SESSIONS: &str = "_all";

fn markers_dir() -> PathBuf {
    paths::base_dir().join("stops")
}

fn marker_file(session: &str) -> PathBuf {
    // Session ids come from outside, so only keep characters that are safe
    // in a file name.
    let safe: String = session
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect();
    markers_dir().join(if safe.is_empty() {
        "_unknown".to_string()
    } else {
        safe
    })
}

fn leave_marker(session: &str) {
    let _ = fs::create_dir_all(markers_dir());
    let _ = fs::write(marker_file(session), "");
    delete_old_markers();
}

fn was_stopped(session: &str, since: SystemTime) -> bool {
    let stopped_after = |path: PathBuf| {
        fs::metadata(path)
            .and_then(|meta| meta.modified())
            .is_ok_and(|time| time > since)
    };
    stopped_after(marker_file(ALL_SESSIONS))
        || (!session.is_empty() && stopped_after(marker_file(session)))
}

fn delete_old_markers() {
    let Ok(entries) = fs::read_dir(markers_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let age = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if age.is_some_and(|age| age > MARKER_LIFETIME) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// The current owner
// ---------------------------------------------------------------------------

struct Owner {
    pid: u32,
    session: String,
}

fn current_owner() -> Option<Owner> {
    let text = fs::read_to_string(paths::now_playing_file()).ok()?;
    let mut lines = text.splitn(3, '\n');
    let pid = lines.next()?.parse().ok()?;
    let _unique = lines.next()?;
    let session = lines.next()?.to_string();
    Some(Owner { pid, session })
}

/// How long the current owner has had the speakers.
fn owner_age() -> Option<Duration> {
    fs::metadata(paths::now_playing_file())
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()
}

/// True when the file names an owner whose process no longer exists.
fn owner_is_gone() -> bool {
    current_owner().is_some_and(|owner| !process_exists(owner.pid))
}

#[cfg(unix)]
fn process_exists(pid: u32) -> bool {
    // Signal 0 sends nothing; it only asks "could I signal this process?".
    // SAFETY: kill() with signal 0 has no effect on any process.
    let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
    // "Not permitted" still means the process exists.
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn process_exists(_pid: u32) -> bool {
    true // Unknown here; the MAX_SHARE take-over covers a crashed owner.
}

fn unique_number() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}
