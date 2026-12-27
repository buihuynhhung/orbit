//! The computer-control loop and its multi-model control adapters.
pub mod anthropic;
pub mod control;
pub mod ollama;
pub mod openai;
pub mod run;
pub mod vision;

#[cfg(test)]
mod conformance;

pub use control::{build, next_step, BoundControl, Capabilities, ControlModel, StepRequest};
pub use run::{
    run_agent, run_agent_with_control, AgentDeps, AgentResult, AgentStatus, PauseControl,
    PauseReceiver, View,
};
