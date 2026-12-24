use super::*;
use crate::accounts::{
	self,
	cards::checks::inventory,
	service::{Controller, Details, Load},
};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{
	AccountProfileDto, AccountProfileEmailDto, AccountProfileErrorDto as Failure,
	AccountProfileResult as Profile, ClientProfile, DeferredCodexAccountSwitchDto, IdempotencyKey,
};
use nsh_core::{ApproxTextEngine, Core, MountBatch, MountItem, element::Root, prelude::*};

fn profile(row: &AccountDto) -> Box<AccountProfileDto> {
	Box::new(AccountProfileDto {
		account_id: row.account_id.clone(),
		account_revision: row.account_revision,
		observed_at_unix_micros: 100,
		email: AccountProfileEmailDto::Redacted,
		plan_type: None,
		display_name: None,
		username: None,
		lifetime_tokens: None,
		peak_daily_tokens: None,
		longest_task_seconds: None,
		current_streak_days: None,
		longest_streak_days: None,
		daily_usage: vec![],
	})
}

fn unavailable(error: Failure) -> Profile {
	Profile::Unavailable { error, email: AccountProfileEmailDto::Redacted, plan_type: None }
}

#[test]
fn account_operations_have_one_owner_and_keep_their_severity() {
	let (row, mut details) = inventory(0);
	let mut s = State {
		accounts: vec![row.clone()],
		message: Some(Feedback::new(Tone::Error, "Could not sign in.")),
		target: Some(row.account_id.clone()),
		..Default::default()
	};
	assert!(global_notice(&s).is_none());
	assert!(row_notice(&s, &row) == s.message);
	s.accounts.clear();
	assert!(global_notice(&s) == s.message);
	s.message = None;
	s.accounts.push(row.clone());
	s.pending = Some(DeferredCodexAccountSwitchDto {
		account_id: row.account_id.clone(),
		request_id: IdempotencyKey::new("wait").unwrap(),
		state: Switch::Waiting,
	});
	assert!(row_notice(&s, &row).unwrap().tone == Tone::Info);
	s.pending = None;
	for (error, expected) in [
		(Failure::ObservationPending, None),
		(Failure::AccountChanged, None),
		(Failure::Unauthorized, Some(Tone::Error)),
		(Failure::RefreshRejected, Some(Tone::Error)),
		(Failure::RefreshAmbiguous, Some(Tone::Error)),
		(Failure::AccessRejectedAfterRefresh, Some(Tone::Error)),
		(Failure::ProviderUnavailable, Some(Tone::Warning)),
		(Failure::CredentialBusy, Some(Tone::Warning)),
	] {
		details.profile = Some(unavailable(error));
		assert_eq!(details.activity_needs_login(), expected == Some(Tone::Error));
		assert_eq!(details.observing_activity(), expected.is_none());
		s.details.insert(row.account_id.clone(), details.clone());
		assert!(row_notice(&s, &row).map(|n| n.tone) == expected);
	}
}

fn controller() -> Controller {
	let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
	let root = DecodexRoot::from_home(home.path()).unwrap();
	DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();
	let controller = Controller::bind(ClientProfile::load(root.as_path(), None).unwrap());
	cleanup(move || drop(home));
	controller
}

fn button(batch: &MountBatch, label: &str) -> u32 {
	batch
		.items
		.iter()
		.find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some(label) =>
				Some(*id),
			_ => None,
		})
		.unwrap_or_else(|| panic!("missing {label}"))
}

fn has_text(batch: &MountBatch, expected: &str) -> bool {
	batch.items.iter().any(|i| matches!(i,MountItem::Text{text,..} if text.text==expected))
}

#[test]
fn a_profile_sign_in_keeps_local_controls_and_explains_the_error_on_demand() {
	#[component]
	fn Accounts() -> impl IntoElement {
		let c = controller();
		let (row, mut detail) = inventory(0);
		detail.profile = Some(unavailable(Failure::Unauthorized));
		c.state.update(|s| {
			s.load = Load::Ready;
			s.details.insert(row.account_id.clone(), detail);
			s.accounts.push(row);
		});
		accounts::rows(c, true)
	}
	let mut core = Core::new(ApproxTextEngine, size(px(288.), px(420.)));
	core.mount_root(&Root::of::<Accounts>());
	let first = core.commit().unwrap();
	button(&first, "Sign in again");
	button(&first, "Disable account in Decodex");
	button(&first, "Switch Codex to this account");
	let explanation = "Sign in again to update activity.";
	assert!(!has_text(&first, explanation));
	let trigger = button(&first, "Account status");
	assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));
	assert!(has_text(&core.commit().unwrap(), explanation));
}

#[test]
fn changing_or_resolving_a_menu_notice_closes_the_old_explanation() {
	#[component]
	fn Accounts() -> impl IntoElement {
		let c = controller();
		c.state.update(|s| {
			s.load = Load::Ready;
			s.message = Some(Feedback::new(Tone::Warning, "First warning."));
		});
		let change = |label: &'static str, message: Option<&'static str>| {
			view().role(AccessibilityRole::Button).label(label).on_press(move || {
				c.state
					.update(|s| s.message = message.map(|value| Feedback::new(Tone::Error, value)))
			})
		};
		view()
			.child(accounts::menu_toolbar(Some(c)))
			.child(change("Change", Some("New failure.")))
			.child(change("Resolve", None))
	}
	let mut core = Core::new(ApproxTextEngine, size(px(288.), px(420.)));
	core.mount_root(&Root::of::<Accounts>());
	let first = core.commit().unwrap();
	let trigger = button(&first, "Account status");
	let change = button(&first, "Change");
	let resolve = button(&first, "Resolve");
	let mut press = |id| {
		assert!(core.component_event(id, EventKind::Press, &EventPayload::None));
		core.commit().unwrap()
	};
	let opened = press(trigger);
	assert!(has_text(&opened, "First warning."));
	let next = press(change);
	let second = button(&next, "Account status");
	assert!(next.items.iter().any(|i|matches!(i,MountItem::ViewProps{id,props} if *id==second && props.accessibility.state.expanded==Some(false))));
	assert!(has_text(&press(second), "New failure."));
	let end = press(resolve);
	assert!(
		end.items
			.iter()
			.any(|i| matches!(i,MountItem::Delete{id}|MountItem::Remove{id} if *id==second))
	);
}

#[test]
fn failed_activity_uses_one_message_and_retains_only_real_metrics() {
	#[component]
	fn Activity() -> impl IntoElement {
		let (row, _) = inventory(0);
		let mut d =
			Details { profile: Some(unavailable(Failure::Unauthorized)), ..Default::default() };
		assert!(accounts::activity::details(Some(&d), false, false).is_none());
		d.profile = Some(Profile::Current(profile(&row)));
		assert!(accounts::activity::details(Some(&d), false, true).is_none());
		let mut cached = profile(&row);
		cached.lifetime_tokens = Some(48);
		d.profile =
			Some(Profile::Cached { profile: cached, refresh_error: Failure::ProviderUnavailable });
		let message = warning_for(&row, Some(&d)).unwrap();
		assert!(message.tone == Tone::Warning);
		view().child(inline(message)).child(accounts::activity::details(Some(&d), false, false))
	}
	let mut core = Core::new(ApproxTextEngine, size(px(420.), px(240.)));
	core.mount_root(&Root::of::<Activity>());
	let batch = core.commit().unwrap();
	assert!(has_text(&batch, "48"));
	assert!(has_text(&batch, "Could not refresh. Showing saved activity."));
}
