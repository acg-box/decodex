//! Saved private review observations. Only read the record selected by the user.
use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, ParentElement as _, Signal, Styled as _, View,
};

use crate::{
	Client,
	work::{self},
};
use decodex_protocol::{
	AgentClient, ClientProfile, PrivateReviewDetailsResult, WireText, guardian::ReviewDetails,
};

#[derive(Clone, Eq, PartialEq)]
struct Record {
	thread: String,
	turn: String,
	item: String,
}
impl Record {
	fn of(details: &ReviewDetails) -> Self {
		Self {
			thread: details.reviewer_thread_id.clone(),
			turn: details.reviewer_turn_id.clone(),
			item: details.item_id.clone(),
		}
	}
}

#[derive(Default)]
struct Pages {
	total: Option<usize>,
	text: String,
}
impl Pages {
	fn append(&mut self, page: PrivateReviewDetailsResult) -> Result<bool, &'static str> {
		let PrivateReviewDetailsResult::Available { offset, total_bytes, text, next_offset } = page
		else {
			return Err("This review is unavailable or no longer retained.");
		};
		let end = offset.checked_add(text.len()).ok_or("Invalid record length.")?;

		if offset != self.text.len()
			|| text.is_empty()
			|| total_bytes > 65_536
			|| self.total.is_some_and(|n| n != total_bytes)
			|| end > total_bytes
			|| next_offset != (end < total_bytes).then_some(end)
		{
			return Err("The saved record changed or is incomplete. Refresh to try again.");
		}

		self.total = Some(total_bytes);

		self.text.push_str(&text);

		Ok(next_offset.is_none())
	}
}

pub(super) fn panel(client: Client, reviews: Signal<bool>) -> View {
	let chosen = prelude::signal(None::<Record>);
	let session = work::source(client);
	let record = prelude::computed(move || {
		let key = chosen.get()?;
		let snapshot = client.snapshot.get()?;

		snapshot.guardian.details.iter().find(|r| Record::of(r) == key).cloned()
	});
	let request = prelude::resource(
		move || Some((session.get()?.0, Record::of(&record.get()?))),
		|(profile, key), _| async move {
			crate::background(load(profile, key))
				.await
				.map_err(|_| "The review reader is unavailable.")?
		},
	);
	let back = move || {
		if chosen.get_untracked().is_some() { chosen.set(None) } else { reviews.set(false) }
	};

	prelude::view()
		.flex_1()
		.min_h(prelude::px(0.))
		.gap(prelude::px(8.))
		.child(
			work::actions()
				.child(prelude::dynamic(move || {
					work::action(
						if chosen.get().is_some() { "Back to reviews" } else { "Back to tasks" },
						back,
					)
				}))
				.child(work::heading("Guardian history")),
		)
		.child(work::rows(prelude::dynamic(move || {
			let Some(snapshot) = client.snapshot.get() else {
				return prelude::view().child(work::note("Connect to view review history."));
			};

			if chosen.get().is_some() {
				let Some(record) = record.get() else {
					return prelude::view()
						.child(work::note("This review is no longer in the saved history."));
				};
				let details = work::group().child(
					work::note(format!(
						"Reviewer thread: {}\nTurn: {}\nItem: {}\nParent: {}\nReview: {}",
						record.reviewer_thread_id,
						record.reviewer_turn_id,
						record.item_id,
						record.parent_thread_id.as_deref().unwrap_or("Unknown"),
						record.review_id.as_deref().unwrap_or("No confirmed action association")
					))
					.selectable(true),
				);

				if session.get().is_none() {
					return details.child(work::note("Connect to read the saved record."));
				}
				if request.loading() {
					return details.child(work::note("Reading saved record…"));
				}

				if let Some(error) = request.error() {
					return details.child(work::note(error)).child(
						work::actions().child(work::action("Refresh", move || request.refetch())),
					);
				}

				return request.with(|value| match value {
					Some(text) => details.child(work::body(text).selectable(true)).when(
						record.truncated,
						|v| {
							v.child(work::note(
								"This observation contains only part of the review.",
							))
						},
					),
					None => details.child(work::note("The saved record is unavailable.")),
				});
			}

			let guardian = &snapshot.guardian;
			let mut list = prelude::view()
				.gap(prelude::px(6.))
				.when(!guardian.observation_limit.is_empty(), |v| {
					v.child(work::note(&guardian.observation_limit))
				});

			for detail in &guardian.details {
				let key = Record::of(detail);
				let caption = format!(
					"Review {}\nTurn: {}",
					detail.review_id.as_deref().unwrap_or("(unassociated)"),
					key.turn
				);

				list = list.child(
					work::control(caption.clone(), move || chosen.set(Some(key.clone())))
						.child(work::body(caption)),
				);
			}

			list.when(guardian.details.is_empty(), |v| {
				v.child(work::note("No saved review details."))
			})
		})))
}

async fn load(profile: ClientProfile, key: Record) -> Result<String, &'static str> {
	let service = AgentClient::new(profile);
	let thread = WireText::new(key.thread).map_err(|_| "Invalid reviewer thread.")?;
	let turn = WireText::new(key.turn).map_err(|_| "Invalid reviewer turn.")?;
	let item = WireText::new(key.item).map_err(|_| "Invalid review item.")?;
	let mut pages = Pages::default();

	loop {
		let page = service
			.private_review_details(thread.clone(), turn.clone(), item.clone(), pages.text.len())
			.await
			.map_err(|_| "The saved record is unavailable.")?;

		if pages.append(page)? {
			return Ok(pages.text);
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::work::guardian::{Pages, PrivateReviewDetailsResult};

	fn page(
		offset: usize,
		total_bytes: usize,
		text: &str,
		next_offset: Option<usize>,
	) -> PrivateReviewDetailsResult {
		PrivateReviewDetailsResult::Available {
			offset,
			total_bytes,
			text: text.into(),
			next_offset,
		}
	}

	#[test]
	fn only_complete_contiguous_utf8_records_are_displayed() {
		let mut pages = Pages::default();

		assert!(pages.append(page(0, 6, "确认", Some(6))).is_err());
		assert_eq!(pages.append(page(0, 6, "确", Some(3))), Ok(false));
		assert!(pages.append(page(1, 6, "认", None)).is_err());
		assert!(pages.append(page(3, 7, "认", Some(6))).is_err());
		assert_eq!(pages.append(page(3, 6, "认", None)), Ok(true));
		assert_eq!(pages.text, "确认");
	}

	#[test]
	fn private_records_reject_incomplete_or_oversized_payloads() {
		for value in [
			page(0, 1, "", None),
			page(0, 2, "a", None),
			page(0, 65_537, "a", Some(1)),
			PrivateReviewDetailsResult::Unavailable,
		] {
			assert!(Pages::default().append(value).is_err());
		}
	}
}
