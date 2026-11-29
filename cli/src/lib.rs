//! coor CLI library: monitor, send, settings and the wire checks; design from NeoTech/agent-swarm#11 (Research 3/7, 4/7) and docs/protocol.md.

pub mod args;
pub mod channel;
pub mod claim;
pub mod claim_signs;
pub mod command;
pub mod credentials;
pub mod cursor;
pub mod endpoint;
pub mod error;
pub mod http;
pub mod issue_source;
pub mod lease;
pub mod lease_args;
pub mod lease_key;
pub mod message;
pub mod monitor;
pub mod next;
pub mod next_args;
pub mod pick;
pub mod pick_issue;
pub mod pick_rules;
pub mod send;
pub mod settings;
pub mod stream;

/// The wire protocol version that this CLI speaks (docs/protocol.md).
pub const PROTOCOL_VERSION: u32 = 1;
