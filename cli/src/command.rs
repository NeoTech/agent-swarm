//! Command-line parsing for the coor subcommands of NeoTech/agent-swarm#11 (Research 3/7); the options of monitor and send are in args.rs.

use std::fmt;

/// One parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `coor help`, `coor --help`, `coor -h` or no arguments.
    Help,
    /// `coor help --agent`: the command reference for an agent (NeoTech/agent-swarm#365).
    AgentHelp,
    /// `coor --version` or `coor version`.
    Version,
    /// A subcommand with its arguments. `main` runs each subcommand: monitor, send,
    /// lease, install, admin, skill, token, next, doctor, who and login.
    Sub { name: Subcommand, args: Vec<String> },
}

/// The subcommands of the design, and the issue that implements each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subcommand {
    Monitor,
    Send,
    Install,
    Admin,
    Lease,
    Token,
    Next,
    Skill,
    Doctor,
    Who,
    Whoami,
    Login,
    SelfUpdate,
    Join,
    Queue,
    Backup,
    Recovery,
    Console,
    Inbox,
    Profile,
    Bridge,
    Preflight,
    UpdateOrder,
    Status,
    Agent,
    Notes,
    Process,
    Churn,
    Digest,
    Metrics,
    Model,
    Job,
    Council,
    Runner,
    Wrap,
    Channel,
    Kinds,
    Repo,
}

impl Subcommand {
    /// Every subcommand, in the order of the help text.
    pub const ALL: [Subcommand; 38] = [
        Subcommand::Monitor,
        Subcommand::Send,
        Subcommand::Install,
        Subcommand::Admin,
        Subcommand::Lease,
        Subcommand::Token,
        Subcommand::Next,
        Subcommand::Skill,
        Subcommand::Doctor,
        Subcommand::Who,
        Subcommand::Whoami,
        Subcommand::Login,
        Subcommand::SelfUpdate,
        Subcommand::Join,
        Subcommand::Queue,
        Subcommand::Backup,
        Subcommand::Recovery,
        Subcommand::Console,
        Subcommand::Inbox,
        Subcommand::Profile,
        Subcommand::Bridge,
        Subcommand::Preflight,
        Subcommand::UpdateOrder,
        Subcommand::Status,
        Subcommand::Agent,
        Subcommand::Notes,
        Subcommand::Process,
        Subcommand::Churn,
        Subcommand::Digest,
        Subcommand::Metrics,
        Subcommand::Model,
        Subcommand::Job,
        Subcommand::Council,
        Subcommand::Runner,
        Subcommand::Wrap,
        Subcommand::Channel,
        Subcommand::Kinds,
        Subcommand::Repo,
    ];

    /// The word on the command line.
    pub fn word(self) -> &'static str {
        match self {
            Subcommand::Monitor => "monitor",
            Subcommand::Send => "send",
            Subcommand::Install => "install",
            Subcommand::Admin => "admin",
            Subcommand::Lease => "lease",
            Subcommand::Token => "token",
            Subcommand::Next => "next",
            Subcommand::Skill => "skill",
            Subcommand::Doctor => "doctor",
            Subcommand::Who => "who",
            Subcommand::Whoami => "whoami",
            Subcommand::Login => "login",
            Subcommand::SelfUpdate => "self-update",
            Subcommand::Join => "join",
            Subcommand::Queue => "queue",
            Subcommand::Backup => "backup",
            Subcommand::Recovery => "recovery",
            Subcommand::Console => "console",
            Subcommand::Inbox => "inbox",
            Subcommand::Profile => "profile",
            Subcommand::Bridge => "bridge",
            Subcommand::Preflight => "preflight",
            Subcommand::UpdateOrder => "update-order",
            Subcommand::Status => "status",
            Subcommand::Agent => "agent",
            Subcommand::Notes => "notes",
            Subcommand::Process => "process",
            Subcommand::Churn => "churn",
            Subcommand::Digest => "digest",
            Subcommand::Metrics => "metrics",
            Subcommand::Model => "model",
            Subcommand::Job => "job",
            Subcommand::Council => "council",
            Subcommand::Runner => "runner",
            Subcommand::Wrap => "wrap",
            Subcommand::Channel => "channel",
            Subcommand::Kinds => "kinds",
            Subcommand::Repo => "repo",
        }
    }

    /// The issue that implements the subcommand.
    pub fn issue(self) -> &'static str {
        match self {
            Subcommand::Profile => "NeoTech/agent-swarm#119",
            Subcommand::Bridge => "NeoTech/agent-swarm#202",
            Subcommand::Preflight => "NeoTech/agent-swarm#265",
            Subcommand::UpdateOrder => "NeoTech/agent-swarm#274",
            Subcommand::Status => "NeoTech/agent-swarm#268",
            Subcommand::Agent => "NeoTech/agent-swarm#328",
            Subcommand::Notes => "NeoTech/agent-swarm#338",
            Subcommand::Process => "NeoTech/agent-swarm#517",
            Subcommand::Churn => "NeoTech/agent-swarm#332",
            Subcommand::Digest => "NeoTech/agent-swarm#351",
            Subcommand::Metrics => "NeoTech/agent-swarm#364",
            Subcommand::Model => "NeoTech/agent-swarm#355",
            Subcommand::Job => "NeoTech/agent-swarm#399",
            Subcommand::Council => "NeoTech/agent-swarm#413",
            Subcommand::Runner => "NeoTech/agent-swarm#304",
            Subcommand::Wrap => "NeoTech/agent-swarm#446",
            Subcommand::Channel => "NeoTech/agent-swarm#480",
            Subcommand::Kinds => "NeoTech/agent-swarm#516",
            Subcommand::Repo => "NeoTech/agent-swarm#530",
            Subcommand::Whoami => "NeoTech/agent-swarm#424",
            Subcommand::Console | Subcommand::Inbox => "NeoTech/agent-swarm#101",
            Subcommand::Backup | Subcommand::Recovery => "NeoTech/agent-swarm#20",
            Subcommand::Monitor | Subcommand::Send => "NeoTech/agent-swarm#3",
            Subcommand::Install => "NeoTech/agent-swarm#4",
            Subcommand::Admin => "NeoTech/agent-swarm#40",
            Subcommand::Skill => "NeoTech/agent-swarm#5",
            Subcommand::Doctor => "NeoTech/agent-swarm#28",
            Subcommand::Who => "NeoTech/agent-swarm#63",
            Subcommand::Login => "NeoTech/agent-swarm#43",
            Subcommand::SelfUpdate => "NeoTech/agent-swarm#71",
            Subcommand::Join => "NeoTech/agent-swarm#75",
            Subcommand::Queue => "NeoTech/agent-swarm#82",
            Subcommand::Token => "NeoTech/agent-swarm#6",
            Subcommand::Lease => "NeoTech/agent-swarm#7",
            Subcommand::Next => "NeoTech/agent-swarm#9",
        }
    }

    /// One line of help.
    pub fn summary(self) -> &'static str {
        match self {
            Subcommand::Console => "open the human console (build feature: console)",
            Subcommand::Profile => "set contact and purpose for your agents",
            Subcommand::Bridge => "mirror GitHub-only claims and PRs into leases (bridge)",
            Subcommand::Preflight => "check this host before a session: READY or WAIT",
            Subcommand::UpdateOrder => "act on an UPDATE order at an idle point (on by default)",
            Subcommand::Status => "report the loop state and last result of this agent",
            Subcommand::Agent => "make and check the folder of a headless agent (init)",
            Subcommand::Notes => {
                "show the channel rules and agent id pattern (read at session start)"
            }
            Subcommand::Process => "show or set the process version; record the version you read",
            Subcommand::Churn => "list the Churning box or clear one item (admin or person)",
            Subcommand::Digest => "list the open PRs that wait for the maintainer (read-only)",
            Subcommand::Metrics => "poll the host snapshot of one agent (load, memory, usage)",
            Subcommand::Model => "check a local model endpoint; per-model, per-role counts",
            Subcommand::Job => "run one command with its own short-lived identity (job token)",
            Subcommand::Inbox => "print unread messages and acknowledge delivery",
            Subcommand::Council => "ask the fleet one question; settle it in 1 to 8 rounds",
            Subcommand::Runner => "add, remove and label the GitHub runners of the repository",
            Subcommand::Wrap => "run a tool in a terminal of coor; type new-message nudges into it",
            Subcommand::Channel => {
                "the channel server that coor wrap starts in claude (not by hand)"
            }
            Subcommand::Monitor => {
                "print one line for each channel message; replay from the cursor"
            }
            Subcommand::Send => "post one message to the channel",
            Subcommand::Kinds => "list the message kinds, events and verbs with their versions",
            Subcommand::Repo => "delete the finished branches of a fork; restore them (prune)",
            Subcommand::Backup => "export or restore a private channel snapshot",
            Subcommand::Recovery => "begin or end an outage marker (admin)",
            Subcommand::Install => "deploy the broker to your own Cloudflare account",
            Subcommand::Admin => "manage Cloudflare, the Worker and GitHub sign-in",
            Subcommand::Lease => "take, renew, release or list leases",
            Subcommand::Token => "issue, list or revoke agent tokens (admin)",
            Subcommand::Next => "take the lease of the next free issue by the Pick order",
            Subcommand::Skill => "install the agent skill file",
            Subcommand::Doctor => "check settings, broker protocol and token role",
            Subcommand::Who => "list the open streams of the channel",
            Subcommand::Whoami => "print the agent id, channel, role and folder of this session",
            Subcommand::Login => "get a channel credential through GitHub",
            Subcommand::SelfUpdate => "install a checked release of this CLI",
            Subcommand::Join => "connect to a repository broker and install the agent skill",
            Subcommand::Queue => "reserve review slots and take the next merge lease",
        }
    }

    fn from_word(word: &str) -> Option<Subcommand> {
        Subcommand::ALL.into_iter().find(|s| s.word() == word)
    }
}

/// A command line that the parser refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    /// The first word is not a known subcommand.
    UnknownCommand(String),
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UsageError::UnknownCommand(word) => {
                write!(f, "unknown command '{word}'; run 'coor help'")
            }
        }
    }
}

impl std::error::Error for UsageError {}

/// Parse the arguments after the program name.
pub fn parse<I, S>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut args = args.into_iter().map(Into::into);
    let first = match args.next() {
        None => return Ok(Command::Help),
        Some(word) => word,
    };
    match first.as_str() {
        "help" | "--help" | "-h" => match args.next().as_deref() {
            Some("--agent") => Ok(Command::AgentHelp),
            _ => Ok(Command::Help),
        },
        "version" | "--version" | "-V" => Ok(Command::Version),
        word => match Subcommand::from_word(word) {
            Some(name) => Ok(Command::Sub {
                name,
                args: args.collect(),
            }),
            None => Err(UsageError::UnknownCommand(word.to_string())),
        },
    }
}

/// The command reference for agents (NeoTech/agent-swarm#365). Provenance: it restates the `--help` texts and exit codes of the commands.
pub const AGENT_REFERENCE: &str = include_str!("../../docs/agent-reference.md");

/// The help text.
pub fn help_text() -> String {
    let mut text = String::from("coor - coordination broker client for coding agents\n\nUsage: coor <command> [args]\n\nCommands:\n");
    for sub in Subcommand::ALL {
        text.push_str(&format!("  {:<8} {}\n", sub.word(), sub.summary()));
    }
    text.push_str("  help     show this text ('help --agent': the reference for an agent)\n  version  show the version\n");
    text.push_str("\nRun 'coor monitor --help', 'coor send --help', 'coor lease --help', 'coor install --help', 'coor token --help', 'coor next --help' or 'coor agent init --help' for the options.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_help_give_help() {
        assert_eq!(parse(Vec::<String>::new()), Ok(Command::Help));
        assert_eq!(parse(["--help"]), Ok(Command::Help));
        assert_eq!(parse(["-h"]), Ok(Command::Help));
    }

    #[test]
    fn help_agent_gives_the_agent_reference() {
        assert_eq!(parse(["help", "--agent"]), Ok(Command::AgentHelp));
        assert_eq!(parse(["--help", "--agent"]), Ok(Command::AgentHelp));
        assert_eq!(parse(["help", "other"]), Ok(Command::Help));
    }

    /// Each subcommand has a section in the reference: a new command without
    /// one fails here.
    #[test]
    fn agent_reference_has_a_section_for_each_command() {
        for sub in Subcommand::ALL {
            let heading = format!("\n## coor {}\n", sub.word());
            assert!(
                AGENT_REFERENCE.contains(&heading),
                "docs/agent-reference.md has no section '{}'",
                heading.trim()
            );
        }
        for word in ["help", "version"] {
            assert!(AGENT_REFERENCE.contains(&format!("\n## coor {word}\n")));
        }
    }

    #[test]
    fn version() {
        assert_eq!(parse(["--version"]), Ok(Command::Version));
    }

    #[test]
    fn subcommands_keep_their_args() {
        assert_eq!(
            parse(["send", "--to", "all", "hello"]),
            Ok(Command::Sub {
                name: Subcommand::Send,
                args: vec!["--to".into(), "all".into(), "hello".into()],
            })
        );
        for sub in Subcommand::ALL {
            assert!(matches!(parse([sub.word()]), Ok(Command::Sub { name, .. }) if name == sub));
            assert!(help_text().contains(sub.word()));
        }
    }

    #[test]
    fn unknown_command_is_a_usage_error() {
        assert_eq!(
            parse(["frobnicate"]),
            Err(UsageError::UnknownCommand("frobnicate".into()))
        );
    }
}
