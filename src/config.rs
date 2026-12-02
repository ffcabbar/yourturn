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
    /// The sounds used everywhere, unless a project says otherwise.
    #[serde(skip_serializing_if = "Sounds::is_empty")]
    pub sounds: Sounds,
    /// Sounds for specific project folders. Written as `[[project]]` in TOML.
    #[serde(rename = "project", skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<Project>,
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
}

impl Project {
    pub fn get(&self, event: Event) -> Option<&str> {
        match event {
            Event::Done => self.done.as_deref(),
            Event::Attention => self.attention.as_deref(),
            Event::Prompt => None,
        }
    }

    fn set(&mut self, event: Event, path: Option<String>) {
        match event {
            Event::Done => self.done = path,
            Event::Attention => self.attention = path,
            Event::Prompt => {}
        }
    }

    fn is_empty(&self) -> bool {
        self.done.is_none() && self.attention.is_none()
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            volume: 0.8,
            max_seconds: 30,
            notify: true,
            sound: true,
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
            Event::Prompt => None,
        }
    }

    fn set(&mut self, event: Event, path: Option<String>) {
        match event {
            Event::Done => self.done = path,
            Event::Attention => self.attention = path,
            Event::Prompt => {}
        }
    }

    fn is_empty(&self) -> bool {
        self.done.is_none() && self.attention.is_none()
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
