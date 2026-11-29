//! Order of two coor versions for the rule "no older version over a newer one" of NeoTech/agent-swarm#23; version form and precedence of Semantic Versioning 2.0.0 (semver.org, items 9 to 11): MAJOR.MINOR.PATCH, an optional pre-release part (the rolling version is `0.1.0-dev.<N>`) and build metadata that has no effect on the order.

/// One identifier of a pre-release part. A number is lower than a text
/// (semver.org, item 11.4.3), which is the order of the variants.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Ident {
    Number(u64),
    Text(String),
}

/// A parsed version. The derived order is the semver precedence: the three
/// numbers, then a release (`true`) after each pre-release of the same
/// numbers, then the pre-release identifiers from left to right.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    core: (u64, u64, u64),
    release: bool,
    pre: Vec<Ident>,
}

fn number(part: &str) -> Option<u64> {
    let digits = !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit());
    if digits {
        part.parse().ok()
    } else {
        None
    }
}

fn ident(part: &str) -> Option<Ident> {
    let ok = !part.is_empty()
        && part.len() <= 64
        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !ok {
        return None;
    }
    if part.bytes().all(|b| b.is_ascii_digit()) {
        return number(part).map(Ident::Number);
    }
    Some(Ident::Text(part.to_string()))
}

/// Parse a version text. The build metadata (after `+`) is checked and then
/// not used: two builds of the same commit count are equal here.
pub fn parse(text: &str) -> Option<Version> {
    let (rest, build) = match text.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (text, None),
    };
    if let Some(build) = build {
        build
            .split('.')
            .try_for_each(|part| ident(part).map(|_| ()))?;
    }
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    let mut parts = core.split('.');
    let core = (
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(parts.next()?)?,
    );
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre {
        Some(pre) => pre.split('.').map(ident).collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    Some(Version {
        core,
        release: pre.is_empty(),
        pre,
    })
}

/// True if `deployed` is a newer version than `ours`. `None` means that one
/// of the two is not a version.
pub fn is_newer(deployed: &str, ours: &str) -> Option<bool> {
    Some(parse(deployed)? > parse(ours)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_parsed_and_compared_as_numbers() {
        assert!(parse("0.0.0").is_some());
        assert_eq!(parse("1.20.3+build"), parse("1.20.3"));
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "v1.2.3",
            "1..3",
            "1.2.-3",
            " 1.2.3",
            "1.2.9999999999",
            "1.2.3-",
            "1.2.3-dev..4",
            "1.2.3-dev.4+",
            "1.2.3+a b",
            "1.2.3-dev_4",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(is_newer("0.10.0", "0.9.9"), Some(true));
        assert_eq!(is_newer("0.2.0", "0.2.0"), Some(false));
        assert_eq!(is_newer("0.1.9", "0.2.0"), Some(false));
        assert_eq!(is_newer("2.0.0", "10.0.0"), Some(false));
        assert_eq!(is_newer("new", "0.2.0"), None);
    }

    #[test]
    fn the_rolling_version_has_the_order_of_its_commit_count() {
        // A later commit count is newer. The commit text has no effect.
        assert_eq!(
            is_newer("0.1.0-dev.10+aaaaaaa", "0.1.0-dev.9+fffffff"),
            Some(true)
        );
        assert_eq!(
            is_newer("0.1.0-dev.9+fffffff", "0.1.0-dev.10+aaaaaaa"),
            Some(false)
        );
        assert_eq!(
            is_newer("0.1.0-dev.7+aaaaaaa", "0.1.0-dev.7+bbbbbbb"),
            Some(false)
        );
        // The release is newer than each rolling version of the same numbers.
        assert_eq!(is_newer("0.1.0", "0.1.0-dev.999+aaaaaaa"), Some(true));
        assert_eq!(is_newer("0.1.0-dev.999+aaaaaaa", "0.1.0"), Some(false));
        // The three numbers come first.
        assert_eq!(is_newer("0.2.0-dev.1+aaaaaaa", "0.1.0"), Some(true));
        assert_eq!(is_newer("0.0.0", "0.1.0-dev.1+aaaaaaa"), Some(false));
        // semver.org, item 11: a number is lower than a text, and a longer
        // list is newer than its start.
        assert_eq!(is_newer("1.0.0-alpha", "1.0.0-1"), Some(true));
        assert_eq!(is_newer("1.0.0-alpha.1", "1.0.0-alpha"), Some(true));
        assert_eq!(is_newer("1.0.0-rc.1", "1.0.0-beta.11"), Some(true));
        assert_eq!(is_newer("1.0.0-beta.11", "1.0.0-beta.2"), Some(true));
    }
}
