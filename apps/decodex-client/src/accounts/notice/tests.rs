use nsh_core::{
	ApproxTextEngine, Core, MountBatch, MountItem,
	element::Root,
	platform::Appearance,
	prelude::{
		self, AccessibilityRole, Accessible as _, EventKind, EventPayload, Interactive as _,
		IntoElement, ParentElement as _, component,
	},
};
use tempfile::TempDir;

use crate::{
	accounts::{
		self, activity,
		cards::checks,
		notice::{self, AccountDto, Feedback, State, Tone},
		service::{Controller, Details, Load},
	},
	settings,
};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{
	AccountProfileDto, AccountProfileEmailDto, AccountProfileErrorDto, AccountProfileResult,
	AccountQuotaErrorDto, AccountQuotaStateDto, ClientFailure, ClientProfile,
	DeferredCodexAccountSwitchDto, DeferredCodexAccountSwitchState, EntityRevision, IdempotencyKey,
};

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

fn unavailable(error: AccountProfileErrorDto) -> AccountProfileResult {
	AccountProfileResult::Unavailable {
		error,
		email: AccountProfileEmailDto::Redacted,
		plan_type: None,
	}
}

#[test]
fn account_operations_have_one_owner_and_keep_their_severity() {
	let (row, mut details) = checks::inventory(0);
	let mut s = State {
		accounts: vec![row.clone()],
		message: Some(Feedback::new(Tone::Error, "Could not sign in.")),
		target: Some(row.account_id.clone()),
		..Default::default()
	};

	assert!(notice::global_notice(&s).is_none());
	assert!(notice::row_notice(&s, &row) == s.message);

	s.accounts.clear();

	assert!(notice::global_notice(&s) == s.message);

	s.message = None;

	s.accounts.push(row.clone());

	s.pending = Some(DeferredCodexAccountSwitchDto {
		account_id: row.account_id.clone(),
		request_id: IdempotencyKey::new("wait").unwrap(),
		state: DeferredCodexAccountSwitchState::Waiting,
	});

	assert!(notice::row_notice(&s, &row).unwrap().tone == Tone::Info);

	s.pending = None;

	for (error, expected) in [
		(AccountProfileErrorDto::ObservationPending, None),
		(AccountProfileErrorDto::AccountChanged, None),
		(AccountProfileErrorDto::Unauthorized, Some(Tone::Error)),
		(AccountProfileErrorDto::RefreshRejected, Some(Tone::Error)),
		(AccountProfileErrorDto::RefreshAmbiguous, Some(Tone::Error)),
		(AccountProfileErrorDto::AccessRejectedAfterRefresh, Some(Tone::Error)),
		(AccountProfileErrorDto::ProviderUnavailable, Some(Tone::Warning)),
		(AccountProfileErrorDto::CredentialBusy, Some(Tone::Warning)),
	] {
		details.profile = Some(unavailable(error));

		assert_eq!(details.activity_needs_login(), expected == Some(Tone::Error));
		assert_eq!(details.observing_activity(), expected.is_none());

		s.details.insert(row.account_id.clone(), details.clone());

		assert!(notice::row_notice(&s, &row).map(|n| n.tone) == expected);
	}
}

fn controller() -> Controller {
	let home = TempDir::new_in("/private/tmp").unwrap();
	let root = DecodexRoot::from_home(home.path()).unwrap();

	DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

	let controller = Controller::bind(ClientProfile::load(root.as_path(), None).unwrap());

	prelude::cleanup(move || drop(home));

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
fn account_actions_use_the_same_mounted_text_color_as_other_settings_actions() {
	#[component]
	fn AccountActions() -> impl IntoElement {
		prelude::view()
			.child(accounts::login_controls(controller(), &State::default()))
			.child(settings::primary_action("Primary", "Primary", || {}))
			.child(settings::choice_button("Secondary", "Secondary", false, || {}))
	}

	for appearance in [Appearance::Light, Appearance::Dark] {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(540.), prelude::px(180.)));

		core.set_appearance(appearance);
		core.mount_root(&Root::of::<AccountActions>());

		let batch = core.commit().unwrap();
		let ink = |label: &str| {
			batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { text, .. } if text.text == label =>
						Some(text.spans[0].style.color),
					_ => None,
				})
				.unwrap_or_else(|| panic!("missing {label}"))
		};

		assert_eq!(ink("Add account"), ink("Primary"));
		assert_eq!(ink("Device code"), ink("Secondary"));
	}
}

#[test]
fn only_retryable_activity_errors_offer_the_shared_refresh() {
	let (row, mut details) = checks::inventory(0);
	let mut state = State { load: Load::Ready, accounts: vec![row.clone()], ..Default::default() };

	for (error, available) in [
		(AccountProfileErrorDto::ProviderUnavailable, true),
		(AccountProfileErrorDto::ProtocolUnavailable, true),
		(AccountProfileErrorDto::CredentialBusy, true),
		(AccountProfileErrorDto::Unauthorized, false),
		(AccountProfileErrorDto::ObservationPending, false),
		(AccountProfileErrorDto::AccountChanged, false),
		(AccountProfileErrorDto::AccountUnavailable, false),
	] {
		details.profile = Some(unavailable(error));

		state.details.insert(row.account_id.clone(), details.clone());

		assert_eq!(notice::activity_retry_available(&state), available, "{error:?}");
	}

	details.cards = None;
	details.profile = Some(AccountProfileResult::Current(profile(&row)));

	state.details.insert(row.account_id.clone(), details.clone());

	state.accounts[0].five_hour_quota.result =
		AccountQuotaStateDto::Error { error: AccountQuotaErrorDto::ProviderUnavailable };

	assert_eq!(
		notice::row_notice(&state, &state.accounts[0]).unwrap().text,
		"Could not update usage limits."
	);
	assert!(!notice::activity_retry_available(&state));

	details.profile = Some(AccountProfileResult::Cached {
		profile: profile(&row),
		refresh_error: AccountProfileErrorDto::ProviderUnavailable,
	});

	state.details.insert(row.account_id.clone(), details);

	assert!(notice::activity_retry_available(&state));

	state.accounts[0].enabled = false;

	assert!(!notice::activity_retry_available(&state));
	assert!(notice::row_notice(&state, &state.accounts[0]).is_none());

	state.accounts[0].enabled = true;
	state.accounts[0].account_revision = EntityRevision(2);

	assert!(!notice::activity_retry_available(&state));
}

#[test]
fn a_failed_read_keeps_same_revision_metrics_but_never_overrides_the_daemon() {
	let (mut row, mut saved) = checks::inventory(0);

	saved.profile = Some(AccountProfileResult::Current(profile(&row)));

	let mut next = Details::default();

	next.read_activity(&row, Err(ClientFailure::ProtocolTimeout), Some(&saved));

	assert_eq!(next.profile, saved.profile);
	assert!(next.can_retry_activity(&row));
	assert_eq!(
		accounts::warning_for(&row, Some(&next)).unwrap().text,
		"Could not refresh. Showing saved activity."
	);

	next.read_activity(&row, Ok(unavailable(AccountProfileErrorDto::Unauthorized)), Some(&saved));

	assert!(next.activity_needs_login());
	assert!(!next.can_retry_activity(&row));

	row.account_revision = EntityRevision(2);

	next.read_activity(&row, Err(ClientFailure::ProtocolDisconnected), Some(&saved));

	assert!(next.profile.is_none());
}

#[test]
fn activity_retry_is_shared_and_leaves_the_saved_account_usable() {
	#[component]
	fn Accounts() -> impl IntoElement {
		let c = controller();
		let (row, mut detail) = checks::inventory(0);
		let mut saved = profile(&row);

		saved.lifetime_tokens = Some(48);
		detail.profile = Some(AccountProfileResult::Cached {
			profile: saved,
			refresh_error: AccountProfileErrorDto::ProviderUnavailable,
		});
		c.state.update(|s| {
			s.load = Load::Ready;

			s.details.insert(row.account_id.clone(), detail);
			s.accounts.push(row);
		});

		let state = c.state.get_untracked();

		prelude::view()
			.child(accounts::toolbar(c, &state))
			.child(accounts::menu_toolbar(Some(c)))
			.child(prelude::view().label("Check").on_press(move || {
				assert!(c.refreshing_activity.get_untracked());
				assert!(c.state.get_untracked() == state);
			}))
	}

	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(620.), prelude::px(320.)));

	core.mount_root(&Root::of::<Accounts>());

	let first = core.commit().unwrap();
	let retry = button(&first, "Refresh activity for all accounts");

	assert!(core.component_event(retry, EventKind::Press, &EventPayload::None));

	let pending = core.commit().unwrap();

	button(&pending, "Refreshing activity for all accounts");

	assert!(core.component_event(button(&first, "Check"), EventKind::Press, &EventPayload::None));
}

#[test]
fn a_profile_sign_in_keeps_local_controls_and_explains_the_error_on_demand() {
	#[component]
	fn Accounts() -> impl IntoElement {
		let c = controller();
		let (row, mut detail) = checks::inventory(0);

		detail.profile = Some(unavailable(AccountProfileErrorDto::Unauthorized));
		c.state.update(|s| {
			s.load = Load::Ready;

			s.details.insert(row.account_id.clone(), detail);
			s.accounts.push(row);
		});

		accounts::rows(c, true)
	}

	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(288.), prelude::px(420.)));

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
			prelude::view().role(AccessibilityRole::Button).label(label).on_press(move || {
				c.state
					.update(|s| s.message = message.map(|value| Feedback::new(Tone::Error, value)))
			})
		};

		prelude::view()
			.child(accounts::menu_toolbar(Some(c)))
			.child(change("Change", Some("New failure.")))
			.child(change("Resolve", None))
	}

	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(288.), prelude::px(420.)));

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
		let (row, _) = checks::inventory(0);
		let mut d = Details {
			profile: Some(unavailable(AccountProfileErrorDto::Unauthorized)),
			..Default::default()
		};

		assert!(activity::details(Some(&d), false, false).is_none());

		d.profile = Some(AccountProfileResult::Current(profile(&row)));

		assert!(activity::details(Some(&d), false, true).is_none());

		let mut cached = profile(&row);

		cached.lifetime_tokens = Some(48);
		d.profile = Some(AccountProfileResult::Cached {
			profile: cached,
			refresh_error: AccountProfileErrorDto::ProviderUnavailable,
		});

		let message = accounts::warning_for(&row, Some(&d)).unwrap();

		assert!(message.tone == Tone::Warning);

		prelude::view().child(notice::inline(message)).child(activity::details(
			Some(&d),
			false,
			false,
		))
	}

	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(420.), prelude::px(240.)));

	core.mount_root(&Root::of::<Activity>());

	let batch = core.commit().unwrap();

	assert!(has_text(&batch, "48"));
	assert!(has_text(&batch, "Could not refresh. Showing saved activity."));
}
