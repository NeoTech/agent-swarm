//! The steps of a deploy and of a rollback for `coor install`: version check, upload, secret, workers.dev route; plan from NeoTech/agent-swarm#4 and NeoTech/agent-swarm#23, Cloudflare Workers versions and deployments (https://developers.cloudflare.com/workers/configuration/versions-and-deployments/).

use std::io::Write;
use std::path::Path;

use super::args::InstallArgs;
use super::bundle::{self, MIGRATION_TAG, PREVIOUS_VAR, VERSION_VAR};
use super::cf_api::Api;
use super::cf_calls::{self, Target};
use super::{admin, say, version, CLI_VERSION};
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
    match std::fs::write(&path, format!("worker_url = \"{url}\"\n")) {
        Ok(()) => say(
            out,
            &format!(
                "settings: wrote worker_url to {}; add the line channel = \"<owner>/<repo>\"",
                path.display()
            ),
        ),
        Err(err) => say(
            diag,
            &format!("note: cannot write {}: {}", path.display(), err.kind()),
        ),
    }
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
    let modules = bundle::read(Path::new(&args.bundle))?;
    let before = check_before(api, target, args.force)?;
    // The secret is in its file before a call changes the account. If a
    // later step fails, the next run uses the same secret.
    let admin = admin::load_or_create(home, diag)?;
    if admin.created && before.active_version_id.is_some() {
        say(diag, "note: this settings folder had no admin secret. A new one replaces the admin secret of the deployed Worker")?;
    }
    let metadata = bundle::metadata(
        CLI_VERSION,
        before.active_version_id.as_deref(),
        before.needs_migration,
    );
    let boundary = bundle::new_boundary(&modules)?;
    let form = bundle::multipart(&metadata, &modules, &boundary);
    cf_calls::upload(api, target, &boundary, &form)?;
    cf_calls::put_secret(api, target, admin::ADMIN_SECRET_NAME, &admin.secret)?;
    cf_calls::enable_subdomain(api, target)?;
    let url = cf_calls::broker_url(api, target)?;
    say(out, &format!("deployed: the Worker {} with the version {CLI_VERSION} ({} modules) to the account '{account_name}'", target.script, modules.len()))?;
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
            "admin secret: in {} (file mode 0600) and in the Worker secret {}; it is not printed",
            home.join(admin::ADMIN_FILE).display(),
            admin::ADMIN_SECRET_NAME
        ),
    )?;
    write_config(home, &url, out, diag)?;
    say(out, &format!("broker URL: {url}"))
}

/// Activate the version that was active before the last install. The id is
/// in the Worker (`COOR_PREVIOUS_VERSION_ID`), so each machine can do this.
pub fn rollback(api: &Api, target: &Target, out: &mut dyn Write) -> Result<(), CoorError> {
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
    )
}
