//! The Worker upload body: the built ES modules of worker/dist, the metadata part (Durable Object binding, SQLite migration, version record) and the multipart form; https://developers.cloudflare.com/workers/configuration/multipart-upload-metadata/ and RFC 7578 (multipart/form-data).

use std::path::Path;

use serde_json::{json, Value};

use crate::error::CoorError;

/// The module with the `fetch` handler and the `Channel` export.
pub const MAIN_MODULE: &str = "index.js";
/// The Durable Object binding and class of worker/src/index.ts.
pub const DO_BINDING: &str = "CHANNEL";
pub const DO_CLASS: &str = "Channel";
/// The tag of the one Durable Object migration (the SQLite class).
pub const MIGRATION_TAG: &str = "v1";
/// The compatibility date of the Worker tests (worker/test/support/broker.mjs).
pub const COMPATIBILITY_DATE: &str = "2026-07-01";
/// The plain-text binding that records the coor version of the Worker.
pub const VERSION_VAR: &str = "COOR_VERSION";
/// The plain-text binding that records the version id that was active
/// before this upload. `coor install --rollback` activates it.
pub const PREVIOUS_VAR: &str = "COOR_PREVIOUS_VERSION_ID";
/// The plain-text binding with the time of the install (RFC 3339, UTC).
/// `GET /health` shows it as `deployed_at`.
pub const DEPLOYED_VAR: &str = "COOR_DEPLOYED_AT";
/// The plain-text binding that says: this install made a new admin secret
/// for a Worker that was deployed. `coor install --rollback` reads it.
pub const SECRET_NEW_VAR: &str = "COOR_ADMIN_SECRET_NEW";
/// The content type of an ES module part.
pub const MODULE_TYPE: &str = "application/javascript+module";
/// The limits of a bundle. The broker is about 12 small modules.
const MAX_MODULES: usize = 200;
const MAX_BUNDLE_BYTES: u64 = 10 * 1024 * 1024;
/// How deep `read` looks into a subfolder for a module file.
const MAX_SUBFOLDER_DEPTH: usize = 8;

/// One ES module of the Worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// True for a module file name that is safe in a multipart header.
fn is_module_name(name: &str) -> bool {
    name.len() <= 100
        && name.ends_with(".js")
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// True if a subfolder holds a `*.js` file at some level. A folder that
/// cannot be read, or that is deeper than the limit, counts as "yes": the
/// caller then refuses the bundle and does not upload a part of it.
fn holds_module(dir: &Path, depth: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return true;
        };
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(true);
        if is_dir {
            if depth >= MAX_SUBFOLDER_DEPTH || holds_module(&entry.path(), depth + 1) {
                return true;
            }
        } else if entry.file_name().to_string_lossy().ends_with(".js") {
            return true;
        }
    }
    false
}

/// Read each `*.js` file of the build folder. The main module is first, and
/// the other modules follow in the order of their names. Only the top level
/// is a bundle: a subfolder with a `*.js` file is refused, because the
/// upload would not have that module.
pub fn read(dir: &Path) -> Result<Vec<Module>, CoorError> {
    let hint =
        "build the Worker with 'npm ci && npm run build' in worker/, or use --bundle <folder>";
    let entries = std::fs::read_dir(dir).map_err(|err| {
        CoorError::Config(format!(
            "cannot read the Worker build folder {}: {}; {hint}",
            dir.display(),
            err.kind()
        ))
    })?;
    let mut modules = Vec::new();
    let mut total = 0u64;
    for entry in entries {
        let entry = entry.map_err(|err| {
            CoorError::Io(format!("cannot read {}: {}", dir.display(), err.kind()))
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link to a folder is not followed: `file_type` reads the link.
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        if is_dir {
            if holds_module(&entry.path(), 1) {
                return Err(CoorError::Config(format!(
                    "the Worker build has a subfolder with module files, and coor install uploads only the top folder. Build a flat set of modules in {}",
                    dir.display()
                )));
            }
            continue;
        }
        if !name.ends_with(".js") {
            continue;
        }
        if !is_module_name(&name) {
            return Err(CoorError::Config(format!(
                "{} has a module file with a name that is not permitted (use A-Z a-z 0-9 . _ -)",
                dir.display()
            )));
        }
        let bytes = std::fs::read(entry.path()).map_err(|err| {
            CoorError::Io(format!("cannot read the module {name}: {}", err.kind()))
        })?;
        total = total.saturating_add(bytes.len() as u64);
        if modules.len() >= MAX_MODULES || total > MAX_BUNDLE_BYTES {
            return Err(CoorError::Config(format!(
                "{} is too large for a broker bundle (the limits are {MAX_MODULES} modules and {MAX_BUNDLE_BYTES} bytes)",
                dir.display()
            )));
        }
        modules.push(Module { name, bytes });
    }
    modules.sort_by(|a, b| (a.name != MAIN_MODULE, &a.name).cmp(&(b.name != MAIN_MODULE, &b.name)));
    if modules.first().map(|m| m.name.as_str()) != Some(MAIN_MODULE) {
        return Err(CoorError::Config(format!(
            "{} has no {MAIN_MODULE}; {hint}",
            dir.display()
        )));
    }
    Ok(modules)
}

/// What one upload records in the Worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record<'a> {
    /// The rolling version of this coor (`COOR_VERSION`).
    pub version: &'a str,
    /// The time of the install (`COOR_DEPLOYED_AT`).
    pub deployed_at: &'a str,
    /// The version id that is active before the upload.
    pub previous_version_id: Option<&'a str>,
    /// True if this install replaces the admin secret of a deployed Worker.
    pub admin_secret_new: bool,
    /// True if the Worker does not have the Durable Object migration.
    pub with_migration: bool,
}

/// The metadata part of the upload.
/// - The Durable Object binding `CHANNEL` of the class `Channel`.
/// - `COOR_VERSION`, `COOR_DEPLOYED_AT` and, after the first install,
///   `COOR_PREVIOUS_VERSION_ID`.
/// - `COOR_ADMIN_SECRET_NEW`, only when the install replaces the admin
///   secret of a deployed Worker.
/// - `keep_bindings`: an upload keeps the secrets of the Worker.
/// - The migration, only when the Worker does not have it: a migration is
///   applied one time.
pub fn metadata(record: &Record<'_>) -> Value {
    let text = |name: &str, text: &str| json!({"type": "plain_text", "name": name, "text": text});
    let mut bindings = vec![
        json!({"type": "durable_object_namespace", "name": DO_BINDING, "class_name": DO_CLASS}),
        text(VERSION_VAR, record.version),
        text(DEPLOYED_VAR, record.deployed_at),
    ];
    if let Some(id) = record.previous_version_id {
        bindings.push(text(PREVIOUS_VAR, id));
    }
    if record.admin_secret_new {
        bindings.push(text(SECRET_NEW_VAR, "1"));
    }
    let mut metadata = json!({
        "main_module": MAIN_MODULE,
        "compatibility_date": COMPATIBILITY_DATE,
        "bindings": bindings,
        "keep_bindings": ["secret_text"],
    });
    if record.with_migration {
        metadata["migrations"] =
            json!({"new_tag": MIGRATION_TAG, "new_sqlite_classes": [DO_CLASS]});
    }
    metadata
}

/// A new boundary: 32 random hexadecimal digits after a fixed word. No
/// module of the bundle holds it.
pub fn new_boundary(modules: &[Module]) -> Result<String, CoorError> {
    for _ in 0..4 {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)
            .map_err(|err| CoorError::Io(format!("no random source for the upload: {err}")))?;
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let boundary = format!("coor-form-{hex}");
        let found = |m: &Module| {
            m.bytes
                .windows(boundary.len())
                .any(|w| w == boundary.as_bytes())
        };
        if !modules.iter().any(found) {
            return Ok(boundary);
        }
    }
    Err(CoorError::Io(
        "cannot make a form boundary for the upload".into(),
    ))
}

/// The multipart body: the part `metadata`, then one part for each module.
pub fn multipart(metadata: &Value, modules: &[Module], boundary: &str) -> Vec<u8> {
    let mut body = Vec::new();
    let mut part = |name: &str, file: bool, kind: &str, bytes: &[u8]| {
        let file_name = if file {
            format!("; filename=\"{name}\"")
        } else {
            String::new()
        };
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"{file_name}\r\nContent-Type: {kind}\r\n\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    };
    part(
        "metadata",
        false,
        "application/json",
        metadata.to_string().as_bytes(),
    );
    for module in modules {
        part(&module.name, true, MODULE_TYPE, &module.bytes);
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

#[cfg(test)]
mod tests;
