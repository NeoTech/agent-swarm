//! The fixture of the `coor install` tests: a temporary settings folder with a FAKE Cloudflare token, a small Worker build folder, the mock API, and the leak guard that reads the output of each run; rules from NeoTech/agent-swarm#4 and NeoTech/agent-swarm#19 (item 2).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use super::cloudflare::{Cloudflare, ACCOUNT_ID};
use super::run::{coor_command, finish, Run};

static COUNTER: AtomicUsize = AtomicUsize::new(0);
pub const WORKER: &str = "coor-broker";
pub const INDEX_JS: &str = "import { a } from \"./auth.js\";\nexport class Channel {}\nexport default { fetch() { return new Response(a); } };\n";
pub const AUTH_JS: &str = "export const a = \"mock\";\n";

/// A new FAKE token. It is random, so a test cannot pass because a text of
/// the source is equal to it. It is not a real credential of any service.
pub fn fake_token() -> String {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).unwrap();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "FAKE-cf-token-{}-{hex}",
        COUNTER.fetch_add(1, Ordering::SeqCst)
    )
}

pub fn temp_dir(kind: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "coor-install-{kind}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_mode(&dir, 0o700);
    dir
}

pub fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

#[cfg(unix)]
pub fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The first secret that a text holds, as a short description. The guard
/// of each run uses it, and a test proves that it finds a leak.
pub fn find_leak(texts: &[(&str, &str)], secrets: &[(&str, &str)]) -> Option<String> {
    for (stream, text) in texts {
        for (kind, secret) in secrets {
            assert!(
                secret.len() >= 16,
                "a secret of the guard is too short to search for"
            );
            if text.contains(secret) {
                return Some(format!("{stream} holds the {kind}"));
            }
        }
    }
    None
}

pub struct Fixture {
    pub cf: Cloudflare,
    pub home: PathBuf,
    pub bundle: PathBuf,
    /// The FAKE Cloudflare token of this fixture.
    pub token: String,
}

impl Fixture {
    /// A settings folder with one cloudflare.json entry (`test`), file mode 0600.
    pub fn new() -> Fixture {
        let token = fake_token();
        let fixture = Fixture {
            cf: Cloudflare::start(&token),
            home: temp_dir("home"),
            bundle: temp_dir("bundle"),
            token,
        };
        fixture.write_accounts(&[("test", ACCOUNT_ID)], 0o600);
        std::fs::write(fixture.bundle.join("index.js"), INDEX_JS).unwrap();
        std::fs::write(fixture.bundle.join("auth.js"), AUTH_JS).unwrap();
        fixture.write_bundle_version(coor::VERSION);
        fixture
    }

    /// Write cloudflare.json. Each entry gets the FAKE token of the fixture.
    pub fn write_accounts(&self, entries: &[(&str, &str)], mode: u32) {
        let list: Vec<serde_json::Value> = entries
            .iter()
            .map(|(name, id)| serde_json::json!({"name": name, "account_id": id, "api_token": self.token}))
            .collect();
        self.write_cloudflare_file(&serde_json::Value::Array(list).to_string(), mode);
    }

    pub fn write_cloudflare_file(&self, text: &str, mode: u32) {
        let path = self.home.join("cloudflare.json");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, text).unwrap();
        set_mode(&path, mode);
    }

    /// Write version.json of the Worker build folder, as the Worker build does.
    pub fn write_bundle_version(&self, version: &str) {
        let text = serde_json::json!({"version": version, "commit": "0000000"}).to_string();
        std::fs::write(self.bundle.join("version.json"), format!("{text}\n")).unwrap();
    }

    /// The admin secret that the CLI wrote, if the file exists.
    pub fn admin_secret(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.home.join("credentials-admin")).ok()?;
        Some(
            text.trim()
                .strip_prefix("admin_secret = \"")?
                .strip_suffix('"')?
                .to_string(),
        )
    }

    /// Run `coor install <args>` against the mock, with the fixture bundle.
    pub fn install(&self, args: &[&str]) -> Run {
        let bundle = self.bundle.to_string_lossy().into_owned();
        let mut words = vec!["install", "--bundle", &bundle];
        words.extend_from_slice(args);
        self.coor(&words, Some(&self.cf.api_url()))
    }

    /// Run coor. This is the only way to run the CLI in the install tests:
    /// it fails the test if stdout or stderr holds the FAKE token or the
    /// admin secret. The user folder is the temporary one, so no run can
    /// read the real settings folder.
    pub fn coor(&self, words: &[&str], api_url: Option<&str>) -> Run {
        let mut command = coor_command(&self.home, words);
        command
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("COOR_CF_API_URL");
        if let Some(url) = api_url {
            command.env("COOR_CF_API_URL", url);
        }
        let run = finish(command.spawn().unwrap());
        let admin = self.admin_secret();
        let mut secrets = vec![("FAKE Cloudflare token", self.token.as_str())];
        if let Some(admin) = &admin {
            secrets.push(("admin secret", admin.as_str()));
        }
        if let Some(leak) = find_leak(
            &[("stdout", &run.stdout), ("stderr", &run.stderr)],
            &secrets,
        ) {
            panic!(
                "LEAK: {leak} (coor {})",
                words.first().copied().unwrap_or("")
            );
        }
        run
    }
}

pub fn scripts() -> String {
    format!("/accounts/{ACCOUNT_ID}/workers/scripts")
}

pub fn update_lines() -> Vec<String> {
    let s = scripts();
    vec![
        format!("GET {s}"),
        format!("GET {s}/{WORKER}/deployments"),
        format!("GET {s}/{WORKER}/versions/<id>"),
        format!("GET /accounts/{ACCOUNT_ID}/workers/subdomain"),
        format!("PUT {s}/{WORKER}"),
        format!("PUT {s}/{WORKER}/secrets"),
        format!("POST {s}/{WORKER}/subdomain"),
    ]
}

/// The stderr lines that are not a `note:` line. A system without file
/// mode bits (Windows) gets one note for each run, so a test counts the
/// lines with this function and not with `stderr.lines()`.
pub fn error_lines(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| !line.starts_with("note: "))
        .collect()
}

/// Replace a version id in a path with `<id>`.
pub fn no_ids(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|line| match line.split_once("/versions/") {
            Some((head, _)) => format!("{head}/versions/<id>"),
            None => line.clone(),
        })
        .collect()
}

pub fn metadata_of(fx: &Fixture, upload: usize) -> Value {
    fx.cf.with_script(WORKER, |s| {
        serde_json::from_slice(
            &s.uploads[upload]
                .iter()
                .find(|p| p.name == "metadata")
                .unwrap()
                .body,
        )
        .unwrap()
    })
}
