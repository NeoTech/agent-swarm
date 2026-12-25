//! The steps of a deploy and of a rollback for `coor install`: version check, upload, secret, workers.dev route; plan from NeoTech/agent-swarm#4 and NeoTech/agent-swarm#23, Cloudflare Workers versions and deployments (https://developers.cloudflare.com/workers/configuration/versions-and-deployments/).

use std::io::Write;
use std::path::Path;

use super::admin::{self, AdminSecret};
use super::args::InstallArgs;
use super::bundle::{self, Record, MIGRATION_TAG, PREVIOUS_VAR, SECRET_NEW_VAR, VERSION_VAR};
use super::cf_api::Api;
use super::cf_calls::{self, Target};
use super::secret_file::PRIVATE_WORDS;
use super::{bundle_version, clock, say, version, CLI_VERSION};
use crate::error::CoorError;
use crate::settings::CONFIG_FILE;

/// The state of the Worker before a deploy.
struct Before {
    /// The version id that gets the traffic now.
    active_version_id: Option<String>,
    /// True if the Worker needs the Durable Object migration.
    needs_migration: bool,
}

fn var<'a>(vars: &'a [(String, String)], name: &str) -> Option<&'a str> {
    vars.iter()
        .find(|(key, _)| key == name)
        .map(|(_, text)| text.as_str())
}

/// Read the state of the Worker and apply the rules of NeoTech/agent-swarm#23:
/// no deploy over a newer version, and no deploy over a Worker that coor did
/// not install, unless `--force`.
fn check_before(api: &Api, target: &Target, force: bool) -> Result<Before, CoorError> {
    let Some(script) = cf_calls::find_script(api, target)? else {
        return Ok(Before {
            active_version_id: None,
            needs_migration: true,
        });
    };
    let active_version_id = cf_calls::active_version_id(api, target)?;
    let vars = match &active_version_id {
        Some(id) => cf_calls::version_vars(api, target, id)?,
        None => Vec::new(),
    };
    let name = &target.script;
    match var(&vars, VERSION_VAR).map(|deployed| (deployed, version::is_newer(deployed, CLI_VERSION))) {
        _ if force => {}
        None => {
            return Err(CoorError::Config(format!(
                "the account has a Worker with the name {name} that coor did not install (it has no {VERSION_VAR}). Use a different --name, or --force to replace it"
            )))
        }
        Some((_, None)) => {
            return Err(CoorError::Config(format!(
                "the {VERSION_VAR} of the deployed Worker {name} is not a version. Use --force to replace the Worker"
            )))
        }
        Some((deployed, Some(true))) => {
            return Err(CoorError::Config(format!(
                "the deployed Worker {name} has the version {deployed}, which is newer than this coor ({CLI_VERSION}). Install the newer coor, or use --force to deploy the older version"
            )))
        }
        Some((_, Some(false))) => {}
    }
    let needs_migration = match script.migration_tag.as_deref() {
        None => true,
        Some(MIGRATION_TAG) => false,
        Some(_) => {
            return Err(CoorError::Config(format!(
                "the Worker {name} has a Durable Object migration tag that this coor does not know (it knows {MIGRATION_TAG}). Install the newer coor, or use a different --name"
            )))
        }
    };
    Ok(Before {
        active_version_id,
        needs_migration,
    })
}

/// Write `worker_url` to a new config.toml. An existing file is not changed.
fn write_config(
    home: &Path,
    url: &str,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let path = home.join(CONFIG_FILE);
    if path.exists() {
        return say(
            out,
            &format!(
                "settings: {} exists and was not changed; its worker_url must be the broker URL",
                path.display()
            ),
        );
    }
    // As `coor join` writes it: a whole private file under a free name (#652).
    // A JSON string of an URL is also a TOML basic string.
    let text = format!("worker_url = {}\n", serde_json::json!(url));
    match super::secret_file::write_new_private(&path, &text) {
        Ok(()) => say(
            out,
            &format!(
                "settings: wrote worker_url to {}; add the line channel = \"<owner>/<repo>\"",
                path.display()
            ),
        ),
        Err(err) => say(diag, &format!("note: {err}")),
    }
}

/// The admin secret of this settings folder, or a new one. A new secret
/// for a Worker that is deployed replaces the secret of a live broker: the
/// admin on the machine of the first install loses access. That is refused
/// unless `--force` (AGENTS.md: correct, or visibly refuse).
fn admin_secret(
    home: &Path,
    name: &str,
    live: bool,
    force: bool,
    diag: &mut dyn Write,
) -> Result<AdminSecret, CoorError> {
    if let Some(secret) = admin::load(home, diag)? {
        return Ok(AdminSecret {
            secret,
            created: false,
        });
    }
    if live && !force {
        // The line has a limit of 300 characters, so it has no path.
        return Err(CoorError::Config(format!(
            "the Worker {name} is deployed, and this settings folder has no admin secret. Copy {} from the machine of the first install, or use --force: a new secret replaces the live one, and the first admin loses access",
            admin::ADMIN_FILE
        )));
    }
    let secret = admin::create(home)?;
    if live {
        say(diag, "note: this settings folder had no admin secret. --force made a new one, and it replaces the admin secret of the deployed Worker")?;
    }
    Ok(AdminSecret {
        secret,
        created: true,
    })
}

/// Deploy the Worker. A second run updates the Worker: the secret and the
/// stored messages stay.
pub fn deploy(
    args: &InstallArgs,
    api: &Api,
    target: &Target,
    account_name: &str,
    home: &Path,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let bundle_dir = Path::new(&args.bundle);
    let modules = bundle::read(bundle_dir)?;
    let built = bundle_version::check(bundle_dir, CLI_VERSION, args.force, diag)?;
    let worker_version = built.as_deref().unwrap_or(CLI_VERSION);
    let before = check_before(api, target, args.force)?;
    // The account must have a workers.dev subdomain. This is read before a
    // call changes the account, so a first install is not left half done.
    let url = cf_calls::broker_url(api, target)?;
    let live = before.active_version_id.is_some();
    // The secret is in its file before a call changes the account. If a
    // later step fails, the next run uses the same secret.
    let admin = admin_secret(home, &target.script, live, args.force, diag)?;
    let deployed_at = clock::utc_now();
    let metadata = bundle::metadata(&Record {
        version: worker_version,
        deployed_at: &deployed_at,
        previous_version_id: before.active_version_id.as_deref(),
        admin_secret_new: admin.created && live,
        with_migration: before.needs_migration,
    });
    let boundary = bundle::new_boundary(&modules)?;
    let form = bundle::multipart(&metadata, &modules, &boundary);
    cf_calls::upload(api, target, &boundary, &form)?;
    cf_calls::put_secret(api, target, admin::ADMIN_SECRET_NAME, &admin.secret)?;
    cf_calls::enable_subdomain(api, target)?;
    say(out, &format!("deployed: the Worker {} with the version {worker_version} ({} modules) to the account '{account_name}' at {deployed_at}", target.script, modules.len()))?;
    match &before.active_version_id {
        Some(id) => say(
            out,
            &format!("previous version id: {id} ('coor install --rollback' activates it)"),
        )?,
        None => say(out, "previous version id: none (first install)")?,
    }
    say(
        out,
        &format!(
            "admin secret: in {} ({PRIVATE_WORDS}) and in the Worker secret {}; it is not printed",
            home.join(admin::ADMIN_FILE).display(),
            admin::ADMIN_SECRET_NAME
        ),
    )?;
    write_config(home, &url, out, diag)?;
    say(out, &format!("broker URL: {url}"))
}

/// Activate the version that was active before the last install. The id is
/// in the Worker (`COOR_PREVIOUS_VERSION_ID`), so each machine can do this.
/// A Worker secret is a part of a version: the version that comes back has
/// the admin secret of its own time.
pub fn rollback(
    api: &Api,
    target: &Target,
    out: &mut dyn Write,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    let name = &target.script;
    let active = cf_calls::active_version_id(api, target)?.ok_or_else(|| {
        CoorError::Config(format!(
            "the Worker {name} has no deployment; there is no version to go back to"
        ))
    })?;
    let vars = cf_calls::version_vars(api, target, &active)?;
    let previous = var(&vars, PREVIOUS_VAR)
        .filter(|id| cf_calls::is_version_id(id))
        .ok_or_else(|| {
            CoorError::Config(format!(
                "the active version of the Worker {name} records no previous version ({PREVIOUS_VAR}): it is the first install, or coor did not install it"
            ))
        })?;
    cf_calls::activate_version(api, target, previous, "coor install --rollback")?;
    say(
        out,
        &format!(
            "rolled back: the Worker {name} now runs the version id {previous} (it ran {active})"
        ),
    )?;
    if var(&vars, SECRET_NEW_VAR).is_some() {
        say(
            diag,
            &format!("warning: the install that is now rolled back made a new admin secret. The Worker {name} has the admin secret of the install before it again. A {} file with the newer secret does not agree with the broker now: run 'coor install' again from the machine with that file, or use the file of the first install", admin::ADMIN_FILE),
        )?;
    }
    Ok(())
}
