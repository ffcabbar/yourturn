//! Playing sound.
//!
//! Decoding and playback happen inside this program (the `rodio` crate), so
//! mp3, wav, flac, ogg, m4a and aiff behave the same on every platform.

use std::fs::{self, File};
use std::io::Cursor;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rodio::cpal::BufferSize;
use rodio::source::{Function, SignalGenerator, Source};
use rodio::stream::{DeviceSinkError, MixerDeviceSink};
use rodio::{Decoder, DeviceSinkBuilder, Player};

use crate::event::Event;

/// File types we try to play when a folder is given.
const EXTENSIONS: [&str; 8] = ["mp3", "wav", "flac", "ogg", "oga", "m4a", "aiff", "aif"];

/// Sample rate of the generated built-in sounds.
const SAMPLE_RATE: NonZero<u32> = NonZero::new(48_000).unwrap();

/// How often the player checks whether it should stop.
const TICK: Duration = Duration::from_millis(100);

/// What to play.
pub enum Sound {
    /// A sound file chosen by the user.
    File(PathBuf),
    /// One of the sounds yourturn generates itself, by name.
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
                for (wave, frequency, millis) in built_in_notes(name) {
                    player.append(note(wave, frequency, millis));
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

/// The sounds yourturn generates itself, as (name, description). No audio
/// data: they are a few notes each.
const BUILT_IN: [(&str, &str); 7] = [
    ("chime", "two rising notes (the default for done)"),
    ("knock", "two short equal notes (the default for attention)"),
    ("bell", "one long ringing note"),
    ("ping", "a short high blip"),
    ("success", "a quick rising major chord"),
    ("arcade", "a retro game power-up"),
    ("alarm", "two tones back and forth, hard to miss"),
];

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

/// Every built-in sound, generated and recorded, as (name, description).
pub fn built_in_sounds() -> Vec<(&'static str, &'static str)> {
    let recorded = RECORDINGS.iter().map(|(name, about, _)| (*name, *about));
    BUILT_IN.iter().copied().chain(recorded).collect()
}

/// The built-in sound list's own copy of `name`, if there is such a sound.
pub fn built_in(name: &str) -> Option<&'static str> {
    built_in_sounds()
        .into_iter()
        .map(|(built_in, _)| built_in)
        .find(|built_in| *built_in == name)
}

/// The built-in sound used when nothing is configured for an event.
pub fn default_built_in(event: Event) -> &'static str {
    match event {
        Event::Attention => "knock",
        Event::Done | Event::Prompt => "chime",
    }
}

/// True when `name` is one of the built-in sounds.
pub fn is_built_in(name: &str) -> bool {
    built_in(name).is_some()
}

/// The notes of a built-in sound, as (waveform, frequency in Hz, length in ms).
fn built_in_notes(name: &str) -> Vec<(Function, f32, u64)> {
    use Function::{Sine, Square, Triangle};
    match name {
        "knock" => vec![(Sine, 880.0, 130), (Sine, 880.0, 260)],
        "bell" => vec![(Sine, 1046.5, 1400)],
        "ping" => vec![(Sine, 1760.0, 180)],
        "success" => vec![
            (Triangle, 523.25, 110),
            (Triangle, 659.25, 110),
            (Triangle, 783.99, 110),
            (Triangle, 1046.5, 420),
        ],
        "arcade" => vec![
            (Square, 523.25, 70),
            (Square, 659.25, 70),
            (Square, 783.99, 70),
            (Square, 1046.5, 70),
            (Square, 1318.5, 70),
            (Square, 1568.0, 260),
        ],
        "alarm" => vec![
            (Square, 880.0, 160),
            (Square, 660.0, 160),
            (Square, 880.0, 160),
            (Square, 660.0, 160),
            (Square, 880.0, 160),
            (Square, 660.0, 320),
        ],
        // "chime", and anything unknown.
        _ => vec![(Sine, 659.25, 140), (Sine, 987.77, 420)],
    }
}

/// One note that fades away, like a struck bell.
fn note(wave: Function, frequency: f32, millis: u64) -> impl Source + Send + 'static {
    let length = Duration::from_millis(millis);
    // Square waves sound much louder than sine waves at the same level.
    let level = match wave {
        Function::Square | Function::Sawtooth => 0.12,
        Function::Sine | Function::Triangle => 0.35,
    };
    SignalGenerator::new(SAMPLE_RATE, frequency, wave)
        .take_duration(length)
        .fade_out(length)
        .fade_in(Duration::from_millis(8))
        .amplify(level)
}

/// Checks that a sound file can really be decoded, without playing it.
/// A file can have the right name and still be unplayable (a damaged
/// download, or a codec that is not built in such as Opus or ALAC).
pub fn check_playable(path: &Path) -> Result<(), String> {
    let file = File::open(path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    Decoder::try_from(file)
        .map(|_| ())
        .map_err(|err| format!("cannot play {}: {err}", path.display()))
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
