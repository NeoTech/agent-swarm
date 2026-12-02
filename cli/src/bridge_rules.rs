//! The value rules of the GitHub bridge route (NeoTech/agent-swarm#202, docs/protocol.md section 24), the same as the broker: the login of `github:<login>` (worker/src/bridge_rules.ts) and the branch name (worker/src/lease_rules.ts `isBranch`). schema/bridge-values.json holds the cases that both sides test.

/// True for a login that the broker takes in `github:<login>`: 1 to 39
/// characters `a-z 0-9 -` that start with a letter or a digit. Legacy GitHub
/// logins such as `old-user-` and `a--b` are in this form.
pub fn is_bridge_login(login: &str) -> bool {
    (1..=39).contains(&login.len())
        && login
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !login.starts_with('-')
}

/// True for a branch name that the broker takes as a lease link: 1 to 200
/// characters `A-Z a-z 0-9 . _ / -` that start with a letter or a digit, with
/// no `..` and no `//`.
pub fn is_lease_branch(branch: &str) -> bool {
    (1..=200).contains(&branch.len())
        && branch
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && branch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
        && !branch.contains("..")
        && !branch.contains("//")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const SHARED: &str = include_str!("../../schema/bridge-values.json");

    fn cases(rule: &str, verdict: &str) -> Vec<String> {
        let all: Value = serde_json::from_str(SHARED).unwrap();
        all[rule][verdict]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| case.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn the_rules_agree_with_the_shared_cases_of_the_broker() {
        for (rule, check) in [
            ("login", is_bridge_login as fn(&str) -> bool),
            ("branch", is_lease_branch),
        ] {
            let (good, bad) = (cases(rule, "ok"), cases(rule, "bad"));
            assert!(!good.is_empty() && !bad.is_empty(), "{rule}");
            for case in good {
                assert!(check(&case), "{rule} {case:?} must be ok");
            }
            for case in bad {
                assert!(!check(&case), "{rule} {case:?} must be bad");
            }
        }
    }
}
