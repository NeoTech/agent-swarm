//! Lease keys, kinds and module paths of `coor lease`; the rules of docs/protocol.md (section 7), the same as worker/src/lease_rules.ts; percent-encoding per RFC 3986.

/// The most module paths on one lease.
pub const MAX_MODULES: usize = 32;
/// The most characters of a module path or of the path in a `file:` key.
pub const MAX_PATH_CHARS: usize = 256;
/// The largest issue or pull request number: 10 digits.
pub const MAX_NUMBER: u64 = 9_999_999_999;

/// The four forms of a lease key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFamily {
    Issue,
    Review,
    File,
    /// `coordinator:<base>`: its holder has the coordinator powers for one
    /// base branch (NeoTech/agent-swarm#192).
    Coordinator,
}

/// A validated lease key: `issue:<N>`, `review`, `file:<path>` or
/// `coordinator:<base>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseKey {
    text: String,
    family: KeyFamily,
}

/// True for a path relative to the repository root in its one normal form:
/// parts divided by `/`, no empty part, no `.` or `..` part, no `\`, no
/// control character.
pub fn is_repo_path(path: &str) -> bool {
    let count = path.chars().count();
    if count == 0 || count > MAX_PATH_CHARS {
        return false;
    }
    if path.chars().any(|c| c.is_control() || c == '\\') {
        return false;
    }
    path.split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// True for a base branch name in the form of the broker
/// (`isBranch` of worker/src/lease_rules.ts): 1 to 200 characters of
/// `A-Z a-z 0-9 . _ / -`, the first one a letter or digit, no `..` and no
/// `//`.
pub fn is_branch(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    name.len() <= 200
        && first.is_ascii_alphanumeric()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !name.contains("..")
        && !name.contains("//")
}

/// A whole number from 1 to `MAX_NUMBER` with no sign and no leading zero.
pub fn parse_number(text: &str) -> Option<u64> {
    if text.is_empty()
        || text.len() > 10
        || text.starts_with('0')
        || !text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    text.parse::<u64>()
        .ok()
        .filter(|n| (1..=MAX_NUMBER).contains(n))
}

impl LeaseKey {
    /// Read a key from the command line. A plain number is an issue:
    /// `1422` means `issue:1422`.
    pub fn parse(word: &str) -> Result<LeaseKey, String> {
        let bad = || {
            "the lease key must be an issue number, 'issue:<N>', 'review', 'file:<path>' or 'coordinator:<base>'"
                .to_string()
        };
        if word == "review" {
            return Ok(LeaseKey {
                text: word.into(),
                family: KeyFamily::Review,
            });
        }
        if let Some(path) = word.strip_prefix("file:") {
            if !is_repo_path(path) {
                return Err("the path of a 'file:' key must be relative to the repository root, with no '.' or '..' part".into());
            }
            return Ok(LeaseKey {
                text: word.into(),
                family: KeyFamily::File,
            });
        }
        if let Some(base) = word.strip_prefix("coordinator:") {
            if !is_branch(base) {
                return Err("the base of a 'coordinator:' key must be a branch name such as 'main', with no '..' or '//'".into());
            }
            return Ok(LeaseKey {
                text: word.into(),
                family: KeyFamily::Coordinator,
            });
        }
        let number = parse_number(word.strip_prefix("issue:").unwrap_or(word)).ok_or_else(bad)?;
        Ok(LeaseKey {
            text: format!("issue:{number}"),
            family: KeyFamily::Issue,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn family(&self) -> KeyFamily {
        self.family
    }

    /// The key as one URL path part: each byte that is not unreserved
    /// (RFC 3986, section 2.3) is percent-encoded, also `/` and `:`.
    pub fn path_part(&self) -> String {
        percent_encode(&self.text)
    }

    /// The kind of the lease: the one that the caller named, or the default
    /// of the key (`work`, `review`, `file`, `coordinator`). A kind that does not fit the
    /// key is refused.
    pub fn kind(&self, named: Option<&str>) -> Result<&'static str, String> {
        let allowed: &[&'static str] = match self.family {
            KeyFamily::Issue => &["work", "research", "review", "fixup"],
            KeyFamily::Review => &["review"],
            KeyFamily::File => &["file"],
            KeyFamily::Coordinator => &["coordinator"],
        };
        let default = match self.family {
            KeyFamily::Issue => "work",
            KeyFamily::Review => "review",
            KeyFamily::File => "file",
            KeyFamily::Coordinator => "coordinator",
        };
        match named {
            None => Ok(default),
            Some(name) => allowed
                .iter()
                .copied()
                .find(|kind| *kind == name)
                .ok_or_else(|| {
                    format!(
                        "the kind '{}' does not fit the key {}: use {}",
                        crate::error::one_line(name),
                        self.text,
                        allowed.join(" or ")
                    )
                }),
        }
    }
}

/// Read the values of `--modules`: paths divided by `,`. One `/` at the end
/// of a path is dropped. The result is sorted and has no repeat.
pub fn parse_modules(values: &[String]) -> Result<Vec<String>, String> {
    let mut modules: Vec<String> = Vec::new();
    for item in values.iter().flat_map(|value| value.split(',')) {
        let path = item.strip_suffix('/').unwrap_or(item);
        if !is_repo_path(path) {
            return Err(
                "a module must be a path relative to the repository root, with no '.' or '..' part"
                    .into(),
            );
        }
        modules.push(path.to_string());
    }
    modules.sort();
    modules.dedup();
    if modules.len() > MAX_MODULES {
        return Err(format!("a lease has at most {MAX_MODULES} modules"));
    }
    Ok(modules)
}

/// Percent-encode each byte that is not unreserved (RFC 3986, section 2.3).
/// The result is safe as one path part and as one query value.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_from_the_command_line() {
        assert_eq!(LeaseKey::parse("1422").unwrap().as_str(), "issue:1422");
        assert_eq!(
            LeaseKey::parse("issue:7").unwrap().family(),
            KeyFamily::Issue
        );
        assert_eq!(
            LeaseKey::parse("review").unwrap().family(),
            KeyFamily::Review
        );
        assert_eq!(
            LeaseKey::parse("file:.claude/PROCESS_VERSION")
                .unwrap()
                .family(),
            KeyFamily::File
        );
        for bad in [
            "",
            "0",
            "07",
            "issue:0",
            "issue:",
            "-1",
            "+1",
            "1.5",
            "12345678901",
            "pr:7",
            "Review",
            "issue:7 ",
            "file:",
            "file:/etc/passwd",
            "file:a/../b",
            "file:./a",
            "file:a//b",
            "file:a/",
            "file:a\\b",
            "file:a\nb",
        ] {
            assert!(LeaseKey::parse(bad).is_err(), "{bad:?}");
        }
        assert!(LeaseKey::parse(&format!("file:{}", "x".repeat(256))).is_ok());
        for good in [
            "coordinator:main",
            "coordinator:release/v0.29",
            "coordinator:a",
        ] {
            let key = LeaseKey::parse(good).unwrap();
            assert_eq!(key.family(), KeyFamily::Coordinator, "{good}");
            assert_eq!(key.as_str(), good);
            assert_eq!(key.kind(None), Ok("coordinator"));
        }
        for bad in [
            "coordinator:",
            "coordinator:../x",
            "coordinator:a//b",
            "coordinator:-x",
            "coordinator:a b",
            "coordinator:é",
            "Coordinator:main",
        ] {
            assert!(LeaseKey::parse(bad).is_err(), "{bad:?}");
        }
        assert!(LeaseKey::parse(&format!("coordinator:{}", "x".repeat(200))).is_ok());
        assert!(LeaseKey::parse(&format!("coordinator:{}", "x".repeat(201))).is_err());
        assert!(LeaseKey::parse(&format!("file:{}", "x".repeat(257))).is_err());
    }

    #[test]
    fn the_key_is_one_url_path_part() {
        assert_eq!(LeaseKey::parse("7").unwrap().path_part(), "issue%3A7");
        assert_eq!(LeaseKey::parse("review").unwrap().path_part(), "review");
        assert_eq!(
            LeaseKey::parse("file:docs/a b?.md").unwrap().path_part(),
            "file%3Adocs%2Fa%20b%3F.md"
        );
        assert_eq!(
            LeaseKey::parse("file:é").unwrap().path_part(),
            "file%3A%C3%A9"
        );
    }

    #[test]
    fn the_kind_fits_the_key() {
        let issue = LeaseKey::parse("7").unwrap();
        assert_eq!(issue.kind(None), Ok("work"));
        assert_eq!(issue.kind(Some("research")), Ok("research"));
        assert_eq!(issue.kind(Some("review")), Ok("review"));
        assert_eq!(issue.kind(Some("fixup")), Ok("fixup"));
        assert!(issue.kind(Some("file")).is_err());
        assert_eq!(LeaseKey::parse("review").unwrap().kind(None), Ok("review"));
        assert!(LeaseKey::parse("review")
            .unwrap()
            .kind(Some("work"))
            .is_err());
        assert_eq!(
            LeaseKey::parse("file:a").unwrap().kind(Some("file")),
            Ok("file")
        );
        let lead = LeaseKey::parse("coordinator:main").unwrap();
        assert_eq!(lead.kind(Some("coordinator")), Ok("coordinator"));
        assert!(lead.kind(Some("work")).is_err());
        assert!(issue.kind(Some("coordinator")).is_err());
        assert_eq!(lead.path_part(), "coordinator%3Amain");
    }

    #[test]
    fn modules_are_sorted_paths_with_no_repeat() {
        let list = |items: &[&str]| {
            parse_modules(&items.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            list(&["crates/post,docs/", "crates/post"]).unwrap(),
            vec!["crates/post", "docs"]
        );
        assert_eq!(list(&[]).unwrap(), Vec::<String>::new());
        for bad in ["", "a,,b", "/abs", "a/../b", "a//b", ".", "a\\b"] {
            assert!(list(&[bad]).is_err(), "{bad:?}");
        }
        let many: Vec<String> = (0..33).map(|i| format!("m{i}")).collect();
        assert!(parse_modules(&many).is_err());
        assert_eq!(parse_modules(&many[..32]).unwrap().len(), 32);
    }

    /// A small seeded generator, so that a failure can be repeated.
    fn next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    #[test]
    fn fuzz_the_key_parser_never_panics_and_an_accepted_key_is_normal() {
        let pieces = [
            "issue:",
            "file:",
            "review",
            "coordinator:",
            "main",
            "7",
            "0",
            "1422",
            "/",
            "..",
            ".",
            "a",
            "b.md",
            ":",
            " ",
            "\\",
            "\u{0}",
            "é",
            "%2F",
            "-",
        ];
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut accepted = 0;
        for _ in 0..20_000 {
            let count = next(&mut state) % 5;
            let word: String = (0..count)
                .map(|_| pieces[(next(&mut state) % pieces.len() as u64) as usize])
                .collect();
            let Ok(key) = LeaseKey::parse(&word) else {
                continue;
            };
            accepted += 1;
            // A second parse of the result gives the same key: one text for one key.
            assert_eq!(LeaseKey::parse(key.as_str()).as_ref(), Ok(&key), "{word:?}");
            assert!(
                key.path_part()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)),
                "{word:?}"
            );
            assert!(key.kind(None).is_ok());
        }
        assert!(
            accepted > 500,
            "the fuzz must also make good keys ({accepted})"
        );
    }
}
