//! Playing sound.
//!
//! Decoding and playback happen inside this program (the `rodio` crate), so
//! mp3, wav, flac, ogg, m4a and aiff behave the same on every platform.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rodio::cpal::BufferSize;
use rodio::source::{SineWave, Source};
use rodio::stream::{DeviceSinkError, MixerDeviceSink};
use rodio::{Decoder, DeviceSinkBuilder, Player};

use crate::event::Event;

/// File types we try to play when a folder is given.
const EXTENSIONS: [&str; 9] = [
    "mp3", "wav", "flac", "ogg", "oga", "m4a", "aac", "aiff", "aif",
];

/// How often the player checks whether it should stop.
const TICK: Duration = Duration::from_millis(100);

/// What to play.
pub enum Sound {
    /// A sound file chosen by the user.
    File(PathBuf),
    /// The built-in chime, used when no file is configured.
    Chime(Event),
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
        Sound::Chime(event) => {
            for (frequency, millis) in chime_notes(*event) {
                player.append(note(frequency, millis));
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

/// The notes of the built-in chime, as (frequency in Hz, length in ms).
fn chime_notes(event: Event) -> Vec<(f32, u64)> {
    match event {
        // Two rising notes: "finished".
        Event::Done | Event::Prompt => vec![(659.25, 140), (987.77, 420)],
        // Two equal short notes: "hey, I need you".
        Event::Attention => vec![(880.0, 130), (880.0, 260)],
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
