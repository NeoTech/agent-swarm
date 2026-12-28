//! coor CLI library: monitor, send, settings and the wire checks; design from NeoTech/agent-swarm#11 (Research 3/7, 4/7) and docs/protocol.md.

pub mod access;
pub mod agent;
pub mod agent_pattern;
pub mod alias;
pub mod args;
pub mod audit;
pub mod backup;
pub mod bisect;
mod bisect_github;
pub mod bisect_report;
pub mod bridge;
pub mod bridge_plan;
pub mod bridge_rules;
pub mod channel;
pub mod churn;
pub mod claim;
pub mod claim_signs;
pub mod client_kind;
pub mod command;
#[cfg(feature = "console")]
pub mod console;
pub mod console_access;
pub mod council;
pub mod council_state;
pub mod credentials;
pub mod cursor;
pub mod digest;
pub mod digest_args;
mod digest_args_lease;
mod digest_cache;
pub mod digest_eval;
mod digest_fence;
pub mod digest_github;
mod digest_graph;
pub mod digest_help;
pub mod digest_help_audit;
pub mod digest_help_broker;
mod digest_help_caller;
pub mod digest_help_claims;
pub mod digest_help_eval;
pub mod digest_help_filter;
mod digest_help_fix;
pub mod digest_help_order;
mod digest_help_outside;
mod digest_help_recheck;
mod digest_help_refuse;
pub mod digest_help_render;
mod digest_help_vendor;
mod digest_help_writer;
mod digest_issue_labels;
mod digest_limit;
mod digest_live;
pub mod digest_mine;
pub mod digest_mine_github;
pub mod digest_mine_state;
pub mod digest_render;
pub mod digest_review;
pub mod digest_riders;
pub mod digest_riders_eval;
pub mod digest_riders_github;
pub mod digest_riders_labels;
mod digest_riders_red;
pub mod digest_riders_text;
pub mod digest_rules;
mod digest_session;
#[cfg(test)]
#[path = "digest_session_fake_tests.rs"]
mod digest_session_fake;
mod digest_session_head;
mod digest_session_prs;
pub mod digest_text;
pub mod doctor;
mod doctor_github;
pub mod endpoint;
pub mod error;
pub mod features;
pub mod host;
pub mod host_free;
pub mod host_label;
pub mod host_poll;
pub mod http;
pub mod inbox;
pub mod install;
pub mod issue_source;
mod issued;
pub mod job;
pub mod job_stall;
pub mod job_table;
pub mod join;
pub mod jq;
pub mod kinds;
pub mod lease;
pub mod lease_args;
pub mod lease_key;
mod lease_release;
pub mod login;
mod login_config;
mod login_device;
mod login_options;
mod login_renew;
mod login_scope;
pub mod merge_audit;
mod merge_audit_run;
pub mod message;
pub mod model;
pub mod model_check;
mod model_check_http;
#[cfg(test)]
mod model_check_tests;
#[cfg(test)]
mod model_key_tests;
pub mod monitor;
pub mod next;
pub mod next_args;
pub mod notes;
pub mod outbox;
pub mod pick;
pub mod pick_issue;
pub mod pick_rules;
pub mod pin;
pub mod preflight;
pub mod preflight_checks;
pub mod preflight_first_run;
#[cfg(test)]
mod preflight_first_run_tests;
pub mod preflight_given;
pub mod preflight_note;
#[cfg(test)]
mod preflight_note_tests;
pub mod preflight_pace;
#[cfg(test)]
mod preflight_pace_tests;
mod preflight_report;
#[cfg(test)]
mod preflight_tests;
pub mod preflight_tool;
#[cfg(test)]
mod preflight_tool_tests;
pub mod preflight_usage;
pub mod preflight_usage_codex;
#[cfg(test)]
mod preflight_usage_codex_tests;
pub mod preflight_usage_file;
#[cfg(test)]
mod preflight_usage_file_tests;
pub mod preflight_usage_grok;
#[cfg(test)]
mod preflight_usage_grok_tests;
#[cfg(test)]
mod preflight_usage_real_tests;
#[cfg(test)]
mod preflight_usage_tests;
pub mod preflight_used_lines;
#[cfg(test)]
mod preflight_used_lines_tests;
pub mod process;
pub mod profile;
pub mod prompt_ui;
pub mod queue;
mod queue_after;
mod queue_build;
mod queue_build_text;
mod queue_parse;
mod queue_train;
mod queue_train_land;
pub mod recovery;
pub mod release;
pub mod release_latest;
pub mod release_target;
#[cfg(test)]
mod repo_option_tests;
pub mod repo_prune;
pub mod repo_prune_args;
pub mod repo_prune_github;
pub mod repo_prune_log;
pub mod repo_prune_plan;
pub mod runner;
pub mod secret_forms;
mod secret_permissions;
pub mod send;
pub mod session_folders;
pub mod session_guard;
pub mod settings;
pub mod shown;
pub mod skill;
pub mod skill_guard;
pub mod status;
pub mod stream;
#[cfg(test)]
mod test_accept;
pub mod token;
pub mod token_args;
pub mod tool_session;
pub mod update_order;
pub mod url_check;
pub mod usage_windows;
#[cfg(test)]
mod usage_windows_tests;
pub mod version_mark;
pub mod watch;
pub mod who;
pub mod whoami;
#[cfg(feature = "wrap")]
pub mod wrap;

/// The wire protocol version that this CLI speaks (docs/protocol.md).
pub const PROTOCOL_VERSION: u32 = 1;

/// The rolling version of this build (NeoTech/agent-swarm#23): the manifest
/// version for a tagged commit, or `<manifest version>-dev.<N>+<commit>`.
/// build.rs writes it. The Worker build has the same rule
/// (worker/scripts/version.mjs).
pub const VERSION: &str = env!("COOR_VERSION");
/// The first 7 characters of the commit id of this build, or `unknown`.
pub const COMMIT: &str = env!("COOR_COMMIT");
