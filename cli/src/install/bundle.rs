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
/// The content type of an ES module part.
pub const MODULE_TYPE: &str = "application/javascript+module";
/// The limits of a bundle. The broker is about 12 small modules.
const MAX_MODULES: usize = 200;
const MAX_BUNDLE_BYTES: u64 = 10 * 1024 * 1024;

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

/// Read each `*.js` file of the build folder. The main module is first, and
/// the other modules follow in the order of their names.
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

/// The metadata part of the upload.
/// - The Durable Object binding `CHANNEL` of the class `Channel`.
/// - `COOR_VERSION` and, after the first install, `COOR_PREVIOUS_VERSION_ID`.
/// - `keep_bindings`: an upload keeps the secrets of the Worker.
/// - The migration, only when the Worker does not have it: a migration is
///   applied one time.
pub fn metadata(version: &str, previous_version_id: Option<&str>, with_migration: bool) -> Value {
    let mut bindings = vec![
        json!({"type": "durable_object_namespace", "name": DO_BINDING, "class_name": DO_CLASS}),
        json!({"type": "plain_text", "name": VERSION_VAR, "text": version}),
    ];
    if let Some(id) = previous_version_id {
        bindings.push(json!({"type": "plain_text", "name": PREVIOUS_VAR, "text": id}));
    }
    let mut metadata = json!({
        "main_module": MAIN_MODULE,
        "compatibility_date": COMPATIBILITY_DATE,
        "bindings": bindings,
        "keep_bindings": ["secret_text"],
    });
    if with_migration {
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
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coor-bundle-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_main_module_is_first_and_other_files_are_not_read() {
        let dir = temp_dir("read");
        for (name, text) in [
            ("auth.js", "a"),
            ("index.js", "i"),
            ("zeta.js", "z"),
            ("index.d.ts", "t"),
            ("notes.txt", "n"),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let names: Vec<String> = read(&dir).unwrap().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["index.js", "auth.js", "zeta.js"]);
    }

    #[test]
    fn a_bad_folder_is_a_config_error() {
        let dir = temp_dir("bad");
        assert!(read(&dir.join("none"))
            .unwrap_err()
            .to_string()
            .contains("npm run build"));
        std::fs::write(dir.join("auth.js"), "a").unwrap();
        assert!(read(&dir).unwrap_err().to_string().contains("no index.js"));
        std::fs::write(dir.join("index.js"), "i").unwrap();
        std::fs::write(dir.join("a\"b.js"), "x").unwrap();
        assert_eq!(read(&dir).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn the_metadata_has_the_binding_the_version_and_the_migration() {
        let first = metadata("0.3.0", None, true);
        assert_eq!(first["main_module"], "index.js");
        assert_eq!(
            first["bindings"][0],
            json!({"type": "durable_object_namespace", "name": "CHANNEL", "class_name": "Channel"})
        );
        assert_eq!(
            first["bindings"][1],
            json!({"type": "plain_text", "name": "COOR_VERSION", "text": "0.3.0"})
        );
        assert_eq!(first["bindings"].as_array().unwrap().len(), 2);
        assert_eq!(
            first["migrations"],
            json!({"new_tag": "v1", "new_sqlite_classes": ["Channel"]})
        );
        assert_eq!(first["keep_bindings"], json!(["secret_text"]));
        let second = metadata("0.3.1", Some("version-a"), false);
        assert_eq!(
            second["bindings"][2],
            json!({"type": "plain_text", "name": "COOR_PREVIOUS_VERSION_ID", "text": "version-a"})
        );
        assert!(second.get("migrations").is_none());
    }

    #[test]
    fn the_form_has_each_part_between_boundaries() {
        let modules = vec![
            Module {
                name: "index.js".into(),
                bytes: b"export default {};\n".to_vec(),
            },
            Module {
                name: "auth.js".into(),
                bytes: b"export const a = 1;".to_vec(),
            },
        ];
        let boundary = new_boundary(&modules).unwrap();
        assert_ne!(boundary, new_boundary(&modules).unwrap());
        let body = String::from_utf8(multipart(
            &json!({"main_module": "index.js"}),
            &modules,
            &boundary,
        ))
        .unwrap();
        let parts: Vec<&str> = body.split(&format!("--{boundary}")).collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0], "");
        assert_eq!(parts[1], "\r\nContent-Disposition: form-data; name=\"metadata\"\r\nContent-Type: application/json\r\n\r\n{\"main_module\":\"index.js\"}\r\n");
        assert_eq!(parts[2], "\r\nContent-Disposition: form-data; name=\"index.js\"; filename=\"index.js\"\r\nContent-Type: application/javascript+module\r\n\r\nexport default {};\n\r\n");
        assert!(parts[3].ends_with("\r\n\r\nexport const a = 1;\r\n"));
        assert_eq!(parts[4], "--\r\n");
    }
}
