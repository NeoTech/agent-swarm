//! The run of `coor join` (NeoTech/agent-swarm#75, #496): the parts of the outside world as parameters, the normal run with its check lines, `--keep-token`, and the hand-over to `--interactive`.

use std::io::{Read, Write};

use crate::channel::Channel;
use crate::error::CoorError;
use crate::{doctor, login, settings};

use super::{checks, config, discover, fetch, guided, host_config, onboard, parse, stored_agent};
use super::{Options, HELP};

/// The sign-in of `coor login` as join calls it.
pub(crate) type SignIn<'a> = &'a dyn Fn(
    &settings::Settings,
    Option<String>,
    Option<String>,
    Option<crate::credentials::Token>,
    &mut dyn Write,
) -> Result<login::Identity, CoorError>;

/// A check with the settings options of [`super::check_args`]: `coor doctor` or the notes read.
pub(crate) type Check<'a, T> =
    &'a dyn Fn(&[String], &dyn Fn(&str) -> Option<String>, &mut dyn Write) -> T;

/// `coor agent new <name> --interactive` with the prompter of the join.
pub(crate) type NewAgent<'a> = &'a dyn Fn(
    &str,
    &dyn Fn(&str) -> Option<String>,
    &mut crate::prompt_ui::Prompter,
    &mut dyn Write,
    &mut dyn Write,
) -> Result<u8, CoorError>;

/// The outside world of `coor join`: the network, the sign-in, the terminal
/// and the hand-over to `coor agent new`. A test gives each part.
pub(crate) struct Live<'a> {
    pub fetch: &'a dyn Fn(&str) -> Result<Option<String>, CoorError>,
    pub sign_in: SignIn<'a>,
    pub doctor: Check<'a, Result<String, CoorError>>,
    pub notes: Check<'a, String>,
    pub stored_agent: &'a dyn Fn(&settings::Settings) -> Option<String>,
    pub probe: checks::Probe<'a>,
    /// True when stdin and stdout are a terminal.
    pub terminal: bool,
    pub new_agent: NewAgent<'a>,
}

/// Connect a collaborator, save settings, install the project skill, and
/// check the broker. `stdin` is the stdin reader of `main`: only
/// `--interactive` reads it (#496, #497). The answer is the exit code.
pub fn run(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let live = Live {
        fetch: &fetch,
        sign_in: &login::sign_in,
        doctor: &doctor::run,
        notes: &crate::notes::after_join,
        stored_agent: &stored_agent,
        probe: checks::LIVE,
        terminal: crate::prompt_ui::on_terminal(),
        new_agent: &crate::agent::new_interactive,
    };
    run_with(words, env, (stdin, out, diag), &live)
}

pub(super) fn emit(out: &mut dyn Write, text: &str) -> Result<(), CoorError> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

/// The line that leads to the first agent (#496).
pub(super) const NEXT: &str = "next: coor agent new <name> --mode wrap|headless";

pub(crate) fn run_with(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    (stdin, out, diag): (&mut dyn Read, &mut dyn Write, &mut dyn Write),
    live: &Live,
) -> Result<u8, CoorError> {
    if words == ["--help"] || words == ["-h"] {
        emit(out, HELP)?;
        return Ok(0);
    }
    let mut options = parse(words)?;
    options.home = options.home.map(|dir| expand_home(&dir, env)).transpose()?;
    if options.interactive {
        if !live.terminal {
            return Err(crate::prompt_ui::no_terminal("coor join"));
        }
        let mut ask = crate::prompt_ui::Prompter::new(stdin);
        return guided::run(options, env, &mut ask, (out, diag), live);
    }
    let found = discover(&options, live.fetch)?;
    let home = home_of(&options, env)?;
    let worker = found.0.clone();
    let label = options.host_label.clone();
    let text = connect(options, found, env, diag, live, |args, env, diag| {
        (live.doctor)(args, env, diag)?;
        Ok((live.notes)(args, env, diag))
    })?;
    emit(out, &text)?;
    // #496: the new lines go to stderr, after the output of earlier
    // versions, and never change the exit code.
    if let Some(label) = label {
        let _ = writeln!(diag, "{}", host_config::label_line(&home, &label));
    }
    checks::report(&home, &worker, env, &live.probe, diag);
    let _ = writeln!(diag, "{NEXT}");
    Ok(0)
}

/// A settings folder that starts with `~/` (or `~` alone) is in the home
/// folder, also when the shell did not expand it: in a quoted `--home` and in
/// an answer of `--interactive`. Other `~` forms are refused.
pub(crate) fn expand_home(
    dir: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, CoorError> {
    let Some(rest) = dir.strip_prefix('~') else {
        return Ok(dir.to_string());
    };
    let rest = match rest.strip_prefix('/') {
        Some(rest) => rest,
        None if rest.is_empty() => "",
        None if cfg!(windows) && rest.starts_with('\\') => &rest[1..],
        None => {
            return Err(CoorError::Usage(
                "coor expands only ~/ in the settings folder; give the full path".into(),
            ))
        }
    };
    let user = env("HOME")
        .filter(|d| !d.is_empty())
        .or_else(|| env("USERPROFILE").filter(|d| !d.is_empty()))
        .ok_or_else(|| {
            CoorError::Config(
                "no HOME to expand ~ in the settings folder; give the full path".into(),
            )
        })?;
    let path = std::path::Path::new(&user).join(rest);
    Ok(path.to_string_lossy().into_owned())
}

/// The settings folder of the join: `--home`, else `COOR_HOME`, else `~/.coor`.
pub(super) fn home_of(
    options: &Options,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<std::path::PathBuf, CoorError> {
    settings::home_dir(
        &settings::Overrides {
            home: options.home.clone(),
            ..Default::default()
        },
        env,
    )
}

/// The identity of `--keep-token`: the agent_id of a config.toml of this
/// broker and channel, and its stored channel token. No sign-in.
fn kept_identity(
    settings: &settings::Settings,
    worker: &str,
) -> Result<login::Identity, CoorError> {
    let refuse = || {
        CoorError::Config(
            "--keep-token needs a config.toml of this broker and channel with an agent_id, and its stored token; leave out --keep-token to sign in".into(),
        )
    };
    let previous = config::read(&settings.home)?.ok_or_else(refuse)?;
    config::check(Some(&previous), worker, settings.channel.as_str(), false)
        .map_err(|_| refuse())?;
    let agent = config::old_agent(Some(&previous)).ok_or_else(refuse)?;
    let token = crate::credentials::load_channel(&settings.home, &settings.channel)
        .map_err(|_| refuse())?;
    Ok(login::Identity {
        agent,
        role: "stored token".into(),
        token,
    })
}

/// [`onboard`] with the sign-in of `live`, or the stored token with `--keep-token`.
pub(super) fn connect(
    options: Options,
    found: (String, Channel),
    env: &dyn Fn(&str) -> Option<String>,
    diag: &mut dyn Write,
    live: &Live,
    check: impl FnOnce(
        &[String],
        &dyn Fn(&str) -> Option<String>,
        &mut dyn Write,
    ) -> Result<String, CoorError>,
) -> Result<String, CoorError> {
    let keep = options.keep_token;
    let worker = found.0.clone();
    if let Some(label) = &options.host_label {
        // Before the sign-in: a label that cannot be written stops the
        // join before a token is issued (#496).
        host_config::can_set(&home_of(&options, env)?, label, options.force)?;
    }
    onboard(
        options,
        found,
        env,
        diag,
        |settings, alias, role, previous, diag| {
            if keep {
                let kept = kept_identity(settings, &worker)?;
                // The identity route (as coor doctor reads it): a token of a
                // different agent is refused before each write. No answer
                // from the broker: no check here; coor doctor runs later.
                match (live.stored_agent)(settings) {
                    Some(id) if id != kept.agent => Err(CoorError::Config(format!(
                        "the stored token is for {id}, but config.toml has agent_id {}; leave out --keep-token to sign in",
                        kept.agent
                    ))),
                    _ => Ok(kept),
                }
            } else {
                (live.sign_in)(settings, alias, role, previous, diag)
            }
        },
        check,
        live.stored_agent,
    )
}
