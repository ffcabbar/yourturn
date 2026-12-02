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
//! * a backup is written next to the file before the first change,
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
        match std::env::var_os(self.file_override) {
            Some(path) => PathBuf::from(path),
            None => paths::home().join(self.file),
        }
    }

    pub fn install(&self) -> Result<String, String> {
        let path = self.hooks_file();
        let mut settings = read_json(&path)?;
        let exe = std::env::current_exe().map_err(|err| format!("cannot find myself: {err}"))?;
        let exe = exe.to_string_lossy();
        // The hooks will run this exact file later. `npx` keeps it in a cache
        // that gets cleaned, which would silently break the hooks.
        if exe.contains("/_npx/") {
            return Err(
                "run 'npm install -g yourturn' first: hooks cannot point at the temporary npx copy"
                    .to_string(),
            );
        }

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

        write_json(&path, &settings)?;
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
        let mut settings = read_json(&path)?;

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

        write_json(&path, &settings)?;
        Ok(format!("Removed yourturn hooks from {}", path.display()))
    }

    /// True when our hooks are present in the agent's hooks file.
    pub fn is_installed(&self) -> bool {
        let Ok(settings) = read_json(&self.hooks_file()) else {
            return false;
        };
        // Cheap check: look for our command anywhere inside the "hooks" section.
        settings
            .get("hooks")
            .is_some_and(|hooks| self.is_ours(&hooks.to_string()))
    }

    /// The yourturn binary the agent's hooks point at, if it no longer
    /// exists (for example after switching Node versions).
    pub fn missing_binary(&self) -> Option<String> {
        let settings = read_json(&self.hooks_file()).ok()?;
        let text = settings.get("hooks")?.to_string();
        // Our commands look like: "/path/to/yourturn" hook claude done
        let end = text.find(&format!("\\\" hook {} ", self.name))?;
        let start = text[..end].rfind("\\\"")? + 2;
        let binary = &text[start..end];
        (!Path::new(binary).exists()).then(|| binary.to_string())
    }

    /// True when a hook command runs yourturn for this agent.
    fn is_ours(&self, command: &str) -> bool {
        command.contains("yourturn") && command.contains(&format!(" hook {} ", self.name))
    }

    /// Removes every hook group that runs yourturn, and any event left empty.
    fn remove_ours(&self, hooks: &mut Map<String, Value>) {
        for groups in hooks.values_mut() {
            let Some(groups) = groups.as_array_mut() else {
                continue;
            };
            groups.retain(|group| {
                let commands = group.get("hooks").and_then(|hooks| hooks.as_array());
                let ours = commands.is_some_and(|commands| {
                    commands.iter().any(|hook| {
                        hook.get("command")
                            .and_then(|command| command.as_str())
                            .is_some_and(|command| self.is_ours(command))
                    })
                });
                !ours
            });
        }
        hooks.retain(|_, groups| groups.as_array().is_none_or(|groups| !groups.is_empty()));
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|err| format!("{} is not valid JSON: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

/// Backs up the old file, then replaces it in one step so a crash can never
/// leave a half-written settings file behind.
fn write_json(path: &Path, settings: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(settings).map_err(|err| err.to_string())? + "\n";

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    // Keep the first backup: it is the file as it was before yourturn touched it.
    let backup = path.with_extension("json.yourturn-backup");
    if path.exists() && !backup.exists() {
        fs::copy(path, &backup).map_err(|err| format!("cannot write the backup: {err}"))?;
    }

    let temporary = path.with_extension("json.yourturn-tmp");
    fs::write(&temporary, text)
        .map_err(|err| format!("cannot write {}: {err}", temporary.display()))?;
    // The new file must be exactly as private as the old one: settings files
    // often hold API keys.
    if let Ok(old) = fs::metadata(path) {
        fs::set_permissions(&temporary, old.permissions())
            .map_err(|err| format!("cannot set permissions: {err}"))?;
    }
    fs::rename(&temporary, path).map_err(|err| format!("cannot replace {}: {err}", path.display()))
}
