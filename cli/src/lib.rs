//! coor CLI library: command-line parsing and channel names; design from NeoTech/agent-swarm#11 (Research 3/7, 4/7) and docs/protocol.md.

pub mod channel;
pub mod command;

/// The wire protocol version that this CLI speaks (docs/protocol.md).
pub const PROTOCOL_VERSION: u32 = 1;
