//! Account rows, the status item and notifications share one classification at the source.
use crate::service::WorkspaceIssue;
use decodex_protocol::AgentAccountQuotaRecovery;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tone {
	Error,
	Warning,
	Info,
	Success,
}

impl Tone {
	pub(crate) fn color(self) -> u32 {
		match self {
			Self::Error =>
				if crate::dark() {
					0xff938c
				} else {
					0xb62a31
				},
			Self::Warning =>
				if crate::dark() {
					0xffca73
				} else {
					0x985307
				},
			Self::Info => crate::settings::accent(),
			Self::Success => crate::settings::palette().status_success,
		}
	}
}

#[derive(Clone, PartialEq)]
pub(crate) struct Feedback {
	pub(crate) tone: Tone,
	pub(crate) text: String,
}

impl Feedback {
	pub(crate) fn new(tone: Tone, text: impl Into<String>) -> Self {
		Self { tone, text: text.into() }
	}
}

impl WorkspaceIssue {
	pub(crate) fn feedback(self) -> Feedback {
		match self {
			Self::Quota(AgentAccountQuotaRecovery::Unavailable) =>
				Feedback::new(Tone::Warning, "Could not verify usage limits."),
			Self::Quota(AgentAccountQuotaRecovery::Exhausted) =>
				Feedback::new(Tone::Error, "The account reached its usage limit."),
			Self::Unavailable => Feedback::new(
				Tone::Warning,
				"The workspace is unavailable. Check your connection and Accounts.",
			),
			Self::CapacityExceeded => Feedback::new(
				Tone::Warning,
				"The workspace exceeds the service limit. A complete list is unavailable.",
			),
		}
	}
}
