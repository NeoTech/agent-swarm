//! The other side of the repository option tests (NeoTech/agent-swarm#251): a valid `<owner/repo>` value still passes `Channel::parse` at the option edge.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::words;
use crate::channel::Channel;

/// A valid repository still passes the option edge (no false refusal).
#[test]
fn a_valid_repo_value_passes_the_option_edge() {
    let parsed = crate::merge_audit::parse(&words(&["--repo", "o/gho_short"])).unwrap();
    assert_eq!(
        parsed.repo.as_ref().map(Channel::as_str),
        Some("o/gho_short")
    );
    let parsed = crate::bridge::parse(&words(&["github", "--repo", "Neo-Tech/a.b_c"])).unwrap();
    assert_eq!(
        parsed.repo.as_ref().map(Channel::as_str),
        Some("Neo-Tech/a.b_c")
    );
    let parsed =
        crate::args::parse_monitor(&words(&["--channel", "a/b", "--channel", "c/d"])).unwrap();
    assert_eq!(parsed.channels, words(&["a/b", "c/d"]));
    let parsed =
        crate::token_args::parse_token(&words(&["revoke", "--all", "--confirm", "a/b"])).unwrap();
    assert_eq!(parsed.confirm.as_deref(), Some("a/b"));
}
