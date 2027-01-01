use nsh_core::{
	ApproxTextEngine, Command, Core, MountItem,
	element::{JsEvent, Root},
	prelude::{self, EventKind, EventPayload, IntoElement},
};
use tempfile::TempDir;

use crate::accounts::{
	self, activity,
	cards::{
		AccountDto, Controller, Details, Duration, EntityId, EntityRevision, Instant, Receipt,
		ResetCardOutcome, Tone,
	},
	service::Load,
};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{
	AccountLifecycleReadinessDto, AccountObservedStateDto, AccountQuotaStateDto,
	AccountQuotaWindowDto, ClientProfile, IdempotencyKey, ResetCardDescriptorDto,
	ResetCardInventoryResult, ResetCardObservationDto, ResetCardOperationResult, WireText,
};

pub(in crate::accounts) fn inventory(count: usize) -> (AccountDto, Details) {
	let window = |duration_minutes| AccountQuotaWindowDto {
		duration_minutes,
		observed_at_unix_micros: Some(1),
		result: AccountQuotaStateDto::Current {
			used_percent: 31,
			resets_at_unix_micros: 2_000_000_000_000_000,
		},
	};
	let row = AccountDto {
		account_id: EntityId::new("north").unwrap(),
		alias: WireText::new("North").unwrap(),
		enabled: true,
		account_revision: EntityRevision(1),
		observed_state: AccountObservedStateDto::Available,
		lifecycle_readiness: AccountLifecycleReadinessDto::Ready,
		credential_binding: None,
		unsettled_operation: None,
		credits: None,
		five_hour_quota: window(300),
		seven_day_quota: window(10_080),
	};
	let cards = (0..count)
		.map(|i| ResetCardObservationDto {
			descriptor: ResetCardDescriptorDto::new(
				100 + i as i64,
				4_000_000_000 + i as i64 * 86_400,
			)
			.unwrap(),
		})
		.collect();
	let details = Details {
		receipt: Receipt::Idle,
		cards: Some(ResetCardInventoryResult::Available {
			account_id: row.account_id.clone(),
			account_revision: row.account_revision,
			details_complete: true,
			reported_available_count: Some(count as u64),
			cards,
			five_hour_quota: row.five_hour_quota,
			seven_day_quota: row.seven_day_quota,
		}),
		..Default::default()
	};

	(row, details)
}

#[test]
fn only_the_submitted_receipt_can_replay_the_layout_and_fill_once() {
	let (row, mut original) = inventory(3);
	let dates = original.dates(&row).unwrap();
	let key = IdempotencyKey::new("reset-one").unwrap();

	original.submit(&row, dates[1], key.clone());

	let at = Instant::now();
	let result = Receipt::Known(
		dates[1],
		ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset },
	);
	let (_, mut received) = inventory(3);

	received.receipt = result;

	received.reconcile(Some(&original), Some(&IdempotencyKey::new("older").unwrap()), at);

	assert!(received.submission.is_none());
	assert!(received.notice(false, at).is_none());

	received.reconcile(Some(&original), Some(&key), at);

	assert_eq!(received.dates(&row).unwrap(), dates);
	assert_eq!(received.submission.as_ref().unwrap().fill(300), Some((at, 69)));

	let (_, mut next) = inventory(3);

	next.receipt = result;

	next.reconcile(Some(&received), Some(&key), at + Duration::from_millis(1_100));

	assert!(next.submission == received.submission);

	let (_, mut expired) = inventory(3);

	expired.receipt = result;

	expired.reconcile(Some(&next), Some(&key), at + Duration::from_millis(1_200));

	assert_eq!(expired.dates(&row).unwrap(), [dates[0], dates[2]]);
	assert!(expired.submission.is_none());
	assert!(!expired.receipt.permits(dates[1]));
}

#[test]
fn old_refusals_do_not_reappear_and_the_inventory_controls_reuse() {
	let (row, mut old) = inventory(2);
	let dates = old.dates(&row).unwrap();
	let key = IdempotencyKey::new("try-card").unwrap();

	old.submit(&row, dates[1], key.clone());

	let at = Instant::now();
	let outcome = Receipt::Known(
		dates[1],
		ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NoCredit },
	);
	let (_, mut failure) = inventory(2);

	failure.receipt = outcome;

	failure.reconcile(Some(&old), Some(&key), at);

	assert!(failure.blocked(dates[1]));
	assert!(!failure.blocked(dates[0]));

	let message = failure.notice(false, at).unwrap();

	assert!(message.tone == Tone::Warning);
	assert!(message.text.contains("No card was used."));
	assert!(message.text.contains(
		&activity::local_date_time(dates[1].expires_at_unix_seconds().unwrap()).unwrap()
	));

	let mut stale = Details { receipt: outcome, ..Default::default() };

	stale.reconcile(Some(&failure), Some(&key), at + Duration::from_secs(5));

	assert!(stale.blocked(dates[1]));
	assert!(stale.submission.is_none());
	assert!(stale.card_phase(dates[0]).is_none());
	assert_eq!(
		stale.card_phase(dates[1]).unwrap().hint(),
		"Reset declined. This card was not used."
	);

	let (_, mut fresh) = inventory(2);

	fresh.receipt = outcome;

	fresh.reconcile(Some(&failure), Some(&key), at + Duration::from_secs(1));

	assert!(!fresh.blocked(dates[1]));
	assert!(fresh.card_phase(dates[1]).is_none());
	assert!(fresh.notice(false, at).is_none());
}

#[test]
fn a_complete_empty_inventory_is_distinct_from_missing_or_stale_dates() {
	let (mut row, empty) = inventory(0);

	assert!(empty.dates(&row).unwrap().is_empty());
	assert!(Details::default().dates(&row).is_none());

	row.account_revision = EntityRevision(2);

	assert!(empty.dates(&row).is_none());
}

#[test]
fn quotas_follow_the_latest_observation_for_the_same_account_revision() {
	let (mut row, mut details) = inventory(2);
	let mut recent = row.five_hour_quota;

	recent.observed_at_unix_micros = Some(20);

	if let AccountQuotaStateDto::Current { used_percent, .. } = &mut recent.result {
		*used_percent = 0;
	}

	let Some(ResetCardInventoryResult::Available { five_hour_quota, .. }) = details.cards.as_mut()
	else {
		unreachable!()
	};

	*five_hour_quota = recent;

	assert_eq!(activity::windows(&row, Some(&details)), [recent, row.seven_day_quota]);

	row.account_revision = EntityRevision(2);

	assert_eq!(activity::windows(&row, Some(&details))[0], row.five_hour_quota);

	row.account_revision = EntityRevision(1);
	row.five_hour_quota.observed_at_unix_micros = Some(30);

	assert_eq!(activity::windows(&row, Some(&details))[0], row.five_hour_quota);

	row.five_hour_quota.observed_at_unix_micros = Some(1);
	row.account_id = EntityId::new("other").unwrap();

	assert_eq!(activity::windows(&row, Some(&details))[0], row.five_hour_quota);
}

#[test]
fn the_compact_account_pages_only_when_the_loaded_dates_overflow() {
	#[nsh_core::prelude::component]
	fn Compact() -> impl IntoElement {
		let home = TempDir::new_in("/private/tmp").unwrap();
		let root = DecodexRoot::from_home(home.path()).unwrap();

		DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

		let controller = Controller::bind(ClientProfile::load(root.as_path(), None).unwrap());

		prelude::cleanup(move || drop(home));

		let (row, details) = inventory(4);

		controller.state.update(|s| {
			s.load = Load::Ready;

			s.details.insert(row.account_id.clone(), details);
			s.expanded.insert(row.account_id.clone());
			s.accounts.push(row);
		});

		accounts::rows(controller, true)
	}

	for (width, overflow) in [(288., true), (730., false)] {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(width), prelude::px(410.)));

		core.mount_root(&Root::of::<Compact>());

		let mut arrows = Vec::new();
		let mut labels = Vec::new();
		let mut selection = None;

		for _ in 0..12 {
			let mut events = Vec::new();

			core.take_events(&mut events);

			for e in events {
				match e {
					JsEvent::LayoutListener { host, id, listener, frame } =>
						core.component_layout(host, id, &listener, frame),
					JsEvent::Event(id, EventKind::Layout, payload) => {
						core.component_event(id, EventKind::Layout, &payload);
					},
					_ => {},
				}
			}

			let Some(batch) = core.commit() else { break };

			for item in batch.items {
				if let MountItem::ViewProps { id, props } = item
					&& let Some(title) = props.accessibility.label
				{
					if title.as_ref() == "Next reset card" {
						arrows.push(id);
					}
					if title.starts_with("Reset card for North") && selection.is_none() {
						selection = Some(id);
					}

					labels.push(title);
				}
			}
		}

		assert_eq!(arrows.is_empty(), !overflow, "{width} {labels:?}");

		let card = selection.expect("mounted date button");

		if let Some(&id) = arrows.last() {
			let mut prev = 0.;

			for _ in 0..3 {
				assert!(core.component_event(id, EventKind::Press, &EventPayload::None));

				let batch = core.commit().unwrap();
				let x = batch
					.items
					.iter()
					.find_map(|i| match i {
						MountItem::Command { command: Command::ScrollTo { x, .. }, .. } =>
							Some(x.0),
						_ => None,
					})
					.expect("each press scrolls to the next date");

				assert!(x > prev);

				prev = x;
			}
		} else {
			let id = card;

			assert!(core.component_event(id, EventKind::Press, &EventPayload::None));

			let batch = core.commit().unwrap();

			assert!(batch.items.iter().any(
				|i| matches!(i,MountItem::ViewProps { id: changed, props } if *changed == card && props.accessibility.label.as_deref().is_some_and(|s| s.starts_with("Confirm reset for North")))
			));
		}
	}
}
