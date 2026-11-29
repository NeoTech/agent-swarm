//! Order of two coor versions for the rule "no older version over a newer one" of NeoTech/agent-swarm#23; version form MAJOR.MINOR.PATCH of Semantic Versioning 2.0.0 (semver.org).

/// The three numbers of a version. A pre-release or build part (after `-`
/// or `+`) is not read: two versions with the same numbers are equal here.
pub fn parse(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut number = || -> Option<u64> {
        let part = parts.next()?;
        let digits =
            !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit());
        if digits {
            part.parse().ok()
        } else {
            None
        }
    };
    let version = (number()?, number()?, number()?);
    parts.next().is_none().then_some(version)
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
        assert_eq!(parse("0.0.0"), Some((0, 0, 0)));
        assert_eq!(parse("1.20.3-rc.1+build"), Some((1, 20, 3)));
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
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(is_newer("0.10.0", "0.9.9"), Some(true));
        assert_eq!(is_newer("0.2.0", "0.2.0"), Some(false));
        assert_eq!(is_newer("0.1.9", "0.2.0"), Some(false));
        assert_eq!(is_newer("2.0.0", "10.0.0"), Some(false));
        assert_eq!(is_newer("new", "0.2.0"), None);
    }
}
