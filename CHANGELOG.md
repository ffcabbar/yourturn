# Changelog

## 0.1.2 (2026-12-06)

- Claude Code sessions with background agents no longer ring on every stop. The agent ends its turn while its background agents are still working, and stops again each time one of them reports back; yourturn rang every time. It now stays quiet until the agent stops with no background agent left running.
- New setting `while_working` in `config.toml`: `"silent"` (the default), `"sound"` (play the new `working` sound, no notification) or `"done"` (ring on every stop, as before).
- New event `working` with its own sound: `yourturn sound working <path or name>`, with `--here` and `--project` too, and `yourturn test working`. Its default is a short soft tick, generated like the other two defaults.
- Only background subagents and workflows count as still working. A background shell command (a dev server) and scheduled wakeups do not.
- A `done` call sent from inside a subagent never rings.
- Every skipped stop is logged with its reason. `yourturn status` shows the `while_working` mode and the `working` sound.
- Codex is unchanged: its hook payload does not list background tasks. The hook command is the same, so there is no need to run `yourturn install` again.
- 0.1.1 refuses a whole config file that sets `while_working` or a `working` sound, and its hooks carry on with the defaults: `sound = false`, `notify = false`, the volume, `max_seconds` and the custom sounds (general and per project) in that file are ignored there. A file that sets neither works with both versions.

## 0.1.1 (2026-12-02)

- `yourturn install` with no agent connects every agent found on the machine.
- Five built-in sounds, chosen by name: `lion`, `gong`, `rooster`, `applause`, `scream` (sources in CREDITS.md).
- System sounds by name too: `yourturn sound done glass`.
- `yourturn sounds` lists both; `yourturn play <name>` plays one.

Fixes, found by an independent audit of 0.1.0:

- `uninstall` removed whole hook groups, including commands that were not yourturn's. It now removes only its own commands.
- `install` replaced a linked settings file with a regular file, and overwrote a read-only one. The link is now kept and a read-only file is refused.
- Large numbers in a settings file lost precision, and empty hook lists were removed. Both are now kept; install followed by uninstall gives back the same file.
- `uninstall` rewrote, and backed up, a file that had no yourturn hooks in it.
- A sound file that could not be decoded meant silence. `yourturn sound` now rejects it, and a hook falls back to a built-in sound.
- A broken config file disabled sound and notification. Hooks now carry on with the defaults, and a misspelled setting is reported.
- A hook called with unexpected arguments printed an error and failed. It now stays quiet.
- A damaged file that crashed the decoder still meant silence. Files are now test-decoded before they are accepted or played.
- `uninstall` could remove a user's hook whose program was named `yourturn.sh`.
- Misspelled keys inside `[sounds]` and `[[project]]` were ignored without a word.
- `yourturn stop` did not stop `yourturn play`.
- `yourturn sounds | head` crashed on the closed pipe.

Also new: `yourturn uninstall` with no agent, system sound names in `config.toml`, and `$CODEX_HOME` is honoured.

## 0.1.0 (2026-12-02)

First version.

- Plays a sound and shows a notification when Claude Code or Codex finishes, or needs a permission or an answer.
- Any audio file: mp3, wav, flac, ogg, m4a, aiff. A folder picks a random file.
- A different sound per project folder.
- Sounds from several agents take turns; sending a prompt silences that session's sound.
- `install` and `uninstall` for Claude Code and Codex, with a backup of the edited file.
- Tested on macOS.
