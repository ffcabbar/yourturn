# Contributing

Thanks for wanting to help. Bug reports, ideas and pull requests are welcome.

## Before you write code

Open an issue first for anything larger than a small fix, so we can agree on the approach before you spend time on it.

## Setup

```bash
git clone https://github.com/ffcabbar/yourturn
cd yourturn
cargo build
cargo test
```

On Linux you also need the ALSA headers: `sudo apt-get install libasound2-dev pkg-config`.

Try your build without touching your real setup:

```bash
export YOURTURN_HOME=/tmp/yourturn-dev            # yourturn's own files
export YOURTURN_CLAUDE_SETTINGS=/tmp/settings.json # instead of ~/.claude/settings.json
export YOURTURN_CODEX_HOOKS=/tmp/hooks.json        # instead of ~/.codex/hooks.json
cargo run -- test
```

## What a pull request needs

- `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test` pass. CI checks all three.
- One change per pull request, with a short description of what and why.
- Tests for logic that can be tested without speakers (config, paths, installers).

## How the code is kept

The code is meant to be easy to read, also for people new to Rust.

- **Few dependencies.** A new dependency needs a good reason in the pull request.
- **No async, no background service.** Plain processes and plain files.
- **Small modules**, each with a comment at the top saying what it is for.
- **Hooks are sacred.** `yourturn hook` must return fast, print nothing, and always exit 0. A bug there can stall or confuse someone's agent.
- **Bundled audio needs a clear license.** Only public-domain or CC0 recordings, small (under about 50 KB), and listed in `CREDITS.md` with their source.

## Where things are

| File | What it does |
|---|---|
| `src/main.rs` | Reads the command line |
| `src/hook.rs` | The command agents run |
| `src/worker.rs` | The detached process that notifies and plays |
| `src/speakers.rs` | One sound at a time: queue, take-over, stop |
| `src/audio.rs` | Decoding and playback |
| `src/notify.rs` | Desktop notifications |
| `src/config.rs` | The config file and per-project sounds |
| `src/install.rs` | Adding and removing agent hooks |

## Releases

See [RELEASING.md](RELEASING.md). Only the maintainer can release.
