//! Account rows, the status item and notifications share one classification at the source.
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
