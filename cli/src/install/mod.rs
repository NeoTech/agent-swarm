//! `coor install`: deploy the broker Worker to the Cloudflare account of the user with the Cloudflare REST API, and roll a deploy back; work plan from NeoTech/agent-swarm#4, version rules from NeoTech/agent-swarm#23, secret rules from NeoTech/agent-swarm#19. API reference: https://developers.cloudflare.com/api/resources/workers/.

pub mod admin;
pub mod admin_login;
pub mod args;
pub mod bundle;
pub mod bundle_version;
pub mod cf_api;
pub mod cf_calls;
pub mod cf_credentials;
pub mod clock;
pub mod cloudflare_admin;
mod deploy;
mod interactive;
mod login_options;
pub mod secret_file;
pub mod version;

use std::io::Write;
use std::path::Path;

use self::args::InstallArgs;
use self::cf_api::{Api, Method};
use self::cf_calls::Target;
use crate::error::CoorError;
use crate::settings::{self, Overrides};

pub use interactive::run as run_interactive;

/// The version that `coor install` records in the Worker: the rolling
/// version of this build (NeoTech/agent-swarm#23: one version for the CLI
/// and the Worker).
pub const CLI_VERSION: &str = crate::VERSION;

/// Write one line. A closed stream is an error, not a panic.
pub(crate) fn say(stream: &mut dyn Write, line: &str) -> Result<(), CoorError> {
    writeln!(stream, "{line}")
        .map_err(|err| CoorError::Io(format!("cannot write the output: {}", err.kind())))
}

/// The calls of a deploy or a rollback, in their order: method, path and a
/// note. The list has no header and no token.
fn planned_calls(target: &Target, rollback: bool) -> Vec<(Method, String, &'static str)> {
    let version = target.version_path("<active version id>");
    if rollback {
        return vec![
            (
                Method::Get,
                target.deployments_path(),
                "find the active version",
            ),
            (
                Method::Get,
                version,
                "read the recorded previous version id",
            ),
            (
                Method::Post,
                target.deployments_path(),
                "activate the previous version",
            ),
        ];
    }
    vec![
        (
            Method::Get,
            target.scripts_path(),
            "find the Worker and its migration tag",
        ),
        (
            Method::Get,
            target.deployments_path(),
            "only if the Worker exists: find the active version",
        ),
        (
            Method::Get,
            version,
            "only if the Worker exists: read the deployed coor version",
        ),
        (
            Method::Get,
            target.account_subdomain_path(),
            "read the workers.dev subdomain of the account (before a change)",
        ),
        (
            Method::Put,
            target.script_path(),
            "upload the modules, the Durable Object binding and the migration",
        ),
        (
            Method::Put,
            target.secrets_path(),
            "set the Worker secret COOR_ADMIN_SECRET",
        ),
        (
            Method::Post,
            target.script_subdomain_path(),
            "enable the workers.dev route",
        ),
    ]
}

fn dry_run(
    args: &InstallArgs,
    target: &Target,
    api_base: &str,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    say(
        out,
        &format!("dry run: no call is made. API address: {api_base}"),
    )?;
    if !args.rollback {
        let modules = bundle::read(Path::new(&args.bundle))?;
        let built = bundle_version::check(Path::new(&args.bundle), CLI_VERSION, args.force, diag)?;
        let worker_version = built.as_deref().unwrap_or(CLI_VERSION);
        say(
            out,
            &format!(
                "would upload {} modules from {} as the Worker {} with the version {worker_version}",
                modules.len(),
                args.bundle,
                target.script
            ),
        )?;
    }
    for (method, path, note) in planned_calls(target, args.rollback) {
        say(out, &format!("{} {path}  # {note}", method.word()))?;
    }
    Ok(())
}

/// Run `coor install` with `main`'s stdin, stdout and stderr (#498).
pub fn run_with_io(
    words: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn std::io::Read,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<u8, CoorError> {
    let parsed = args::parse_install(words)?;
    if parsed.help {
        return out
            .write_all(args::INSTALL_USAGE.as_bytes())
            .and_then(|()| out.flush())
            .map(|()| 0)
            .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")));
    }
    if parsed.interactive {
        if !crate::prompt_ui::on_terminal() {
            return Err(crate::prompt_ui::no_terminal("coor install"));
        }
        let mut ask = crate::prompt_ui::Prompter::new(stdin);
        return interactive::run(&parsed, env, &mut ask, out, diag);
    }
    run(&parsed, env, out, diag)?;
    Ok(0)
}

/// Run `coor install`. `env` reads one environment variable. `out` gets the
/// result lines, and `diag` gets the notes. No line holds a secret.
pub fn run(
    args: &InstallArgs,
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let overrides = Overrides {
        home: args.home.clone(),
        ..Overrides::default()
    };
    let home = settings::home_dir(&overrides, env)?;
    let account = cf_credentials::load(&home, args.account.as_deref(), diag)?;
    let api_base = cf_api::base_url(env)?;
    execute(args, account, &home, &api_base, out, diag)
}

pub(crate) fn execute(
    args: &InstallArgs,
    account: cf_credentials::Account,
    home: &Path,
    api_base: &str,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let downloaded;
    let mut selected = args.clone();
    if let Some(tag) = &args.release {
        // In the settings folder, not in the temporary folder.
        crate::cursor::create_private_dir(home)?;
        downloaded = crate::release::TempDir::in_folder(home)?;
        let bundle = downloaded.path.join("bundle");
        crate::release::install_asset(tag, &bundle, crate::release::Asset::Worker)?;
        selected.bundle = bundle.to_string_lossy().into_owned();
    }
    let args = &selected;
    let target = Target {
        account_id: account.account_id.clone(),
        script: args.name.clone(),
    };
    if args.dry_run {
        return dry_run(args, &target, api_base, out, diag);
    }
    let api = Api::new(api_base, &account.token);
    if args.rollback {
        deploy::rollback(&api, &target, out, diag)
    } else {
        deploy::deploy(args, &api, &target, &account.name, home, out, diag)
    }
}
