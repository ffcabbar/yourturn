//! Playing sound.
//!
//! Decoding and playback happen inside this program (the `rodio` crate), so
//! mp3, wav, flac, ogg, m4a and aiff behave the same on every platform.

use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rodio::cpal::BufferSize;
use rodio::source::{SineWave, Source};
use rodio::stream::{DeviceSinkError, MixerDeviceSink};
use rodio::{Decoder, DeviceSinkBuilder, Player};

use crate::event::Event;

/// File types we try to play when a folder is given.
const EXTENSIONS: [&str; 8] = ["mp3", "wav", "flac", "ogg", "oga", "m4a", "aiff", "aif"];

/// How often the player checks whether it should stop.
const TICK: Duration = Duration::from_millis(100);

/// What to play.
pub enum Sound {
    /// A sound file chosen by the user.
    File(PathBuf),
    /// A sound that ships inside the program: a recording, or a default.
    BuiltIn(&'static str),
}

/// How a sound ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It played to its end.
    Finished,
    /// Somebody asked us to stop (a new prompt, a newer sound, `yourturn stop`).
    Stopped,
    /// It reached the `max_seconds` limit.
    Capped,
}

/// Plays `sound` and blocks until it ends.
///
/// It ends early when `max` has passed or when `keep_going` returns false
/// (somebody asked us to stop). An early end fades out instead of cutting.
pub fn play(
    sound: &Sound,
    volume: f32,
    max: Option<Duration>,
    keep_going: impl Fn() -> bool,
) -> Result<Outcome, String> {
    let mut device = open_device()?;
    device.log_on_drop(false);

    let player = Player::connect_new(device.mixer());
    player.set_volume(volume);

    match sound {
        Sound::File(path) => {
            let file =
                File::open(path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
            let decoder = Decoder::try_from(file)
                .map_err(|err| format!("cannot decode {}: {err}", path.display()))?;
            player.append(decoder);
        }
        Sound::BuiltIn(name) => {
            let recording = RECORDINGS.iter().find(|(recorded, _, _)| recorded == name);
            if let Some((_, _, data)) = recording {
                let decoder = Decoder::new(Cursor::new(*data))
                    .map_err(|err| format!("cannot decode the built-in '{name}': {err}"))?;
                player.append(decoder);
            } else {
                for (frequency, millis) in default_notes(name) {
                    player.append(note(frequency, millis));
                }
            }
        }
    }

    let started = Instant::now();
    let mut outcome = Outcome::Finished;
    while !player.empty() {
        if !keep_going() {
            outcome = Outcome::Stopped;
        } else if max.is_some_and(|max| started.elapsed() >= max) {
            outcome = Outcome::Capped;
        }
        if outcome != Outcome::Finished {
            fade_out(&player, volume);
            break;
        }
        thread::sleep(TICK);
    }

    // Give the sound card a moment to play the last buffered samples.
    thread::sleep(Duration::from_millis(200));
    Ok(outcome)
}

/// Opens the default output device (speakers, headphones, ...).
fn open_device() -> Result<MixerDeviceSink, String> {
    let describe =
        |err: DeviceSinkError| format!("cannot open the audio device: {}", with_causes(&err));

    // First try rodio's preferred settings (a fixed buffer of about 50 ms).
    let first_error = match DeviceSinkBuilder::from_default_device().and_then(|b| b.open_stream()) {
        Ok(device) => return Ok(device),
        Err(err) => err,
    };

    // Some devices reject that buffer size (Bluetooth headphones such as
    // AirPods allow at most 960 frames). Let the device choose its own.
    DeviceSinkBuilder::from_default_device()
        .map(|builder| builder.with_buffer_size(BufferSize::Default))
        .and_then(|builder| builder.open_stream())
        .map_err(|_| describe(first_error))
}

/// An error message followed by the errors that caused it.
fn with_causes(err: &dyn std::error::Error) -> String {
    let mut message = err.to_string();
    let mut cause = err.source();
    while let Some(err) = cause {
        message.push_str(&format!(": {err}"));
        cause = err.source();
    }
    message
}

/// Lowers the volume to zero over about a third of a second, then stops.
fn fade_out(player: &Player, volume: f32) {
    for step in (0..10).rev() {
        player.set_volume(volume * step as f32 / 10.0);
        thread::sleep(Duration::from_millis(35));
    }
    player.stop();
}

/// Short recordings that ship inside the program, as (name, description,
/// mp3 data). Where each one comes from is in CREDITS.md.
const RECORDINGS: [(&str, &str, &[u8]); 5] = [
    (
        "lion",
        "a lion's roar",
        include_bytes!("../assets/sounds/lion.mp3"),
    ),
    (
        "gong",
        "a deep gong",
        include_bytes!("../assets/sounds/gong.mp3"),
    ),
    (
        "rooster",
        "a rooster crowing",
        include_bytes!("../assets/sounds/rooster.mp3"),
    ),
    (
        "applause",
        "a small crowd clapping",
        include_bytes!("../assets/sounds/applause.mp3"),
    ),
    (
        "scream",
        "the Wilhelm scream from the movies",
        include_bytes!("../assets/sounds/scream.mp3"),
    ),
];

/// The built-in sounds you can choose by name, as (name, description).
pub fn built_in_sounds() -> Vec<(&'static str, &'static str)> {
    RECORDINGS
        .iter()
        .map(|(name, about, _)| (*name, *about))
        .collect()
}

/// The built-in sound list's own copy of `name`, if there is such a sound.
pub fn built_in(name: &str) -> Option<&'static str> {
    built_in_sounds()
        .into_iter()
        .map(|(built_in, _)| built_in)
        .find(|built_in| *built_in == name)
}

/// The sound used when nothing is configured for an event. These three are
/// not recordings: a note or two each, generated by the program.
pub fn default_built_in(event: Event) -> &'static str {
    match event {
        Event::Attention => DEFAULT_ATTENTION,
        Event::Working => DEFAULT_WORKING,
        Event::Done | Event::Prompt => DEFAULT_DONE,
    }
}

const DEFAULT_DONE: &str = "default chime";
const DEFAULT_ATTENTION: &str = "default knock";
const DEFAULT_WORKING: &str = "default tick";

/// True when `name` is one of the built-in sounds.
pub fn is_built_in(name: &str) -> bool {
    built_in(name).is_some()
}

/// The notes of a default sound, as (frequency in Hz, length in ms).
fn default_notes(name: &str) -> Vec<(f32, u64)> {
    match name {
        // Two equal short notes: "hey, I need you".
        DEFAULT_ATTENTION => vec![(880.0, 130), (880.0, 260)],
        // One short low note: "still busy, not your turn yet". It is shorter
        // and lower than the chime, so the two are easy to tell apart.
        DEFAULT_WORKING => vec![(523.25, 110)],
        // Two rising notes: "finished".
        _ => vec![(659.25, 140), (987.77, 420)],
    }
}

/// One soft bell-like note: a sine wave that fades away.
fn note(frequency: f32, millis: u64) -> impl Source + Send + 'static {
    let length = Duration::from_millis(millis);
    SineWave::new(frequency)
        .take_duration(length)
        .fade_out(length)
        .fade_in(Duration::from_millis(8))
        .amplify(0.35)
}

/// Checks that a sound file can really be decoded, without playing it.
///
/// A file can have the right name and still be unplayable: a damaged
/// download, or a codec that is not built in (Opus, Apple Lossless). Some
/// damaged files even crash the decoder, so the check runs where a crash is
/// caught and reported as an ordinary error.
pub fn check_playable(path: &Path) -> Result<(), String> {
    let file = File::open(path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;

    // Keep the decoder's crash message off the screen while we test.
    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let outcome = std::panic::catch_unwind(|| {
        // Decode the first second; a file that gets this far plays.
        Decoder::try_from(file).map(|decoder| decoder.take(48_000).count())
    });
    std::panic::set_hook(old_hook);

    match outcome {
        Ok(Ok(samples)) if samples > 0 => Ok(()),
        Ok(Ok(_)) => Err(format!(
            "cannot play {}: it has no sound in it",
            path.display()
        )),
        Ok(Err(err)) => Err(format!("cannot play {}: {err}", path.display())),
        Err(_) => Err(format!(
            "cannot play {}: the file is damaged",
            path.display()
        )),
    }
}

/// Resolves what the user configured into one playable file.
/// A folder means "pick one of the sound files inside at random".
pub fn pick_file(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    if path.is_file() {
        return Ok(path.to_path_buf());
    }

    let entries =
        fs::read_dir(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_sound_file(path))
        .collect();
    files.sort();

    if files.is_empty() {
        return Err(format!("no sound files in {}", path.display()));
    }
    // Good enough randomness for choosing a song: the clock's nanoseconds.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let index = nanos as usize % files.len();
    Ok(files.swap_remove(index))
}

fn is_sound_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| EXTENSIONS.contains(&ext.to_lowercase().as_str()))
}

/// Sounds that come with the operating system, as (name, file).
/// `yourturn sound done glass` can use them by name.
pub fn system_sounds() -> Vec<(String, PathBuf)> {
    let folders: &[&str] = if cfg!(target_os = "macos") {
        &["~/Library/Sounds", "/System/Library/Sounds"]
    } else if cfg!(target_os = "linux") {
        &["/usr/share/sounds/freedesktop/stereo", "/usr/share/sounds"]
    } else {
        &[]
    };

    let mut sounds: Vec<(String, PathBuf)> = Vec::new();
    for folder in folders {
        let Ok(entries) = fs::read_dir(crate::paths::expand_tilde(folder)) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            let name = name.to_lowercase();
            // An earlier folder wins, so your own sounds can replace system ones.
            if path.is_file() && is_sound_file(&path) && !sounds.iter().any(|(n, _)| *n == name) {
                sounds.push((name, path));
            }
        }
    }
    sounds.sort();
    sounds
}

/// Finds a system sound by name, ignoring upper and lower case.
pub fn find_system_sound(name: &str) -> Option<PathBuf> {
    let name = name.to_lowercase();
    system_sounds()
        .into_iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_has_its_own_default_sound() {
        let done = default_built_in(Event::Done);
        let attention = default_built_in(Event::Attention);
        let working = default_built_in(Event::Working);
        assert_ne!(done, attention);
        assert_ne!(done, working);
        assert_ne!(attention, working);
    }

    #[test]
    fn the_working_tick_is_shorter_and_lower_than_the_done_chime() {
        let tick = default_notes(default_built_in(Event::Working));
        let chime = default_notes(default_built_in(Event::Done));
        assert_eq!(tick.len(), 1);

        let length = |notes: &[(f32, u64)]| notes.iter().map(|(_, millis)| millis).sum::<u64>();
        assert!(length(&tick) < length(&chime));
        // Lower than every note of the chime.
        assert!(chime.iter().all(|(frequency, _)| tick[0].0 < *frequency));
    }

    #[test]
    fn default_sounds_are_not_built_in_names_you_can_choose() {
        // "default tick" has a space in it on purpose: it can never collide
        // with a built-in recording chosen by name.
        assert!(!is_built_in(default_built_in(Event::Working)));
    }
}
