//! The config file: `~/.config/yourturn/config.toml`.
//!
//! Every field has a default, so a missing or partial file is fine.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::event::Event;
use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// 0.0 (silent) to 1.0 (full volume).
    pub volume: f32,
    /// Stop a sound after this many seconds. 0 means play to the end.
    pub max_seconds: u64,
    /// Show a desktop notification.
    pub notify: bool,
    /// Play a sound.
    pub sound: bool,
    /// What to do when the agent stops while its background agents are still
    /// working. It sits with the other plain settings, above `sounds` and
    /// `project`, because that is where it goes in a hand-written file: TOML
    /// reads a plain key written below a `[table]` line as part of that table.
    ///
    /// The default is not written to the file. Version 0.1.1 does not know
    /// this key and refuses a file that has it, so a file saved by someone
    /// who never changed the setting must stay readable there.
    #[serde(skip_serializing_if = "WhileWorking::is_default")]
    pub while_working: WhileWorking,
    /// The sounds used everywhere, unless a project says otherwise.
    #[serde(skip_serializing_if = "Sounds::is_empty")]
    pub sounds: Sounds,
    /// Sounds for specific project folders. Written as `[[project]]` in TOML.
    #[serde(rename = "project", skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<Project>,
}

/// What a stop does while the agent's background agents are still working.
/// In the file it is written in lower case: `while_working = "silent"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhileWorking {
    /// Nothing: no sound, no notification. It is not your turn yet.
    #[default]
    Silent,
    /// Only the short `working` sound. No notification.
    Sound,
    /// The `done` sound and the notification, as if the agent had finished.
    Done,
}

impl WhileWorking {
    /// True for the mode you get without setting anything. The default is
    /// left out of the saved file (see `Config::while_working`).
    fn is_default(&self) -> bool {
        *self == WhileWorking::default()
    }

    /// The word used in the config file, for `yourturn status` and the log.
    pub fn name(self) -> &'static str {
        match self {
            WhileWorking::Silent => "silent",
            WhileWorking::Sound => "sound",
            WhileWorking::Done => "done",
        }
    }
}

/// A file, or a folder of files, per event.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sounds {
    /// The agent finished and it is your turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    /// The agent is waiting for a permission or an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attention: Option<String>,
    /// The agent paused; its background agents are still working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working: Option<String>,
}

/// Sounds for one project folder (and everything inside it).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working: Option<String>,
}

impl Project {
    pub fn get(&self, event: Event) -> Option<&str> {
        match event {
            Event::Done => self.done.as_deref(),
            Event::Attention => self.attention.as_deref(),
            Event::Working => self.working.as_deref(),
            Event::Prompt => None,
        }
    }

    fn set(&mut self, event: Event, path: Option<String>) {
        match event {
            Event::Done => self.done = path,
            Event::Attention => self.attention = path,
            Event::Working => self.working = path,
            Event::Prompt => {}
        }
    }

    fn is_empty(&self) -> bool {
        self.done.is_none() && self.attention.is_none() && self.working.is_none()
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            volume: 0.8,
            max_seconds: 30,
            notify: true,
            sound: true,
            while_working: WhileWorking::default(),
            sounds: Sounds::default(),
            projects: Vec::new(),
        }
    }
}

impl Sounds {
    pub fn get(&self, event: Event) -> Option<&str> {
        match event {
            Event::Done => self.done.as_deref(),
            Event::Attention => self.attention.as_deref(),
            Event::Working => self.working.as_deref(),
            Event::Prompt => None,
        }
    }

    fn set(&mut self, event: Event, path: Option<String>) {
        match event {
            Event::Done => self.done = path,
            Event::Attention => self.attention = path,
            Event::Working => self.working = path,
            Event::Prompt => {}
        }
    }

    fn is_empty(&self) -> bool {
        self.done.is_none() && self.attention.is_none() && self.working.is_none()
    }
}

impl Config {
    /// The volume as a safe number between 0 and 1.
    pub fn volume(&self) -> f32 {
        if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            Config::default().volume
        }
    }

    /// Reads the config file. A missing file gives the defaults; a broken
    /// file is an error, so a typo is never silently ignored.
    pub fn load() -> Result<Config, String> {
        let path = paths::config_file();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
        };
        toml::from_str(&text).map_err(|err| format!("{} is not valid: {err}", path.display()))
    }

    pub fn save(&self) -> Result<(), String> {
        let path = paths::config_file();
        let text = toml::to_string_pretty(self).map_err(|err| err.to_string())?;
        fs::create_dir_all(paths::base_dir()).map_err(|err| err.to_string())?;
        fs::write(&path, text).map_err(|err| format!("cannot write {}: {err}", path.display()))
    }

    /// The sound to play for an event that happened in folder `cwd`, and
    /// which rule chose it (for the log).
    ///
    /// The most specific project containing `cwd` wins. If it has no sound
    /// for this event, the general sound is used. No path means the chime.
    pub fn sound_for(&self, event: Event, cwd: &str) -> (Option<&str>, String) {
        if let Some(project) = self.project_for(cwd)
            && let Some(path) = project.get(event)
        {
            return (Some(path), format!("project {}", project.path));
        }
        match self.sounds.get(event) {
            Some(path) => (Some(path), "general sound".to_string()),
            None => (None, "no sound set".to_string()),
        }
    }

    /// The project whose folder contains `cwd`; the deepest one if several do.
    pub fn project_for(&self, cwd: &str) -> Option<&Project> {
        if cwd.is_empty() {
            return None;
        }
        // Compare real paths, so a symlinked folder still matches its project.
        let cwd = paths::real_path(Path::new(cwd));
        self.projects
            .iter()
            .filter(|project| {
                cwd.starts_with(paths::real_path(&paths::expand_tilde(&project.path)))
            })
            .max_by_key(|project| project.path.len())
    }

    /// Sets (or with `None`, clears) the general sound for an event.
    pub fn set_sound(&mut self, event: Event, path: Option<String>) {
        self.sounds.set(event, path);
    }

    /// Sets (or with `None`, clears) the sound of one project folder.
    pub fn set_project_sound(&mut self, folder: &str, event: Event, path: Option<String>) {
        match self
            .projects
            .iter_mut()
            .find(|project| project.path == folder)
        {
            Some(project) => project.set(event, path),
            None => {
                let mut project = Project {
                    path: folder.to_string(),
                    ..Project::default()
                };
                project.set(event, path);
                self.projects.push(project);
            }
        }
        // A project with no sounds left has nothing to say.
        self.projects.retain(|project| !project.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        toml::from_str(
            r#"
            [sounds]
            done = "general.mp3"
            attention = "hey.wav"

            [[project]]
            path = "/work/app"
            done = "app.mp3"

            [[project]]
            path = "/work/app/mobile"
            done = "mobile.mp3"
            "#,
        )
        .unwrap()
    }

    #[test]
    fn project_sound_beats_general_sound() {
        assert_eq!(
            config().sound_for(Event::Done, "/work/app").0,
            Some("app.mp3")
        );
        assert_eq!(
            config().sound_for(Event::Done, "/work/app/api/src").0,
            Some("app.mp3")
        );
    }

    #[test]
    fn deepest_project_wins() {
        assert_eq!(
            config().sound_for(Event::Done, "/work/app/mobile/ios").0,
            Some("mobile.mp3")
        );
    }

    #[test]
    fn falls_back_to_general_sound() {
        assert_eq!(
            config().sound_for(Event::Done, "/elsewhere").0,
            Some("general.mp3")
        );
        assert_eq!(
            config().sound_for(Event::Attention, "/work/app").0,
            Some("hey.wav")
        );
        // "/work/application" is not inside "/work/app".
        assert_eq!(
            config().sound_for(Event::Done, "/work/application").0,
            Some("general.mp3")
        );
    }

    #[test]
    fn a_misspelled_setting_is_an_error() {
        let result: Result<Config, _> = toml::from_str("volumee = 0.2");
        assert!(result.unwrap_err().to_string().contains("volumee"));
    }

    #[test]
    fn a_misspelled_sound_key_is_an_error_too() {
        assert!(toml::from_str::<Config>("[sounds]\ndon = \"lion\"").is_err());
        let project = "[[project]]\npath = \"/x\"\natention = \"gong\"";
        assert!(toml::from_str::<Config>(project).is_err());
    }

    #[test]
    fn while_working_is_silent_unless_set() {
        assert_eq!(Config::default().while_working, WhileWorking::Silent);
        let config: Config = toml::from_str("volume = 0.5").unwrap();
        assert_eq!(config.while_working, WhileWorking::Silent);
    }

    #[test]
    fn each_while_working_value_is_understood() {
        for (text, expected) in [
            ("silent", WhileWorking::Silent),
            ("sound", WhileWorking::Sound),
            ("done", WhileWorking::Done),
        ] {
            let config: Config = toml::from_str(&format!("while_working = {text:?}")).unwrap();
            assert_eq!(config.while_working, expected);
            // The name shown by `yourturn status` is the word in the file.
            assert_eq!(expected.name(), text);
        }
    }

    #[test]
    fn a_wrong_while_working_value_is_an_error() {
        let result: Result<Config, _> = toml::from_str("while_working = \"quiet\"");
        assert!(result.unwrap_err().to_string().contains("quiet"));
        // Upper case is not accepted either: the file says "silent".
        assert!(toml::from_str::<Config>("while_working = \"Silent\"").is_err());
        assert!(toml::from_str::<Config>("while_working = true").is_err());
    }

    #[test]
    fn a_misspelled_while_working_key_is_an_error() {
        let result: Result<Config, _> = toml::from_str("while_workin = \"sound\"");
        assert!(result.unwrap_err().to_string().contains("while_workin"));
    }

    #[test]
    fn project_working_sound_beats_general_working_sound() {
        let config: Config = toml::from_str(
            r#"
            [sounds]
            working = "general-tick.wav"

            [[project]]
            path = "/work/app"
            working = "app-tick.wav"
            "#,
        )
        .unwrap();
        assert_eq!(
            config.sound_for(Event::Working, "/work/app/src").0,
            Some("app-tick.wav")
        );
        assert_eq!(
            config.sound_for(Event::Working, "/elsewhere").0,
            Some("general-tick.wav")
        );
        // A `working` sound says nothing about the other events.
        assert_eq!(config.sound_for(Event::Done, "/work/app").0, None);
    }

    #[test]
    fn no_working_sound_set_means_the_default() {
        assert_eq!(config().sound_for(Event::Working, "/work/app").0, None);
    }

    #[test]
    fn saving_and_loading_keeps_the_working_settings() {
        let mut config = Config {
            while_working: WhileWorking::Sound,
            ..Config::default()
        };
        config.set_sound(Event::Working, Some("tick.wav".to_string()));
        config.set_project_sound(
            "/work/app",
            Event::Working,
            Some("app-tick.wav".to_string()),
        );

        // A mode that is not the default is written to the file, together
        // with the `[sounds]` and `[[project]]` tables, and all of it loads
        // again. (The `toml` crate puts plain values before the tables by
        // itself when it writes.)
        let text = toml::to_string_pretty(&config).unwrap();
        let loaded: Config = toml::from_str(&text).unwrap();
        assert_eq!(loaded.while_working, WhileWorking::Sound);
        assert_eq!(
            loaded.sound_for(Event::Working, "/elsewhere").0,
            Some("tick.wav")
        );
        assert_eq!(
            loaded.sound_for(Event::Working, "/work/app").0,
            Some("app-tick.wav")
        );
    }

    #[test]
    fn the_default_while_working_is_not_written() {
        // Version 0.1.1 refuses a file with a key it does not know. So a
        // file saved without ever touching `while_working` must not name it.
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("while_working"), "{text}");

        // The same after `yourturn sound done gong`, with and without a
        // project sound.
        let mut config = Config::default();
        config.set_sound(Event::Done, Some("gong".to_string()));
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("while_working"), "{text}");
        config.set_project_sound("/work/app", Event::Done, Some("lion".to_string()));
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("while_working"), "{text}");

        // A file without the key loads as the default mode.
        let loaded: Config = toml::from_str(&text).unwrap();
        assert_eq!(loaded.while_working, WhileWorking::Silent);
    }

    #[test]
    fn a_chosen_while_working_is_written_and_read_back() {
        for mode in [WhileWorking::Sound, WhileWorking::Done] {
            let config = Config {
                while_working: mode,
                ..Config::default()
            };
            let text = toml::to_string_pretty(&config).unwrap();
            let line = format!("while_working = \"{}\"", mode.name());
            assert!(text.contains(&line), "{text}");
            let loaded: Config = toml::from_str(&text).unwrap();
            assert_eq!(loaded.while_working, mode);
        }
    }

    #[test]
    fn a_general_working_sound_alone_is_still_written() {
        let mut config = Config::default();
        config.set_sound(Event::Working, Some("tick.wav".to_string()));
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("[sounds]"), "{text}");
        let loaded: Config = toml::from_str(&text).unwrap();
        assert_eq!(loaded.sounds.get(Event::Working), Some("tick.wav"));
    }

    #[test]
    fn a_project_with_only_a_working_sound_is_kept() {
        let mut config = Config::default();
        config.set_project_sound("/work/app", Event::Working, Some("tick.wav".to_string()));
        assert_eq!(config.projects.len(), 1);

        // Clearing another event must not drop the project either.
        config.set_project_sound("/work/app", Event::Done, None);
        assert_eq!(config.projects.len(), 1);
        assert_eq!(
            config.sound_for(Event::Working, "/work/app").0,
            Some("tick.wav")
        );

        // With its last sound cleared, the project has nothing left to say.
        config.set_project_sound("/work/app", Event::Working, None);
        assert!(config.projects.is_empty());
    }

    #[test]
    fn a_nonsense_volume_falls_back_to_the_default() {
        let config: Config = toml::from_str("volume = nan").unwrap();
        assert_eq!(config.volume(), Config::default().volume);
        let config: Config = toml::from_str("volume = 7").unwrap();
        assert_eq!(config.volume(), 1.0);
    }

    #[test]
    fn saving_and_loading_keeps_projects() {
        let mut config = Config::default();
        config.set_project_sound("/work/app", Event::Done, Some("app.mp3".to_string()));
        let text = toml::to_string_pretty(&config).unwrap();
        let loaded: Config = toml::from_str(&text).unwrap();
        assert_eq!(
            loaded.sound_for(Event::Done, "/work/app").0,
            Some("app.mp3")
        );

        config.set_project_sound("/work/app", Event::Done, None);
        assert!(config.projects.is_empty());
    }
}
