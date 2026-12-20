//! The built-in baseline of the deny policy (NeoTech/agent-swarm#522, item 3): the commands that a wrapped agent cannot run unless `allow` of `[wrap.deny]` names the entry; the command forms are from the manuals of git and of the GitHub CLI.

/// One named entry. The name is what `allow` takes.
pub struct Entry {
    pub name: &'static str,
    /// Command prefixes: each tool matches them word by word from the start.
    pub prefixes: &'static [&'static str],
    /// Wildcard forms for a word that is not at the start (Claude Code only).
    pub wildcards: &'static [&'static str],
}

pub const BASELINE: &[Entry] = &[
    Entry {
        name: "force-push",
        prefixes: &[
            "git push --force",
            "git push -f",
            "git push --force-with-lease",
            "git push --mirror",
            "git push origin --force",
            "git push origin -f",
            "git push origin --force-with-lease",
        ],
        wildcards: &[
            "git push * --force*",
            "git push --force*",
            "git push * -f",
            "git push * -f *",
            "git push * +*",
            "git * push --force*",
            "git * push * --force*",
        ],
    },
    Entry {
        name: "push-default-branch",
        prefixes: &[
            "git push origin main",
            "git push origin master",
            "git push origin HEAD:main",
            "git push origin HEAD:master",
            "git push origin HEAD:refs/heads/main",
            "git push origin HEAD:refs/heads/master",
            "git push -u origin main",
            "git push -u origin master",
            "git push --set-upstream origin main",
            "git push --set-upstream origin master",
        ],
        wildcards: &[
            "git push * main",
            "git push * master",
            "git push *:main",
            "git push *:master",
            "git push *:refs/heads/main",
            "git push *:refs/heads/master",
        ],
    },
    Entry {
        name: "push-upstream",
        prefixes: &[
            "git push upstream",
            "git push -u upstream",
            "git push --set-upstream upstream",
        ],
        wildcards: &["git push * upstream", "git push * upstream *"],
    },
    Entry {
        name: "pr-merge",
        prefixes: &["gh pr merge"],
        wildcards: &[],
    },
    Entry {
        name: "pr-close",
        prefixes: &["gh pr close"],
        wildcards: &[],
    },
    Entry {
        name: "issue-close",
        prefixes: &["gh issue close"],
        wildcards: &[],
    },
    Entry {
        name: "repo-delete",
        prefixes: &["gh repo delete"],
        wildcards: &[],
    },
    Entry {
        name: "reset-hard",
        prefixes: &["git reset --hard"],
        wildcards: &["git reset * --hard*", "git * reset --hard*"],
    },
    Entry {
        name: "sudo",
        prefixes: &["sudo"],
        wildcards: &[],
    },
    Entry {
        name: "su",
        prefixes: &["su"],
        wildcards: &[],
    },
    Entry {
        name: "doas",
        prefixes: &["doas"],
        wildcards: &[],
    },
    Entry {
        name: "curl",
        prefixes: &["curl"],
        wildcards: &[],
    },
    Entry {
        name: "wget",
        prefixes: &["wget"],
        wildcards: &[],
    },
    // Remote shell and file transfer (a comment of #522): each is its own entry, so that
    // `allow` can give back one of them.
    Entry {
        name: "ssh",
        prefixes: &["ssh"],
        wildcards: &[],
    },
    Entry {
        name: "scp",
        prefixes: &["scp"],
        wildcards: &[],
    },
    Entry {
        name: "sftp",
        prefixes: &["sftp"],
        wildcards: &[],
    },
    Entry {
        name: "rsync",
        prefixes: &["rsync"],
        wildcards: &[],
    },
    Entry {
        name: "ftp",
        prefixes: &["ftp"],
        wildcards: &[],
    },
    Entry {
        name: "lftp",
        prefixes: &["lftp"],
        wildcards: &[],
    },
    Entry {
        name: "telnet",
        prefixes: &["telnet"],
        wildcards: &[],
    },
    Entry {
        name: "nc",
        prefixes: &["nc"],
        wildcards: &[],
    },
    Entry {
        name: "ncat",
        prefixes: &["ncat"],
        wildcards: &[],
    },
    Entry {
        name: "socat",
        prefixes: &["socat"],
        wildcards: &[],
    },
];

/// The entry with this name.
pub fn entry(name: &str) -> Option<&'static Entry> {
    BASELINE.iter().find(|entry| entry.name == name)
}

/// Each name that `allow` takes.
pub fn names() -> Vec<&'static str> {
    BASELINE.iter().map(|entry| entry.name).collect()
}
