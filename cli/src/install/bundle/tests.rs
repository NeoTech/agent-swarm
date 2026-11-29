//! Tests of the Worker upload body of `coor install` (cli/src/install/bundle.rs): the module list, the refused folders, the metadata part and the multipart form of RFC 7578.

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
    // The name is good for each file system (Windows refuses `"` in a
    // file name), and it is not a permitted module name.
    std::fs::write(dir.join("a b.js"), "x").unwrap();
    let err = read(&dir).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("not permitted"), "{err}");
    for bad in [
        "a\"b.js",
        "a/b.js",
        "a\\b.js",
        ".hidden.js",
        "a.mjs",
        "a\r\nb.js",
    ] {
        assert!(!is_module_name(bad), "{bad}");
    }
}

#[test]
fn a_subfolder_with_module_files_is_refused() {
    let dir = temp_dir("subfolder");
    std::fs::write(dir.join("index.js"), "i").unwrap();
    // A subfolder with no module file has no effect.
    std::fs::create_dir_all(dir.join("maps").join("deep")).unwrap();
    std::fs::write(dir.join("maps").join("deep").join("index.js.map"), "{}").unwrap();
    assert_eq!(read(&dir).unwrap().len(), 1);
    std::fs::create_dir_all(dir.join("lib").join("deep")).unwrap();
    std::fs::write(dir.join("lib").join("deep").join("util.js"), "u").unwrap();
    let err = read(&dir).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(
        err.to_string().contains("subfolder with module files"),
        "{err}"
    );
}

fn record<'a>(version: &'a str, previous: Option<&'a str>, first: bool) -> Record<'a> {
    Record {
        version,
        deployed_at: "2026-11-29T12:34:56Z",
        previous_version_id: previous,
        admin_secret_new: false,
        with_migration: first,
    }
}

#[test]
fn the_metadata_has_the_binding_the_version_and_the_migration() {
    let first = metadata(&record("0.3.0", None, true));
    assert_eq!(first["main_module"], "index.js");
    assert_eq!(
        first["bindings"][0],
        json!({"type": "durable_object_namespace", "name": "CHANNEL", "class_name": "Channel"})
    );
    assert_eq!(
        first["bindings"][1],
        json!({"type": "plain_text", "name": "COOR_VERSION", "text": "0.3.0"})
    );
    assert_eq!(
        first["bindings"][2],
        json!({"type": "plain_text", "name": "COOR_DEPLOYED_AT", "text": "2026-11-29T12:34:56Z"})
    );
    assert_eq!(first["bindings"].as_array().unwrap().len(), 3);
    assert_eq!(
        first["migrations"],
        json!({"new_tag": "v1", "new_sqlite_classes": ["Channel"]})
    );
    assert_eq!(first["keep_bindings"], json!(["secret_text"]));
    let second = metadata(&record("0.3.1", Some("version-a"), false));
    assert_eq!(
        second["bindings"][3],
        json!({"type": "plain_text", "name": "COOR_PREVIOUS_VERSION_ID", "text": "version-a"})
    );
    assert_eq!(second["bindings"].as_array().unwrap().len(), 4);
    assert!(second.get("migrations").is_none());
    let replaced = metadata(&Record {
        admin_secret_new: true,
        ..record("0.3.1", Some("version-a"), false)
    });
    assert_eq!(
        replaced["bindings"][4],
        json!({"type": "plain_text", "name": "COOR_ADMIN_SECRET_NEW", "text": "1"})
    );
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
