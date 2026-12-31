//! Recap-specific budget for the shared public-message excerpt renderer.
pub(super) use crate::agent_message_history::excerpts::{Exchange, render_budget};

use crate::agent_recap::prompt::HISTORY_MAX_BYTES;

pub(super) fn render(exchanges: &[Exchange]) -> String {
	render_budget(exchanges, HISTORY_MAX_BYTES)
}
