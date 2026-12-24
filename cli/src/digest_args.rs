//! Command-line options of `coor digest` (NeoTech/agent-swarm#351, #421, #529, #535): digest rules, `--mine` watch mode, `--riders` and `--help-wanted` discovery/lease mode.

use crate::args::{no_value, settings_option, unknown, Word, Words};
use crate::channel::Channel;
use crate::digest::is_login;
use crate::digest_help_eval::{Capacity, HelpKind};
use crate::error::CoorError;
use crate::settings::Overrides;

/// The default repository: the first customer.
pub const DEFAULT_REPO: &str = "NeoTech/Camcraft";

pub const USAGE: &str = "\
Usage: coor digest [--repo <owner/repo>] [--rules <file>] [--post <issue>]
       coor digest --mine [--author <login>] [--repo <owner/repo>] [--home <folder>]
       coor digest --riders [--author <login> | --all-authors]
                   [--repo <owner/repo>] [--rules <file>]
       coor digest --help-wanted [--kind <review|audit|takeover>] [--idle-min <h>]
                   [--idle-max <h>] [--agent <id>] [--account <login>]
                   [--skip <PR[,PR]>] [--capacity <level>] [--vendor <name>]
                   [--repo <owner/repo>] [--rules <file>]
                   [--json [--jq <expression>] | --take [settings]]
       coor digest --help-wanted --started <PR> [--repo <owner/repo>] [settings]
       coor digest --help-wanted --refuse <PR> --reason <text>
                   [--repo <owner/repo>] [settings]

List each open PR that waits for the maintainer's word, REVIEWED PRs first,
then by priority and age. For each PR: the reasons that it waits, the full
head, the counted reviews at that head, the merge and CI state, his word for
the head when it is not a merge decision, a REVIEWED mark, and the
Maintainer: line, prefilled with the PR and the head. REVIEWED means: the
counted reviews at the head, no open change request or finding, MERGEABLE,
no block label, no failed or pending check. It does not read the author's
quick gate, the label events or the review level rows, and it is not a
merge check. The command changes no label and approves nothing.

  --repo <owner/repo>  the GitHub repository (default: NeoTech/Camcraft)
  --rules <file>       the wait rules (default: .coor/digest.toml of the
                       repository, else the built-in Camcraft profile)
  --post <issue>       also write the digest as one comment on this issue;
                       a repeat run edits the same comment

--mine lists what changed on the open PRs of one author since the last run
(the first run: the last 24 hours), one line for each change, newest first:
reviews, comments, labels, commits, a conflict with the base branch, the
checks that completed, merged and closed PRs. It writes nothing on GitHub.
The time of the run is stored in the settings folder (digest-mine.json).

  --mine               the PRs of the login of the GitHub CLI
  --author <login>     the PRs of this login (implies --mine)
  --home <folder>      the settings folder of the agent (default: COOR_HOME,
                       then ~/.coor)

--riders lists each open PR of one author (default: the login of the GitHub
CLI) with the first merge loop condition (1 to 5) that fails on its exact
head, or `RIDER <PR> <full head>` when none fails. It also reads the \"do
not ride\" list and the stacked rule. A fact that cannot be read is a failed
condition. The last line has a set key of the riders for `coor send --nonce
<key>`; the broker keeps a key for 14 days. It is not the merge check, and
it writes nothing on GitHub or the broker.

  --riders             the riders among the PRs of the author
  --all-authors        with --riders: the open PRs of each author in one run

The data comes from the GitHub CLI (`gh`, or the program in COOR_GH) with its
own login. What did not change comes from a cache on this computer (at most 60
seconds old, COOR_CACHE_DIR or the cache folder of the user); --take reads the
chosen PR at GitHub first. stderr has the number of GitHub requests. A rate
limit stops the command with one line that says when it resets.

--help-wanted lists open, non-draft PRs of other agents that need help, by
priority and age: an audit of a counted review, a first counted review, or a
takeover when conflicting or carrying a rework label and idle between N and
M hours (default N: rules takeover_idle_min_hours or 1h). With an agent id, a
PR of a different agent of your account is listed. A PR that you wrote on (a
writer record on the PR, or your Agent: line in a commit message) is not
listed for a review or an audit.

  --help-wanted      list PRs of other agents needing review, audit or takeover
  --kind <kinds>     filter by review, audit or takeover (comma-separated)
  --idle-min <h>     minimum idle hours N for takeover candidates
  --idle-max <h>     maximum idle hours M for takeover candidates
  --agent <id>       caller agent id (skip own PRs and own reviews to audit)
  --account <login>  caller GitHub login (skip own unlabelled PRs/reviews)
  --skip <PRs>       leave out these PRs (comma-separated), for example the PRs
                     that you refused
  --capacity <level> what your host can take: none, review-only (no local
                     build: only the kind review), one-build or full
  --vendor <name>    your vendor (claude, codex, gemini, ...): with the rules
                     key other_vendor_reviews, list and take only a review
                     that counts; --take without it takes no review then
  --json             print JSON candidates instead of text
  --jq <expression>  filter --json output (implies --json; refused with --take)
  --take             take `file:pr/<N>` on the top free candidate (exit 5: none);
                     on a broker with `take-start` the take ends in 10 minutes
                     unless --started confirms it (#589)
  --started <PR>     confirm the start of the own take of PR <PR>; exit 4: the
                     take ended, so do not start
  --refuse <PR>      release your `file:pr/<PR>` lease with the reason; the
                     broker puts the reason in its release line (exit 4: you
                     hold no such lease)
  --reason <text>    why you refuse the PR, one line of at most 200 characters
";

/// The parsed options of `coor digest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestArgs {
    pub repo: String,
    pub repo_explicit: bool,
    pub rules: Option<String>,
    pub post: Option<u64>,
    /// `--mine` or `--author` (#421): the changes on the PRs of one author.
    pub mine: bool,
    /// `--author <login>`; `None` with `--mine` means the login of `gh`.
    pub author: Option<String>,
    /// `--home <folder>`: the settings folder that stores the last run.
    pub home: Option<String>,
    /// `--riders` (#535): the PRs of one author that can ride a train.
    pub riders: bool,
    /// `--all-authors` (#590): `--riders` for the PRs of each author.
    pub all_authors: bool,
    /// `--help-wanted` (#529): PRs of other agents needing review, audit or takeover.
    pub help_wanted: bool,
    pub take: bool,
    /// `--started <PR>` (#589): confirm the start of the own `file:pr/<PR>` take.
    pub started: Option<u64>,
    /// `--refuse <PR>` with its `--reason <text>` (#590).
    pub refuse: Option<u64>,
    pub reason: Option<String>,
    pub skip: Vec<u64>,
    pub capacity: Option<Capacity>,
    /// `--vendor <name>` (#622): the vendor of the caller.
    pub vendor: Option<&'static str>,
    pub kinds: Vec<HelpKind>,
    pub idle_min_hours: Option<u32>,
    pub idle_max_hours: Option<u32>,
    pub agent: Option<String>,
    pub account: Option<String>,
    pub json: bool,
    pub jq: Option<String>,
    pub overrides: Overrides,
    pub help: bool,
}

fn parse_hours(name: &str, value: &str) -> Result<u32, CoorError> {
    value
        .parse::<u32>()
        .ok()
        .filter(|h| *h <= 87_600)
        .ok_or_else(|| CoorError::Usage(format!("--{name} needs hours from 0 to 87600")))
}

fn parse_pr(name: &str, value: &str) -> Result<u64, CoorError> {
    let value = value.trim();
    crate::lease_key::parse_number(value.strip_prefix('#').unwrap_or(value))
        .ok_or_else(|| CoorError::Usage(format!("--{name} needs a PR number")))
}

/// Parse the words after `coor digest`.
pub fn parse(args: &[String]) -> Result<DigestArgs, CoorError> {
    let mut parsed = DigestArgs {
        repo: DEFAULT_REPO.into(),
        repo_explicit: false,
        rules: None,
        post: None,
        mine: false,
        author: None,
        home: None,
        riders: false,
        all_authors: false,
        help_wanted: false,
        take: false,
        started: None,
        refuse: None,
        reason: None,
        skip: Vec::new(),
        capacity: None,
        vendor: None,
        kinds: Vec::new(),
        idle_min_hours: None,
        idle_max_hours: None,
        agent: None,
        account: None,
        json: false,
        jq: None,
        overrides: Overrides::default(),
        help: false,
    };
    let mut seen: Vec<String> = Vec::new();
    let mut words = Words::new(args);
    while let Some(word) = words.next() {
        let (name, inline) = match word {
            Word::Plain(_) => return Err(CoorError::Usage("digest takes no word".into())),
            Word::Option(name, inline) => (name, inline),
        };
        if seen.contains(&name) {
            return Err(CoorError::Usage(format!("repeated option --{name}")));
        }
        seen.push(name.clone());
        match name.as_str() {
            "help" => {
                no_value(&name, &inline)?;
                parsed.help = true;
            }
            "repo" => {
                parsed.repo = Channel::option(&name, &words.value(&name, inline)?)?
                    .as_str()
                    .to_string();
                parsed.repo_explicit = true;
            }
            "rules" => parsed.rules = Some(words.value(&name, inline)?),
            "post" => {
                let value = words.value(&name, inline)?;
                let issue = value.trim_start_matches('#').parse::<u64>().ok();
                parsed.post = Some(
                    issue
                        .filter(|n| *n > 0)
                        .ok_or_else(|| CoorError::Usage("--post needs an issue number".into()))?,
                );
            }
            "mine" => {
                no_value(&name, &inline)?;
                parsed.mine = true;
            }
            "author" => {
                let login = words.value(&name, inline)?;
                if !is_login(&login) {
                    return Err(CoorError::Usage("--author needs a GitHub login".into()));
                }
                parsed.author = Some(login);
            }
            "riders" => {
                no_value(&name, &inline)?;
                parsed.riders = true;
            }
            "home" => {
                let value = words.value(&name, inline)?;
                parsed.overrides.home = Some(value.clone());
                parsed.home = Some(value);
            }
            "help-wanted" => {
                no_value(&name, &inline)?;
                parsed.help_wanted = true;
            }
            "take" => {
                no_value(&name, &inline)?;
                parsed.take = true;
            }
            "started" => parsed.started = Some(parse_pr(&name, &words.value(&name, inline)?)?),
            "all-authors" => {
                no_value(&name, &inline)?;
                parsed.all_authors = true;
            }
            "refuse" => parsed.refuse = Some(parse_pr(&name, &words.value(&name, inline)?)?),
            "reason" => {
                parsed.reason = Some(crate::args::reason(words.value(&name, inline)?)?);
            }
            "skip" => {
                let value = words.value(&name, inline)?;
                let prs = value.split(',').map(|part| parse_pr(&name, part));
                parsed.skip = prs.collect::<Result<_, _>>()?;
            }
            "capacity" => parsed.capacity = Some(Capacity::parse(&words.value(&name, inline)?)?),
            "vendor" => {
                let value = words.value(&name, inline)?;
                parsed.vendor = Some(crate::digest_help_vendor::parse_vendor(&value)?);
            }
            "kind" => parsed.kinds = HelpKind::parse_list(&words.value(&name, inline)?)?,
            "idle-min" => {
                parsed.idle_min_hours = Some(parse_hours(&name, &words.value(&name, inline)?)?)
            }
            "idle-max" => {
                parsed.idle_max_hours = Some(parse_hours(&name, &words.value(&name, inline)?)?)
            }
            "agent" => {
                let id = words.value(&name, inline)?;
                if !crate::message::is_agent_id(&id) {
                    return Err(CoorError::Usage("--agent needs an agent id".into()));
                }
                parsed.agent = Some(id);
            }
            "account" => {
                let login = words.value(&name, inline)?;
                if !is_login(&login) {
                    return Err(CoorError::Usage("--account needs a GitHub login".into()));
                }
                parsed.account = Some(login);
            }
            "json" => {
                no_value(&name, &inline)?;
                parsed.json = true;
            }
            "jq" => {
                crate::jq::option(&mut parsed.jq, &mut words, inline)?;
                parsed.json = true;
            }
            _ => {
                if !settings_option(&mut parsed.overrides, &mut words, &name, inline)? {
                    return Err(unknown("digest", &name));
                }
            }
        }
    }
    if parsed.riders {
        let other_mode = parsed.mine || parsed.help_wanted;
        if other_mode || parsed.post.is_some() || parsed.home.is_some() {
            return Err(CoorError::Usage(
                "--riders takes no --mine, no --help-wanted, no --post and no --home".into(),
            ));
        }
    } else {
        // `--author` without `--riders` implies `--mine`.
        parsed.mine |= parsed.author.is_some();
    }
    if parsed.all_authors && (!parsed.riders || parsed.author.is_some()) {
        return Err(CoorError::Usage(
            "--all-authors needs --riders and takes no --author".into(),
        ));
    }
    crate::digest_args_lease::validate_refuse(&parsed, &seen)?;
    crate::digest_args_lease::validate_started(&parsed, &seen)?;
    validate_args(&parsed)?;
    Ok(parsed)
}

fn validate_args(parsed: &DigestArgs) -> Result<(), CoorError> {
    if parsed.mine && parsed.help_wanted {
        return Err(CoorError::Usage(
            "--mine and --help-wanted cannot be used together".into(),
        ));
    }
    if parsed.mine && (parsed.rules.is_some() || parsed.post.is_some()) {
        return Err(CoorError::Usage(
            "--mine and --author take no --rules and no --post".into(),
        ));
    }
    if parsed.help_wanted && parsed.post.is_some() {
        return Err(CoorError::Usage("--help-wanted takes no --post".into()));
    }
    let hw_only = parsed.take
        || parsed.started.is_some()
        || parsed.refuse.is_some()
        || parsed.capacity.is_some()
        || parsed.vendor.is_some()
        || !parsed.skip.is_empty()
        || !parsed.kinds.is_empty()
        || parsed.idle_min_hours.is_some()
        || parsed.idle_max_hours.is_some()
        || parsed.agent.is_some()
        || parsed.account.is_some()
        || parsed.json
        || parsed.jq.is_some()
        || parsed.overrides.worker_url.is_some()
        || parsed.overrides.channel.is_some()
        || parsed.overrides.agent_id.is_some();
    if hw_only && !parsed.help_wanted {
        return Err(CoorError::Usage(
            "this option requires --help-wanted; run 'coor digest --help'".into(),
        ));
    }
    let one_lease = parsed.take || parsed.refuse.is_some() || parsed.started.is_some();
    if parsed.home.is_some() && !parsed.mine && !one_lease {
        return Err(CoorError::Usage(
            "--home needs --mine, --author, or --help-wanted with --take, --refuse or --started"
                .into(),
        ));
    }
    if parsed.take && parsed.jq.is_some() {
        return Err(CoorError::Usage(
            "--take takes a lease and refuses --jq".into(),
        ));
    }
    if let (Some(min), Some(max)) = (parsed.idle_min_hours, parsed.idle_max_hours) {
        if min > max {
            return Err(CoorError::Usage(format!(
                "--idle-min ({min}) cannot be greater than --idle-max ({max})"
            )));
        }
    }
    Ok(())
}
