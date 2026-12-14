//! The `--interactive` flow of `coor runner add` and `coor runner labels` (NeoTech/agent-swarm#498).

use std::io::Write;
use std::path::PathBuf;

use crate::error::{CoorError, EXIT_FAILURE};
use crate::prompt_ui::Prompter;

use super::parse::parse_list;
use super::{host, labels as run_labels, launch, Context, FEATURE};

fn write_out(out: &mut dyn Write, text: &str) -> u8 {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => 0,
        Err(_) => EXIT_FAILURE,
    }
}

/// Run `coor runner` with `main`'s stdin, stdout and stderr.
pub fn run_with_io(
    args: &[String],
    env: super::Env,
    stdin: &mut dyn std::io::Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let Some(args) = super::parse::parse(args)? else {
        let usage = format!("{}\n{}", super::parse::USAGE, crate::args::SETTINGS_USAGE);
        return Ok(write_out(out, &usage));
    };
    let interactive = args.has("interactive");
    if interactive && !crate::prompt_ui::on_terminal() {
        return Err(crate::prompt_ui::no_terminal(&format!(
            "coor runner {}",
            args.command
        )));
    }
    let settings = crate::settings::load(&args.overrides, env)?;
    let context = Context {
        store: super::Store::new(&settings.home, &settings.channel),
        args,
        settings,
        env,
    };
    if interactive {
        let mut ask = Prompter::new(stdin);
        return run(context, &mut ask, out, diag);
    }
    let text = super::run_parsed(context, diag)?;
    Ok(write_out(out, &text))
}

fn confirm(
    ask: &mut Prompter,
    out: &mut dyn Write,
    title: &str,
    what: &str,
    rows: &[(&str, String)],
) -> Result<bool, CoorError> {
    if ask.confirm(out, title, rows)? {
        return Ok(true);
    }
    writeln!(out, "{what}: not confirmed; nothing changed")
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
    Ok(false)
}

pub(super) fn run(
    context: Context,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    match context.args.command {
        "add" => add(context, ask, out, diag),
        "labels" => labels(context, ask, out, diag),
        _ => {
            let text = super::run_parsed(context, diag)?;
            Ok(write_out(out, &text))
        }
    }
}

fn add(
    mut context: Context,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if cfg!(not(unix)) {
        return Err(launch::no_host());
    }
    let labels = if context.args.has("labels") {
        let list = context.args.list("labels")?.unwrap_or_default();
        if list.is_empty() {
            return Err(CoorError::Usage(
                "coor runner add needs --labels; --interactive asks for it on a terminal".into(),
            ));
        }
        list
    } else {
        let list = ask.ask(out, "Runner labels (comma-separated)", &|answer| {
            let parsed = parse_list("labels", answer).map_err(|e| e.to_string())?;
            if parsed.is_empty() {
                return Err("give one label or more".into());
            }
            Ok(parsed)
        })?;
        context.args.set("labels", list.join(","));
        list
    };

    let template = if context.args.has("runner-dir") {
        let path = context.args.needed("runner-dir")?.to_string();
        launch::check_template(std::path::Path::new(&path))?;
        path
    } else {
        let path = ask.ask(out, "Runner directory (--runner-dir)", &|answer| {
            if answer.is_empty() {
                return Err("give the unpacked actions/runner folder".into());
            }
            launch::check_template(std::path::Path::new(answer)).map_err(|e| e.to_string())?;
            Ok(answer.to_string())
        })?;
        context.args.set("runner-dir", path.clone());
        path
    };

    let ttl = context
        .args
        .number("ttl")?
        .map_or("900s (default)".to_string(), |s| format!("{s}s"));
    let rows = vec![
        ("channel", context.settings.channel.as_str().to_string()),
        ("labels", labels.join(", ")),
        ("runner-dir", PathBuf::from(template).display().to_string()),
        ("ttl", ttl),
    ];
    if !confirm(ask, out, "coor runner add:", "runner add", &rows)? {
        return Ok(EXIT_FAILURE);
    }
    crate::features::require_on(&context.settings.endpoint, FEATURE)?;
    let text = host::add(&context, diag)?;
    Ok(write_out(out, &text))
}

fn labels(
    mut context: Context,
    ask: &mut Prompter,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    if context.args.name.is_empty() {
        context.args.name = ask.ask(out, "Runner name", &|answer| {
            if answer.is_empty() || answer.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err("give a valid runner name".into());
            }
            Ok(answer.to_string())
        })?;
    }

    let mut given = ["add", "remove", "set"]
        .into_iter()
        .filter(|option| context.args.has(option));
    let (change, values) = match (given.next(), given.next()) {
        (Some(opt), None) => {
            let list = context.args.list(opt)?.unwrap_or_default();
            if list.is_empty() && opt != "set" {
                return Err(CoorError::Usage(format!("--{opt} needs one label or more")));
            }
            (opt, list)
        }
        (None, None) => {
            let picked = ask.choose(out, "Label change", &["add", "remove", "set"])?;
            let opt = match picked.as_str() {
                "add" => "add",
                "remove" => "remove",
                _ => "set",
            };
            let list = ask.ask(
                out,
                &format!("Labels to {opt} (comma-separated)"),
                &|answer| {
                    let parsed = parse_list(opt, answer).map_err(|e| e.to_string())?;
                    if parsed.is_empty() && opt != "set" {
                        return Err(format!("--{opt} needs one label or more"));
                    }
                    Ok(parsed)
                },
            )?;
            context.args.set(opt, list.join(","));
            (opt, list)
        }
        // (None, Some(_)) cannot come from the iterator; it is the same error.
        (_, Some(_)) => {
            return Err(CoorError::Usage(
                "coor runner labels needs one of --add, --remove and --set; --interactive asks for it on a terminal".into(),
            ));
        }
    };

    let rows = vec![
        ("channel", context.settings.channel.as_str().to_string()),
        ("runner", context.args.name.clone()),
        ("change", format!("--{change}")),
        (
            "labels",
            if values.is_empty() {
                "(empty)".into()
            } else {
                values.join(", ")
            },
        ),
    ];
    let title = format!("coor runner labels {}:", context.args.name);
    if !confirm(ask, out, &title, "runner labels", &rows)? {
        return Ok(EXIT_FAILURE);
    }
    crate::features::require_on(&context.settings.endpoint, FEATURE)?;
    let text = run_labels(&context, diag)?;
    Ok(write_out(out, &text))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::channel::Channel;
    use crate::endpoint::Endpoint;
    use crate::runner::parse::parse;
    use crate::runner::store::Store;
    use crate::settings::Settings;

    fn context_with(words: &[&str], dir: &std::path::Path) -> Context<'static> {
        let argv: Vec<String> = words.iter().map(|s| s.to_string()).collect();
        let args = parse(&argv).unwrap().unwrap();
        let settings = Settings {
            home: dir.to_path_buf(),
            endpoint: Endpoint::parse("http://127.0.0.1:9").unwrap(),
            channel: Channel::parse("NeoTech/Camcraft").unwrap(),
            agent_id: Some("host-one".into()),
            groups: vec![],
        };
        Context {
            store: Store::new(&settings.home, &settings.channel),
            args,
            settings,
            env: &|_| None,
        }
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("coor-runner-int-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    // coor runner add starts a runner host: Unix only (launch::no_host).
    #[cfg(unix)]
    #[test]
    fn add_asks_omitted_fields_and_no_changes_nothing() {
        let root = temp_root("add");
        let tpl = root.join("tpl");
        std::fs::create_dir_all(&tpl).unwrap();
        std::fs::write(tpl.join("config.sh"), "#!/bin/sh\n").unwrap();
        std::fs::write(tpl.join("run.sh"), "#!/bin/sh\n").unwrap();

        let tpl_arg = tpl.display().to_string();
        let ctx = context_with(&["add", "--interactive"], &root);
        let mut input = format!("pr-test,cut\n{tpl_arg}\nno\n");
        let mut bytes = input.as_bytes();
        let mut out = Vec::new();
        let mut ask = Prompter::new(&mut bytes);
        let code = run(ctx, &mut ask, &mut out, &mut Vec::new()).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert_eq!(code, EXIT_FAILURE, "{text}");
        assert!(text.contains("Runner labels"), "{text}");
        assert!(text.contains("Runner directory"), "{text}");
        assert!(
            text.contains("runner add: not confirmed; nothing changed"),
            "{text}"
        );

        // Giving --labels skips that question.
        let ctx = context_with(&["add", "--labels", "pr-test", "--interactive"], &root);
        input = format!("{tpl_arg}\n\n");
        let mut bytes = input.as_bytes();
        let mut out = Vec::new();
        let mut ask = Prompter::new(&mut bytes);
        let code = run(ctx, &mut ask, &mut out, &mut Vec::new()).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert_eq!(code, EXIT_FAILURE, "{text}");
        assert!(!text.contains("Runner labels"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(unix))]
    #[test]
    fn add_is_refused_off_unix_before_a_question() {
        let root = temp_root("add-off-unix");
        let ctx = context_with(&["add", "--interactive"], &root);
        let mut bytes = b"pr-test\n".as_slice();
        let mut out = Vec::new();
        let mut ask = Prompter::new(&mut bytes);
        let err = run(ctx, &mut ask, &mut out, &mut Vec::new()).unwrap_err();
        assert!(matches!(err, CoorError::Unsupported(_)), "{err:?}");
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn labels_asks_omitted_fields_and_no_changes_nothing() {
        let root = temp_root("labels");
        let ctx = context_with(&["labels", "--interactive"], &root);
        let mut bytes = b"runner-1\nadd\npr-test\nno\n".as_slice();
        let mut out = Vec::new();
        let mut ask = Prompter::new(&mut bytes);
        let code = run(ctx, &mut ask, &mut out, &mut Vec::new()).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert_eq!(code, EXIT_FAILURE, "{text}");
        assert!(text.contains("Runner name"), "{text}");
        assert!(text.contains("Label change [add|remove|set]"), "{text}");
        assert!(
            text.contains("runner labels: not confirmed; nothing changed"),
            "{text}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
