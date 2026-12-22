//! How a run is routed to an account.

mod handover;
mod launch;
pub(crate) mod measured;
mod plan;
mod request;
mod selection;
#[cfg(all(test, unix))]
mod tests;

pub(crate) use launch::AttemptOutcome;
pub(crate) use request::RunRequest;
