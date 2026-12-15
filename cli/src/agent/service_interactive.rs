//! The `--interactive` flow of `coor agent service` (NeoTech/agent-swarm#498).

use std::io::Write;
use std::path::Path;

use crate::error::{CoorError, EXIT_FAILURE};
use crate::prompt_ui::Prompter;

use super::super::layout;
use super::super::service_args::{Action, ServiceArgs};
use super::super::service_ctl::{Runner, SystemRunner};
use super::{all_names, expected, host_and_agents, run_on, say, Host};

fn action_word(action: Action) -> &'static str {
    match action {
        Action::Install => "install",
        Action::Check => "check",
        Action::Remove => "remove",
    }
}

/// Guided `coor agent service --interactive` with the host's service runner.
pub fn run(
    args: &ServiceArgs,
    env: &dyn Fn(&str) -> Option<String>,
    ask: &mut Prompter,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let (host, agents) = host_and_agents(args, env)?;
    run_on_interactive(args, &host, &agents, &mut SystemRunner, ask, out)
}

/// Ask only for omitted target/action, show a summary and confirm before writing.
pub fn run_on_interactive(
    args: &ServiceArgs,
    host: &Host,
    agents: &Path,
    runner: &mut dyn Runner,
    ask: &mut Prompter,
    out: &mut dyn Write,
) -> Result<u8, CoorError> {
    let mut resolved = args.clone();
    if !resolved.action_given && !resolved.dry_run {
        let picked = ask.choose(out, "Service action", &["install", "check", "remove"])?;
        resolved.action = match picked.as_str() {
            "install" => Action::Install,
            "check" => Action::Check,
            _ => Action::Remove,
        };
    }
    let installed = resolved.action != Action::Install;
    if resolved.name.is_none() && !resolved.all {
        let available = all_names(host, agents, installed)?;
        if !available.is_empty() {
            say(
                out,
                &format!("agents in {}: {}", agents.display(), available.join(", ")),
            )?;
        }
        let target = ask.ask(out, "Agent name, or 'all'", &|answer| {
            if answer == "all" {
                return Ok(None);
            }
            layout::check_name(answer).map_err(|e| e.to_string())?;
            Ok(Some(answer.to_string()))
        })?;
        match target {
            Some(name) => resolved.name = Some(name),
            None => resolved.all = true,
        }
    }

    let names = match &resolved.name {
        Some(name) => vec![name.clone()],
        None => all_names(host, agents, installed)?,
    };
    if names.is_empty() {
        say(
            out,
            &format!("no agent folders with an agent.env in {}", agents.display()),
        )?;
        return Ok(0);
    }

    // A real install without the tool fails: refuse before the confirmation.
    // A dry run only shows the unit and the warning, as without --interactive.
    if resolved.action == Action::Install && !resolved.dry_run && names.len() == 1 {
        let (_, warning) = expected(host, agents, &names[0])?;
        if let Some(why) = warning {
            return Err(CoorError::Config(why));
        }
    }

    if !resolved.dry_run && resolved.action != Action::Check {
        let word = action_word(resolved.action);
        let unit_desc = if names.len() == 1 {
            host.unit_dir
                .join(host.kind.file_name(&names[0]))
                .display()
                .to_string()
        } else {
            host.unit_dir.display().to_string()
        };
        let target_desc = if resolved.name.is_some() {
            names[0].clone()
        } else {
            format!("all ({})", names.join(", "))
        };
        let rows = vec![
            ("action", word.to_string()),
            ("agents folder", agents.display().to_string()),
            ("target", target_desc),
            ("service file", unit_desc),
        ];
        let question = if resolved.action == Action::Remove {
            "Remove these services?"
        } else {
            "Write these settings?"
        };
        if !ask.confirm_as(out, &format!("coor agent service {word}:"), &rows, question)? {
            say(out, "agent service: not confirmed; nothing changed")?;
            return Ok(EXIT_FAILURE);
        }
    }

    run_on(&resolved, host, agents, runner, out)
}
