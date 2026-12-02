# Security

## Reporting a problem

Please do not open a public issue for a security problem. Use **Report a vulnerability** on the repository's Security tab (GitHub private vulnerability reporting). You will get an answer within a few days.

## What yourturn touches

yourturn runs on your machine as you, started by your coding agent's hooks. It is worth knowing exactly what it does:

- It edits `~/.claude/settings.json` and `~/.codex/hooks.json` only when you run `yourturn install` or `yourturn uninstall`, and only the `hooks` entries that run yourturn. It leaves a backup copy next to the file (`*.yourturn-backup`), which holds whatever the original held.
- It reads the JSON an agent sends to a hook and uses two fields: `cwd` and `session_id`. It never reads your prompts, your code or the agent's answers.
- It makes no network requests.
- It runs these other programs, with fixed arguments: `terminal-notifier` or `osascript` on macOS, `notify-send` on Linux. Text is passed as arguments, never built into a script.
- Its own files are in `~/.config/yourturn/`.

## Things we treat as security bugs

- A hook payload, project name or file path that makes yourturn run a command or write outside its own folder.
- `install` or `uninstall` damaging or exposing an agent's settings file.
- A sound file that crashes or hangs the player in a way that affects the agent.

## Supply chain

Binaries are built by GitHub Actions from the tagged commit in this repository. The maintainer then publishes those binaries to npm and crates.io by hand, approving each upload with two-factor authentication. No registry token is stored in the repository or in CI, so a compromised workflow cannot publish a release.
