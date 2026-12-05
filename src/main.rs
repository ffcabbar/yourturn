//! yourturn: plays your own sound and notifies you when your AI coding agent
//! stops and it is your turn.
//!
//! This file only reads the command line and calls the right module.

mod audio;
mod config;
mod event;
mod hook;
mod install;
mod log;
mod notify;
mod paths;
mod speakers;
mod worker;

use std::path::Path;
use std::process::ExitCode;

use audio::Sound;
use config::{Config, WhileWorking};
use event::Event;
use worker::Job;

const HELP: &str = "\
yourturn - plays a sound when your AI coding agent stops

USAGE
  yourturn install                       connect every agent found on this machine
  yourturn install <agent>               connect one agent
  yourturn uninstall [agent]             disconnect one agent, or all of them
  yourturn sound <event> <path>          use a file, or a folder of files, everywhere
  yourturn sound <event> <name>          use a built-in or system sound by name
  yourturn sounds                        list the sounds you can use by name
  yourturn sound <event> <path> --here   use it only for the project in this folder
  yourturn sound <event> <path> --project <folder>
  yourturn sound <event> default         go back to the built-in default sound
  yourturn test [event]                  try an event, as if it happened in this folder
  yourturn play <file or name>           just play a sound
  yourturn stop                          silence whatever is playing
  yourturn status                        show settings and recent activity

AGENTS
  claude      Claude Code
  codex       Codex

EVENTS
  done        the agent finished and it is your turn
  attention   the agent is waiting for a permission or an answer
  working     the agent paused; its background agents are still working

Settings live in ~/.config/yourturn/config.toml
  while_working = \"silent\"   a stop while background agents still work does nothing;
                             \"sound\" plays the working sound, \"done\" rings as before
";

fn main() -> ExitCode {
    // `args_os` instead of `args`: an argument that is not valid text must
    // not crash a hook.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();

    // The two commands agents and yourturn itself run. They never print and
    // never fail, because their output and exit code can affect the agent.
    match args.as_slice() {
        ["hook", agent, event] => {
            match Event::parse(event) {
                // No agent sends `working`: the hook itself turns a `done`
                // into it after reading the payload. Called directly it
                // would play the tick whatever the payload says, so here it
                // is as unknown as any other word.
                Some(Event::Working) | None => {
                    log::write(&format!("hook {agent}: unknown event '{event}'"))
                }
                Some(event) => hook::run(agent, event),
            }
            return ExitCode::SUCCESS;
        }
        // Any other shape of hook call is still a hook: stay quiet.
        ["hook", rest @ ..] => {
            log::write(&format!("hook called with unexpected arguments: {rest:?}"));
            return ExitCode::SUCCESS;
        }
        ["__worker", event, agent, cwd, session] => {
            if let Some(event) = Event::parse(event) {
                let job = Job {
                    event,
                    agent: agent.to_string(),
                    cwd: cwd.to_string(),
                    session: session.to_string(),
                };
                if let Err(err) = worker::run(&job) {
                    log::write(&format!("worker failed: {err}"));
                }
            }
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    // `yourturn sounds | head -1` closes our output early. Let that end the
    // program quietly, as other command-line tools do, instead of crashing.
    #[cfg(unix)]
    // SAFETY: resets one signal to its default before any thread is started.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("yourturn: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The commands a person types.
fn run(args: &[&str]) -> Result<(), String> {
    match args {
        [] | ["help"] | ["--help"] | ["-h"] => print!("{HELP}"),
        ["--version"] | ["-V"] => println!("yourturn {}", env!("CARGO_PKG_VERSION")),

        ["install"] => install_all()?,
        ["install", agent] => install_one(install::find(agent)?)?,
        ["uninstall"] => {
            for agent in install::AGENTS.iter().filter(|agent| agent.is_installed()) {
                println!("{}", agent.uninstall()?);
            }
        }
        ["uninstall", agent] => println!("{}", install::find(agent)?.uninstall()?),

        ["sound", event, path] => set_sound(event, path, None)?,
        ["sound", event, path, "--here"] => set_sound(event, path, Some(&current_dir()?))?,
        ["sound", event, path, "--project", folder] => {
            set_sound(event, path, Some(&absolute(folder)?))?
        }

        ["sounds"] => list_sounds(),

        ["test"] => test(Event::Done)?,
        ["test", event] => test(parse_event(event)?)?,

        ["play", sound] => {
            let config = Config::load()?;
            let volume = config.volume();
            let sound = if !paths::expand_tilde(sound).exists() && audio::is_built_in(sound) {
                Sound::BuiltIn(
                    audio::built_in(sound).unwrap_or(audio::default_built_in(Event::Done)),
                )
            } else if !paths::expand_tilde(sound).exists()
                && let Some(file) = audio::find_system_sound(sound)
            {
                Sound::File(file)
            } else {
                Sound::File(audio::pick_file(&paths::expand_tilde(sound))?)
            };
            if let Sound::File(file) = &sound {
                println!("Playing {} (Ctrl-C to stop)", file.display());
            }
            // Take the speakers like a hook sound does, so this waits its
            // turn and `yourturn stop` silences it.
            if let Some(ticket) = speakers::claim("", std::time::SystemTime::now())? {
                let result = audio::play(&sound, volume, None, || ticket.is_valid());
                ticket.release();
                result?;
            }
        }

        ["stop"] => {
            let stopped = speakers::stop_all();
            println!(
                "{}",
                if stopped {
                    "Stopped."
                } else {
                    "Nothing was playing."
                }
            );
        }

        ["status"] => status()?,

        _ => return Err("unknown command. Run 'yourturn help'.".to_string()),
    }
    Ok(())
}

fn parse_event(text: &str) -> Result<Event, String> {
    match Event::parse(text) {
        Some(Event::Done) => Ok(Event::Done),
        Some(Event::Attention) => Ok(Event::Attention),
        Some(Event::Working) => Ok(Event::Working),
        _ => Err(format!(
            "unknown event '{text}' (use: done, attention, working)"
        )),
    }
}

fn current_dir() -> Result<String, String> {
    let dir =
        std::env::current_dir().map_err(|err| format!("cannot find the current folder: {err}"))?;
    Ok(paths::real_path(&dir).to_string_lossy().into_owned())
}

/// Turns `~/x` or `./x` into a full path. Hooks run from whatever folder the
/// agent is in, so only full paths are stored.
fn absolute(path: &str) -> Result<String, String> {
    let full = std::path::absolute(paths::expand_tilde(path)).map_err(|err| err.to_string())?;
    // Resolve symlinks too, so the stored folder is the one agents report.
    Ok(paths::real_path(&full).to_string_lossy().into_owned())
}

fn install_one(agent: &install::Agent) -> Result<(), String> {
    println!("{}", agent.install()?);
    if let Some(next_step) = agent.next_step {
        println!("  One more step: {next_step}");
    }
    Ok(())
}

/// `yourturn install` with no agent: every agent found on this machine.
fn install_all() -> Result<(), String> {
    let present: Vec<&install::Agent> = install::AGENTS
        .iter()
        .filter(|agent| agent.is_present())
        .collect();
    if present.is_empty() {
        return Err("found neither Claude Code nor Codex on this machine. \
                    To install anyway: yourturn install claude"
            .to_string());
    }
    for agent in present {
        install_one(agent)?;
    }
    println!("\nTry it: yourturn test");
    Ok(())
}

fn list_sounds() {
    println!("Built in (work everywhere):");
    for (name, description) in audio::built_in_sounds() {
        println!("  {name:<10} {description}");
    }

    let system = audio::system_sounds();
    if !system.is_empty() {
        println!("\nFrom your system:");
        for (name, path) in system {
            println!("  {name:<10} {}", path.display());
        }
    }

    println!("\nUse one by name:  yourturn sound done lion");
    println!("Hear one first:   yourturn play lion");
    println!("Or use your own:  yourturn sound done ~/Music/song.mp3");
}

/// `project` is the project folder, or `None` for the general sound.
fn set_sound(event: &str, path: &str, project: Option<&str>) -> Result<(), String> {
    let event = parse_event(event)?;
    let mut config = Config::load()?;

    let (sound, description) = if path == "default" {
        (None, "the default".to_string())
    } else if !paths::expand_tilde(path).exists() && audio::is_built_in(path) {
        // One of the sounds yourturn generates itself.
        (Some(path.to_string()), format!("the built-in {path}"))
    } else if !paths::expand_tilde(path).exists()
        && let Some(file) = audio::find_system_sound(path)
    {
        // Not a file or folder, but the name of a sound the system ships.
        let full = file.to_string_lossy().into_owned();
        (Some(full.clone()), full)
    } else {
        let full = absolute(path)?;
        if !Path::new(&full).exists() {
            return Err(format!(
                "'{path}' is not a file, a folder, or a system sound name (see: yourturn sounds)"
            ));
        }
        // Fail now, with a clear message, instead of staying silent later.
        if Path::new(&full).is_dir() {
            audio::pick_file(Path::new(&full))?;
        } else {
            audio::check_playable(Path::new(&full))?;
        }
        let kind = if Path::new(&full).is_dir() {
            "a random file from "
        } else {
            ""
        };
        (Some(full.clone()), format!("{kind}{full}"))
    };

    let chosen = sound.is_some();
    match project {
        Some(folder) => {
            config.set_project_sound(folder, event, sound);
            println!("'{}' in {folder} now plays {description}", event.name());
        }
        None => {
            config.set_sound(event, sound);
            println!("'{}' now plays {description}", event.name());
        }
    }
    // Without this hint a newly chosen sound would seem not to work.
    if event == Event::Working && chosen && config.while_working != WhileWorking::Sound {
        println!(
            "It plays only with while_working = \"sound\" in {} (now: \"{}\")",
            paths::config_file().display(),
            config.while_working.name()
        );
    }
    config.save()
}

fn test(event: Event) -> Result<(), String> {
    println!(
        "Sending a '{}' event (Ctrl-C to stop the sound)",
        event.name()
    );
    if event == Event::Working {
        println!("A 'working' event only plays its sound; it never notifies.");
        // In a hook, the worker skips a `working` sound while another sound
        // is playing, and writes the reason to the log. Here the same check
        // is made before the worker runs, so this path writes no log line.
        // Print the reason instead, or the user would hear nothing and not
        // know why.
        if speakers::busy() {
            println!("Another sound is playing, so the working sound is skipped.");
            return Ok(());
        }
    }
    let job = Job {
        event,
        agent: "yourturn test".to_string(),
        cwd: current_dir().unwrap_or_default(),
        session: String::new(),
    };
    worker::run(&job)
}

fn status() -> Result<(), String> {
    let config = Config::load()?;
    let describe = |path: Option<&str>| path.unwrap_or("built-in (default)").to_string();

    let on_or_off = |on: bool| if on { "on" } else { "off" };

    // Every label is padded to the same width, so the values line up. The
    // longest label, `while_working`, sets that width.
    println!("Config          {}", paths::config_file().display());
    println!("  sound         {}", on_or_off(config.sound));
    println!("  notify        {}", on_or_off(config.notify));
    println!("  volume        {}", config.volume);
    println!(
        "  max           {}",
        match config.max_seconds {
            0 => "play to the end".to_string(),
            seconds => format!("{seconds} seconds"),
        }
    );
    // What a stop does while the agent's background agents still work.
    println!(
        "  while_working {} ({})",
        config.while_working.name(),
        match config.while_working {
            WhileWorking::Silent => "quiet until the background agents are finished",
            WhileWorking::Sound => "plays the 'working' sound, no notification",
            WhileWorking::Done => "rings like any other stop",
        }
    );
    for event in [Event::Done, Event::Attention, Event::Working] {
        let sound = describe(config.sounds.get(event));
        println!("  {:<13} {sound}", event.name());
    }

    for project in &config.projects {
        println!();
        println!("Project         {}", project.path);
        for event in [Event::Done, Event::Attention, Event::Working] {
            if let Some(path) = project.get(event) {
                println!("  {:<13} {path}", event.name());
            }
        }
    }

    println!();
    for agent in &install::AGENTS {
        let state = if let Some(binary) = agent.missing_binary() {
            format!(
                "BROKEN: hooks point at {binary}, which is gone (run: yourturn install {})",
                agent.name
            )
        } else if agent.is_installed() {
            "installed".to_string()
        } else {
            format!("not installed (run: yourturn install {})", agent.name)
        };
        println!("{:<15} {state}", hook::display_name(agent.name));
    }

    println!();
    println!(
        "Recent activity ({}, times in UTC)",
        paths::log_file().display()
    );
    print_last_lines(&paths::log_file(), 10);
    Ok(())
}

fn print_last_lines(path: &Path, count: usize) {
    let Ok(text) = std::fs::read_to_string(path) else {
        println!("  nothing yet");
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    for line in &lines[lines.len().saturating_sub(count)..] {
        println!("  {line}");
    }
}
