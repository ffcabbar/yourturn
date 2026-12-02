//! Adding yourturn to an agent's hooks, and removing it again.
//!
//! Claude Code and Codex both keep hooks in a JSON file with the same shape:
//!
//! ```json
//! { "hooks": { "Stop": [ { "hooks": [ { "type": "command", "command": "..." } ] } ] } }
//! ```
//!
//! That file can hold the user's whole setup, so this code is careful:
//!
//! * everything that is not ours is left exactly as it was, in the same order,
//! * only hook commands that are exactly ours are ever removed,
//! * a backup is written next to the file before yourturn is first added,
//! * running install twice gives the same result as running it once.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::event::Event;
use crate::paths;

/// How one agent is wired up.
pub struct Agent {
    pub name: &'static str,
    /// The JSON file holding the agent's hooks, relative to the home folder.
    file: &'static str,
    /// An environment variable that overrides `file` (so tests never touch
    /// the real settings).
    file_override: &'static str,
    /// The hooks to register: (the agent's event, matcher, our event).
    hooks: &'static [(&'static str, Option<&'static str>, Event)],
    /// Something the user must still do after installing, if anything.
    pub next_step: Option<&'static str>,
}

pub const AGENTS: [Agent; 2] = [
    Agent {
        name: "claude",
        file: ".claude/settings.json",
        file_override: "YOURTURN_CLAUDE_SETTINGS",
        hooks: &[
            ("Stop", None, Event::Done),
            // Fires the moment Claude Code shows a permission prompt or asks a
            // question. (Its "permission_prompt" notification arrives about
            // six seconds later, and it does not fire in auto mode.)
            ("PermissionRequest", None, Event::Attention),
            // An MCP server asks for input.
            ("Notification", Some("elicitation_dialog"), Event::Attention),
            ("UserPromptSubmit", None, Event::Prompt),
        ],
        next_step: None,
    },
    Agent {
        name: "codex",
        file: ".codex/hooks.json",
        file_override: "YOURTURN_CODEX_HOOKS",
        hooks: &[
            ("Stop", None, Event::Done),
            ("PermissionRequest", None, Event::Attention),
            ("UserPromptSubmit", None, Event::Prompt),
        ],
        next_step: Some(
            "Codex runs a hook only after you approve it: type /hooks in the Codex CLI \
             (or open Settings > Hooks in the Codex app) and trust the three yourturn hooks.",
        ),
    },
];

pub fn find(name: &str) -> Result<&'static Agent, String> {
    AGENTS
        .iter()
        .find(|agent| agent.name == name)
        .ok_or(format!("unknown agent '{name}' (supported: claude, codex)"))
}

impl Agent {
    /// True when the agent looks installed on this machine: the folder that
    /// holds its settings exists.
    pub fn is_present(&self) -> bool {
        self.hooks_file()
            .parent()
            .is_some_and(|folder| folder.is_dir())
    }

    pub fn hooks_file(&self) -> PathBuf {
        if let Some(path) = std::env::var_os(self.file_override) {
            return PathBuf::from(path);
        }
        // Codex keeps its files in $CODEX_HOME when that is set.
        if self.name == "codex"
            && let Some(codex_home) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty())
        {
            return PathBuf::from(codex_home).join("hooks.json");
        }
        paths::home().join(self.file)
    }

    pub fn install(&self) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|err| format!("cannot find myself: {err}"))?;
        let path = self.hooks_file();
        self.install_into(&path, &exe.to_string_lossy())?;
        Ok(format!("Added yourturn hooks to {}", path.display()))
    }

    pub fn uninstall(&self) -> Result<String, String> {
        let path = self.hooks_file();
        if !path.exists() {
            return Ok(format!(
                "Nothing to remove: {} does not exist",
                path.display()
            ));
        }
        if !self.uninstall_from(&path)? {
            return Ok(format!("No yourturn hooks in {}", path.display()));
        }

        let mut message = format!("Removed yourturn hooks from {}", path.display());
        let backup = backup_file(&path);
        if backup.exists() {
            message.push_str(&format!(
                "\n  A copy of the file from before yourturn is still at {}. \
                 Delete it when you no longer need it.",
                backup.display()
            ));
        }
        Ok(message)
    }

    /// Adds our hooks to the file at `path`, pointing them at the program `exe`.
    fn install_into(&self, path: &Path, exe: &str) -> Result<(), String> {
        // The hooks will run this exact file later. `npx` keeps it in a cache
        // that gets cleaned, which would silently break the hooks.
        if exe.contains("/_npx/") {
            return Err(
                "run 'npm install -g yourturn' first: hooks cannot point at the temporary npx copy"
                    .to_string(),
            );
        }
        // The agent hands the command to a shell. Inside double quotes these
        // characters would still be interpreted, so refuse such a path.
        if exe.contains(['"', '$', '`', '\\']) {
            return Err(format!(
                "yourturn is installed at a path a shell would misread ({exe}). \
                 Install it somewhere without quotes, $, backticks or backslashes."
            ));
        }

        let mut settings = read_json(path)?;
        let already_installed = self.our_commands(&settings).next().is_some();

        let root = settings
            .as_object_mut()
            .ok_or(format!("{} is not a JSON object", path.display()))?;
        let hooks = root.entry("hooks").or_insert_with(|| json!({}));
        let hooks = hooks
            .as_object_mut()
            .ok_or(format!("\"hooks\" in {} is not an object", path.display()))?;

        self.remove_ours(hooks);
        for (their_event, matcher, event) in self.hooks {
            let command = format!("\"{exe}\" hook {} {}", self.name, event.name());
            let mut group = Map::new();
            if let Some(matcher) = matcher {
                group.insert("matcher".to_string(), json!(matcher));
            }
            group.insert(
                "hooks".to_string(),
                json!([{ "type": "command", "command": command }]),
            );

            let groups = hooks.entry(*their_event).or_insert_with(|| json!([]));
            let groups = groups.as_array_mut().ok_or(format!(
                "\"hooks.{their_event}\" in {} is not a list",
                path.display()
            ))?;
            groups.push(Value::Object(group));
        }

        // Back up only a file that does not have our hooks yet, so the backup
        // is always "the file before yourturn".
        write_json(path, &settings, !already_installed)
    }

    /// Removes our hooks from the file at `path`. Returns false, and leaves
    /// the file alone, when there was nothing of ours in it.
    fn uninstall_from(&self, path: &Path) -> Result<bool, String> {
        let mut settings = read_json(path)?;
        if self.our_commands(&settings).next().is_none() {
            return Ok(false);
        }

        let root = settings
            .as_object_mut()
            .ok_or(format!("{} is not a JSON object", path.display()))?;
        if let Some(hooks) = root
            .get_mut("hooks")
            .and_then(|hooks| hooks.as_object_mut())
        {
            self.remove_ours(hooks);
            if hooks.is_empty() {
                root.shift_remove("hooks");
            }
        }

        write_json(path, &settings, false)?;
        Ok(true)
    }

    /// True when our hooks are present in the agent's hooks file.
    pub fn is_installed(&self) -> bool {
        read_json(&self.hooks_file())
            .is_ok_and(|settings| self.our_commands(&settings).next().is_some())
    }

    /// The yourturn binary the agent's hooks point at, if it no longer
    /// exists (for example after switching Node versions).
    pub fn missing_binary(&self) -> Option<String> {
        let settings = read_json(&self.hooks_file()).ok()?;
        self.our_commands(&settings)
            .filter_map(|command| self.binary_of(command))
            .find(|binary| !Path::new(binary).exists())
            .map(|binary| binary.to_string())
    }

    /// Every hook command in `settings` that runs yourturn for this agent.
    fn our_commands<'a>(&'a self, settings: &'a Value) -> impl Iterator<Item = &'a str> {
        settings
            .get("hooks")
            .and_then(|hooks| hooks.as_object())
            .into_iter()
            .flat_map(|hooks| hooks.values())
            .filter_map(|groups| groups.as_array())
            .flatten()
            .filter_map(|group| group.get("hooks").and_then(|hooks| hooks.as_array()))
            .flatten()
            .filter_map(command_of)
            .filter(|command| self.binary_of(command).is_some())
    }

    /// If `command` is one of ours, the program it runs.
    ///
    /// Ours look exactly like `"/path/to/yourturn" hook claude done`. Being
    /// this strict matters: a looser test could match, and later delete, a
    /// hook of the user's that merely mentions yourturn.
    fn binary_of<'a>(&self, command: &'a str) -> Option<&'a str> {
        let rest = command.strip_prefix('"')?;
        let (binary, rest) = rest.split_once('"')?;
        let event = rest.strip_prefix(&format!(" hook {} ", self.name))?;
        // The whole file name, not just its stem: `yourturn.sh` is not us.
        let program = Path::new(binary).file_name()?.to_str()?;
        let is_yourturn = program == "yourturn" || program == "yourturn.exe";
        (is_yourturn && Event::parse(event).is_some()).then_some(binary)
    }

    /// Removes our commands, then whatever that left empty: a group with no
    /// commands, an event with no groups. Things that were already empty, or
    /// that hold anything of the user's, stay.
    fn remove_ours(&self, hooks: &mut Map<String, Value>) {
        hooks.retain(|_, groups| {
            let Some(groups) = groups.as_array_mut() else {
                return true;
            };
            let mut removed_a_group = false;
            groups.retain_mut(|group| {
                let Some(commands) = group
                    .get_mut("hooks")
                    .and_then(|hooks| hooks.as_array_mut())
                else {
                    return true;
                };
                let before = commands.len();
                commands.retain(|hook| {
                    command_of(hook).is_none_or(|command| self.binary_of(command).is_none())
                });
                let emptied = commands.is_empty() && before > 0;
                removed_a_group |= emptied;
                !emptied
            });
            !(groups.is_empty() && removed_a_group)
        });
    }
}

/// The shell command of one hook entry.
fn command_of(hook: &Value) -> Option<&str> {
    hook.get("command").and_then(|command| command.as_str())
}

fn backup_file(path: &Path) -> PathBuf {
    path.with_extension("json.yourturn-backup")
}

fn read_json(path: &Path) -> Result<Value, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|err| format!("{} is not valid JSON: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

/// Replaces the file in one step, so a crash can never leave a half-written
/// settings file behind. With `backup`, copies the old file aside first.
fn write_json(path: &Path, settings: &Value, backup: bool) -> Result<(), String> {
    let text = serde_json::to_string_pretty(settings).map_err(|err| err.to_string())? + "\n";

    // If the settings file is a link (common with dotfiles repositories),
    // write to the real file so the link stays a link.
    let path = &paths::real_path(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    let old = fs::metadata(path).ok();
    if old.as_ref().is_some_and(|old| old.permissions().readonly()) {
        return Err(format!(
            "{} is read-only, so it was left alone. Make it writable and try again.",
            path.display()
        ));
    }
    if backup && old.is_some() {
        fs::copy(path, backup_file(path))
            .map_err(|err| format!("cannot write the backup: {err}"))?;
    }

    // The new file must never be more readable than the old one: settings
    // files often hold API keys. So it is created private, then given the
    // old file's exact permissions.
    let temporary = path.with_extension("json.yourturn-tmp");
    let _ = fs::remove_file(&temporary);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options
        .open(&temporary)
        .and_then(|mut file| {
            use std::io::Write;
            file.write_all(text.as_bytes())
        })
        .and_then(|()| match &old {
            Some(old) => fs::set_permissions(&temporary, old.permissions()),
            None => Ok(()),
        })
        .and_then(|()| fs::rename(&temporary, path));

    result.map_err(|err| {
        let _ = fs::remove_file(&temporary);
        format!("cannot write {}: {err}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/opt/tools/bin/yourturn";

    /// A fresh, empty folder for one test.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yourturn-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn claude() -> &'static Agent {
        find("claude").unwrap()
    }

    fn read(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn install_twice_is_the_same_as_once() {
        let file = temp_dir("twice").join("settings.json");
        claude().install_into(&file, EXE).unwrap();
        let once = fs::read_to_string(&file).unwrap();
        claude().install_into(&file, EXE).unwrap();
        assert_eq!(once, fs::read_to_string(&file).unwrap());
        assert_eq!(read(&file)["hooks"]["Stop"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn uninstall_gives_back_the_original_settings() {
        let file = temp_dir("roundtrip").join("settings.json");
        let original = r#"{
  "model": "x",
  "big": 12345678901234567890123,
  "hooks": {
    "PreToolUse": [],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "say done"
          }
        ]
      }
    ]
  }
}
"#;
        fs::write(&file, original).unwrap();
        claude().install_into(&file, EXE).unwrap();
        assert!(claude().uninstall_from(&file).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), original);
    }

    #[test]
    fn only_our_own_commands_are_removed() {
        let file = temp_dir("mixed").join("settings.json");
        claude().install_into(&file, EXE).unwrap();

        // The user adds a command next to ours, and a hook of their own whose
        // text happens to look a bit like ours.
        let mut settings = read(&file);
        let stop = settings["hooks"]["Stop"].as_array_mut().unwrap();
        stop[0]["hooks"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "command", "command": "say mine" }));
        stop.push(json!({ "hooks": [
            { "type": "command", "command": "~/bin/yourturn-logger.sh hook claude log" }
        ] }));
        stop.push(json!({ "hooks": [
            { "type": "command", "command": "\"/x/yourturn.sh\" hook claude done" }
        ] }));
        fs::write(&file, settings.to_string()).unwrap();

        assert!(claude().uninstall_from(&file).unwrap());
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("say mine"));
        assert!(text.contains("yourturn-logger.sh"));
        assert!(text.contains("/x/yourturn.sh"));
        assert!(!text.contains(EXE));
    }

    #[test]
    fn uninstall_leaves_a_file_without_our_hooks_alone() {
        let file = temp_dir("untouched").join("settings.json");
        fs::write(&file, "{\"model\":   \"x\"}").unwrap();
        assert!(!claude().uninstall_from(&file).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\"model\":   \"x\"}");
        assert!(!backup_file(&file).exists());
    }

    #[test]
    fn the_backup_is_the_file_before_yourturn() {
        let file = temp_dir("backup").join("settings.json");
        fs::write(&file, "{\"model\": \"x\"}").unwrap();
        claude().install_into(&file, EXE).unwrap();
        claude().install_into(&file, EXE).unwrap();
        assert_eq!(
            fs::read_to_string(backup_file(&file)).unwrap(),
            "{\"model\": \"x\"}"
        );
    }

    #[test]
    fn broken_settings_are_not_touched() {
        let file = temp_dir("broken").join("settings.json");
        fs::write(&file, "{ not json").unwrap();
        assert!(claude().install_into(&file, EXE).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
    }

    #[test]
    fn a_path_the_shell_would_misread_is_refused() {
        let file = temp_dir("shell").join("settings.json");
        assert!(
            claude()
                .install_into(&file, "/tmp/$(rm -rf x)/yourturn")
                .is_err()
        );
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_stays_a_link() {
        let dir = temp_dir("link");
        let real = dir.join("real.json");
        let link = dir.join("settings.json");
        fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        claude().install_into(&link, EXE).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(fs::read_to_string(&real).unwrap().contains(EXE));
    }

    #[cfg(unix)]
    #[test]
    fn permissions_are_kept_and_read_only_files_are_refused() {
        use std::os::unix::fs::PermissionsExt;
        let file = temp_dir("mode").join("settings.json");
        fs::write(&file, "{}").unwrap();

        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        claude().install_into(&file, EXE).unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );

        fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();
        let before = fs::read_to_string(&file).unwrap();
        assert!(claude().uninstall_from(&file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
    }
}
