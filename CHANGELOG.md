# Changelog

## 0.1.1 (unreleased)

- `yourturn install` with no agent connects every agent found on the machine.
- Twelve built-in sounds, chosen by name. Generated: `chime`, `knock`, `bell`, `ping`, `success`, `arcade`, `alarm`. Recorded: `lion`, `gong`, `rooster`, `applause`, `scream` (sources in CREDITS.md).
- System sounds by name too: `yourturn sound done glass`.
- `yourturn sounds` lists both; `yourturn play <name>` plays one.

## 0.1.0 (2026-12-02)

First version.

- Plays a sound and shows a notification when Claude Code or Codex finishes, or needs a permission or an answer.
- Any audio file: mp3, wav, flac, ogg, m4a, aiff. A folder picks a random file.
- A different sound per project folder.
- Sounds from several agents take turns; sending a prompt silences that session's sound.
- `install` and `uninstall` for Claude Code and Codex, with a backup of the edited file.
- Tested on macOS.
