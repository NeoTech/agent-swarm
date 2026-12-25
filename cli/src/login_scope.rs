//! The scopes of the GitHub token of a sign-in (NeoTech/agent-swarm#649): the `X-OAuth-Scopes` header of the GitHub REST API (GitHub docs, "Scopes for OAuth apps").

use crate::credentials::Token;
use crate::error::CoorError;

/// The scopes that the scope `repo` includes.
const IN_REPO: [&str; 6] = [
    "repo",
    "repo:status",
    "repo_deployment",
    "public_repo",
    "repo:invite",
    "security_events",
];

/// Read the scopes of `access` from GitHub at `api`. A token with a scope that
/// coor did not ask for is refused: it does not go to the broker. A token of a
/// GitHub App (`ghu_`) has no scopes, and its answer can have no header.
pub(crate) fn check(
    agent: &ureq::Agent,
    api: &str,
    access: &Token,
    private_repo: bool,
    client_id: &str,
) -> Result<(), CoorError> {
    let unknown = |why: &str| {
        CoorError::Transport(format!("cannot read the scopes of the GitHub token: {why}"))
    };
    let url = crate::url_check::checked_url(format!("{api}/user"))?;
    let authorization = access.authorization();
    let answer = agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", &authorization)
        .call()
        .map_err(|_| unknown("no answer from GitHub"))?;
    if answer.status() != 200 {
        return Err(unknown(&format!("HTTP {}", answer.status().as_u16())));
    }
    let headers: Vec<_> = answer.headers().get_all("X-OAuth-Scopes").iter().collect();
    if headers.is_empty() && !authorization.starts_with("Bearer ghu_") {
        return Err(unknown("the answer does not name them"));
    }
    for header in headers {
        let text = header
            .to_str()
            .map_err(|_| unknown("the answer is not valid"))?;
        let more = text
            .split(',')
            .map(str::trim)
            .any(|scope| !scope.is_empty() && !(private_repo && IN_REPO.contains(&scope)));
        if more {
            let shown: String = text.chars().take(60).collect();
            let way = if private_repo {
                ""
            } else {
                "for a private repository use coor login --private-repo; "
            };
            return Err(CoorError::Config(format!(
                "the GitHub token has more scopes than coor asked for ({shown}), so coor did not send it to the broker; {way}or remove the grant of the app {client_id} in your GitHub settings (Applications) and sign in again"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "login_scope_tests.rs"]
mod tests;
