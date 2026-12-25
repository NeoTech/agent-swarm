//! `coor join --interactive` (NeoTech/agent-swarm#496, the convention of #498): ask for each value that no flag gave, show what was found before each step, confirm a summary with no token, then join and offer `coor agent new` with the same prompter.

use std::cell::RefCell;
use std::io::Write;

use crate::error::{CoorError, EXIT_FAILURE};
use crate::prompt_ui::Prompter;

use super::flow::{connect, emit, home_of, Live, NEXT};
use super::{agent_name, channel, checks, config, discover, host_config, role_name, Options};

fn say(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    emit(out, &format!("{text}\n"))
}

/// An answer that can be empty: `None`, else the value that `valid` accepts.
fn optional(
    ask: &mut Prompter,
    out: &mut dyn Write,
    question: &str,
    valid: &dyn Fn(&str) -> bool,
    why: &str,
) -> Result<Option<String>, CoorError> {
    ask.ask(out, question, &|text| match text {
        "" => Ok(None),
        text if valid(text) => Ok(Some(text.to_string())),
        _ => Err(why.to_string()),
    })
}

/// What the settings folder holds, for the line before the questions.
enum Found {
    New,
    Same(String),
    Replaced,
}

/// Run `coor join --interactive`. The answer is the exit code.
pub(super) fn run(
    mut options: Options,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    (out, diag): (&mut dyn Write, &mut dyn Write),
    live: &Live,
) -> Result<u8, CoorError> {
    say(out, "coor join --interactive: coor asks only for the values that no flag gave. It writes nothing before you confirm; no or Ctrl-C changes nothing.")?;
    say(out, &checks::tools_line(env("PATH").as_deref()))?;
    if options.repo.is_empty() {
        options.repo = ask.ask(out, "Repository of the team (owner/repo)", &|text| {
            channel(text)
                .map(|_| text.to_string())
                .map_err(|_| "type owner/repo".to_string())
        })?;
    }
    if options.worker.is_none() {
        say(
            out,
            &format!("broker: reading .coor.toml of {}", options.repo),
        )?;
    }
    let found = discover(&options, live.fetch)?;
    let (worker, target) = (found.0.clone(), found.1.clone());
    say(
        out,
        &format!("broker: {worker}, channel {}", target.as_str()),
    )?;
    let endpoint = crate::endpoint::Endpoint::parse(&worker)?;
    let health = (live.probe.health)(&endpoint);
    say(out, &checks::version_line(crate::VERSION, health))?;

    if options.home.is_none() {
        let default = home_of(&options, env)?.to_string_lossy().into_owned();
        let question = format!("Settings folder (empty: {default})");
        let chosen = ask.ask(out, &question, &|text| match text {
            "" => Ok(default.clone()),
            text => crate::settings::expand_home(text, env).map_err(|err| err.to_string()),
        })?;
        options.home = Some(chosen);
    }
    let home = home_of(&options, env)?;
    let previous = config::read(&home)?;
    let state = match previous.as_deref() {
        None => Found::New,
        Some(text) => match config::check(Some(text), &worker, target.as_str(), false) {
            Ok(()) => Found::Same(config::old_agent(Some(text)).unwrap_or_default()),
            Err(_) if options.force => Found::Replaced,
            Err(err) => return Err(err),
        },
    };
    say(
        out,
        &match &state {
            Found::New => format!(
                "settings: {} has no config.toml; join writes it",
                home.display()
            ),
            Found::Same(agent) => format!(
                "settings: config.toml of {} is for this channel, agent_id {agent}",
                home.display()
            ),
            Found::Replaced => format!(
                "settings: config.toml of {} differs; --force replaces it",
                home.display()
            ),
        },
    )?;
    let stored = matches!(state, Found::Same(_))
        && crate::credentials::load_channel(&home, &target, &endpoint).is_ok();
    if stored && !options.keep_token && options.agent.is_none() && options.role.is_none() {
        say(
            out,
            "settings: a token of this channel is stored (--keep-token keeps it)",
        )?;
        options.keep_token = !ask
            .choose(
                out,
                "Sign in with GitHub again for a new token",
                &["yes", "no"],
            )?
            .eq("yes");
    }
    if !options.keep_token {
        if options.agent.is_none() {
            options.agent = optional(
                ask,
                out,
                "Agent name suffix (--agent; empty: none, the broker gives gh-<id>)",
                &agent_name,
                "use a-z, 0-9, . and -, at most 44 characters",
            )?;
        }
        if options.role.is_none() {
            options.role = optional(
                ask,
                out,
                "Role limit (--role reader|sender|worker; empty: the role that the broker gives)",
                &role_name,
                "type reader, sender, worker or nothing",
            )?;
        }
    }
    say(out, &checks::host_label_line(&home, live.probe.machine))?;
    if options.host_label.is_none() {
        options.host_label = optional(
            ask,
            out,
            "Host label (--host-label; a-z, 0-9 and -; empty: no change)",
            &crate::host::is_label,
            "use 1 to 32 of a-z, 0-9 and -",
        )?;
    }

    let skill = std::env::current_dir()
        .map(|dir| dir.join(crate::skill::DEFAULT_FOLDER))
        .unwrap_or_else(|_| crate::skill::DEFAULT_FOLDER.into())
        .join(crate::skill::FILE_NAME);
    let none = |value: &Option<String>, empty: &str| value.clone().unwrap_or_else(|| empty.into());
    let rows = vec![
        ("repository", options.repo.clone()),
        ("broker", worker.clone()),
        ("channel", target.as_str().to_string()),
        ("settings folder", home.display().to_string()),
        (
            "config.toml",
            match &state {
                Found::New => "new".into(),
                Found::Same(agent) => format!("kept (agent_id {agent})"),
                Found::Replaced => "replaced (--force)".into(),
            },
        ),
        (
            "token",
            if options.keep_token {
                "the stored token; no sign-in".into()
            } else {
                format!(
                    "GitHub sign-in (agent name suffix {}, role {})",
                    none(&options.agent, "none"),
                    none(&options.role, "of the broker")
                )
            },
        ),
        ("skill", skill.display().to_string()),
        (
            "host label",
            options
                .host_label
                .clone()
                .map_or("no change".into(), |l| format!("set {l}")),
        ),
    ];
    if !ask.confirm(out, &format!("coor join {}:", options.repo), &rows)? {
        say(out, "join: not confirmed; nothing changed")?;
        return Ok(EXIT_FAILURE);
    }

    let label = options.host_label.clone();
    let doctor = RefCell::new(None);
    let joined = connect(options, found, env, diag, live, |args, env, diag| {
        let result = (live.doctor)(args, env, diag);
        let notes = match result {
            Ok(_) => (live.notes)(args, env, diag),
            Err(_) => String::new(),
        };
        *doctor.borrow_mut() = Some(result);
        Ok(notes)
    });
    let text = match joined {
        Ok(text) => text,
        Err(err) => {
            let Some(message) = crate::access::waiting(&err) else {
                return Err(err);
            };
            say(out, &format!("join: {message}"))?;
            say(out, "join: the request waits for an admin; nothing is written yet. After the approval, run the same coor join command again: it signs in and continues.")?;
            return Ok(EXIT_FAILURE);
        }
    };
    emit(out, &text)?;
    if let Some(label) = label {
        say(out, &host_config::label_line(&home, &label))?;
    }
    say(out, &checks::preflight_line(&home, &live.probe))?;
    // A failed doctor is a line and exit 1, as in `coor agent new`. The
    // offer of the first agent stays: its own doctor shows the problem too.
    let doctor_ok = match doctor.into_inner() {
        Some(Ok(text)) => {
            let lines = text.trim_end().replace('\n', "\ndoctor: ");
            say(out, &format!("doctor: {lines}"))?;
            true
        }
        Some(Err(err)) => {
            say(out, &format!("doctor: FAILED: {err}"))?;
            say(out, "join: correct the problem, then run coor doctor")?;
            false
        }
        None => true,
    };
    // The hand-over gets the settings of this join, so coor agent new asks
    // only for what is still unknown (not the channel again).
    let (home_text, channel) = (home.to_string_lossy().into_owned(), target.as_str());
    let joined = |key: &str| match key {
        "COOR_HOME" => Some(home_text.clone()),
        "COOR_WORKER_URL" => Some(worker.clone()),
        "COOR_CHANNEL" => Some(channel.to_string()),
        "COOR_AGENT_ID" => None,
        _ => env(key),
    };
    let code = first_agent(&joined, ask, (out, diag), live)?;
    Ok(if doctor_ok { code } else { EXIT_FAILURE })
}

/// Offer `coor agent new <name> --interactive` with the same prompter, or print the line.
fn first_agent(
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    (out, diag): (&mut dyn Write, &mut dyn Write),
    live: &Live,
) -> Result<u8, CoorError> {
    if cfg!(windows) {
        say(out, &format!("{NEXT} (on Linux, macOS or WSL)"))?;
        return Ok(0);
    }
    let name = ask.ask(
        out,
        "Name of the first agent, for coor agent new --interactive (empty: not now)",
        &|text| match text {
            "" => Ok(None),
            text => crate::agent::layout::check_name(text)
                .map(|()| Some(text.to_string()))
                .map_err(|err| err.to_string()),
        },
    )?;
    match name {
        None => {
            say(out, NEXT)?;
            Ok(0)
        }
        Some(name) => {
            say(out, &format!("join: coor agent new {name} --interactive"))?;
            (live.new_agent)(&name, env, ask, out, diag)
        }
    }
}
