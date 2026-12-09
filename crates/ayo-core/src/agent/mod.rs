//! Computer agent: structured tools, path/command policy, confirmation gate, audit log, runner.
//!
//! Security model (enforced in code, never by prompting):
//! * the model can only *request* typed tool calls; arguments are validated and paths are
//!   canonicalised against an allow-list before anything runs;
//! * destructive operations need an explicit decision from the user via `ConfirmationGate`;
//! * external content (files, tool output) is always passed back to the model as data.
pub mod audit;
pub mod gate;
pub mod path_policy;
pub mod runner;
pub mod tools;

pub use audit::AuditLog;
pub use gate::{ChannelGate, ConfirmationGate, ConfirmationRequest, DenyAllGate};
pub use path_policy::PathPolicy;
pub use runner::{AgentEvent, AgentOutcome, AgentRunner};
pub use tools::{Action, AppPolicy, CommandPolicy, ConfirmLevel, Prepared, Risk, ToolExecutor};
