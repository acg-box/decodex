//! Device selection is local to this Mac. Account voice changes require a
//! fresh review token and readback for the exact conversation.
use std::time::{Duration, Instant};

use nsh_base::{SelectEntry, SelectItem, SelectValue};
use nsh_core::{
	element,
	platform::Lifecycle,
	prelude::{
		self, AccessibilityRole, Accessible as _, ComponentBuilder as _, Interactive as _,
		IntoElement, IntoReactive, Owner, ParentElement as _, SharedString, Signal, Styled as _,
		Text, View,
	},
};

use crate::{
	Client, composer,
	composer::voice::{
		native_microphone_test::{LevelCapture, MicrophoneTestUpdate},
		platform,
	},
	settings,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, AgentVoiceOptions, AgentVoiceSettingsResult,
	ClientFailure, EntityId, HistoryText, IdempotencyKey, WireText,
};

const INPUT: &str = "DecodexMicrophoneInput";

#[derive(Clone)]
pub(super) struct Overrides {
	target: Account,
	fields: [String; 3],
}

#[derive(Clone, Copy)]
struct Test {
	owner: Owner,
	session: Signal<Option<String>>,
	level: Signal<Option<u8>>,
	notice: Signal<Option<String>>,
}
impl Test {
	fn stop(self) {
		self.session.set(None);
		self.level.set(None);
		self.notice.set(None);
	}

	fn toggle(self, client: Client) {
		if self.session.get().is_some() {
			self.stop();

			return;
		}
		if client.composer.voice.target.get().is_some() {
			self.notice.set(Some("The microphone is in use.".into()));

			return;
		}

		let session = crate::request_id();

		self.session.set(Some(session.clone()));
		self.notice.set(None);

		self.owner.run(|| {
			prelude::spawn(async move {
				let current =
					|| self.session.with_untracked(|active| active.as_ref() == Some(&session));
				let result = self.listen(current).await;

				if current() {
					self.stop();
					self.notice.set(result.err());
				}
			});
		});
	}

	async fn listen(self, current: impl Fn() -> bool) -> Result<(), String> {
		let start = Instant::now();
		let starting = || current() && start.elapsed() < Duration::from_secs(60);
		let device = platform::authorize(microphone_input(), false, starting)
			.await?
			.ok_or("The microphone did not start. Try the test again.")?;

		// A permission dialog may briefly take keyboard focus.
		while starting() && prelude::lifecycle() != Lifecycle::Active {
			prelude::timer(Duration::from_millis(50)).await;
		}

		if !starting() {
			return Ok(());
		}

		let mut capture = LevelCapture::start(device).map_err(|e| e.message())?;
		let mut listening = None;

		while current() && prelude::lifecycle() == Lifecycle::Active {
			if let Some(update) = capture.poll() {
				match update {
					MicrophoneTestUpdate::Level(value) => {
						self.level.set(Some(value));
						listening.get_or_insert_with(Instant::now);
					},
					MicrophoneTestUpdate::Failed(message) => return Err(message),
				}
			}

			if listening.is_some_and(|since: Instant| since.elapsed() >= Duration::from_secs(30)) {
				return Err("Microphone test ended after 30 seconds.".into());
			}
			if listening.is_none() && !starting() {
				return Err("The microphone did not start. Try the test again.".into());
			}

			prelude::timer(Duration::from_millis(50)).await;
		}

		Ok(())
	}
}

#[derive(Clone, PartialEq)]
struct Account {
	work: EntityId,
	thread: String,
	source: Option<EntityId>,
}

#[derive(Clone, Copy)]
struct Picker {
	owner: Owner,
	review: Signal<Option<AgentVoiceSettingsResult>>,
	message: Signal<String>,
	waiting: Signal<bool>,
}
impl Picker {
	fn load(self, client: Client, account: &Account, voice: Option<WireText>) {
		if self.waiting.get() || target(client).as_ref() != Some(account) {
			return;
		}

		let Some(profile) = client.profile.get() else { return };
		let work_id = account.work.clone();
		let action = if let Some(voice) = &voice {
			let Some(AgentVoiceSettingsResult::Available {
				work_id: reviewed,
				review_token,
				voices,
				..
			}) = self.review.get()
			else {
				return;
			};

			if reviewed != work_id || !voices.iter().any(|v| &v.voice == voice) {
				return;
			}

			Some(AgentActionDto::SetVoicePreference {
				work_id: work_id.clone(),
				review_token,
				voice: voice.clone(),
			})
		} else {
			None
		};

		self.review.set(None);
		self.waiting.set(true);
		self.message.set(
			if action.is_some() { "Saving voice settings…" } else { "Reading voice settings…" }
				.into(),
		);

		let account = account.clone();

		self.owner.run(|| {
			prelude::spawn(async move {
				let key = IdempotencyKey::new(crate::request_id()).expect("bounded identity");
				let result = crate::background(async move {
					let client = AgentClient::new(profile);
					let outcome = match action {
						Some(action) => Some(client.execute(action, key).await),
						None => None,
					};
					let state = client
						.voice_settings(work_id)
						.await
						.unwrap_or(AgentVoiceSettingsResult::Unavailable);

					(outcome, state)
				})
				.await;

				if target(client).as_ref() != Some(&account) {
					return;
				}

				let (outcome, state) =
					result.unwrap_or((None, AgentVoiceSettingsResult::Unavailable));

				self.message.set(feedback(voice.as_ref(), outcome.as_ref(), &state).into());
				self.review.set(Some(state));
				self.waiting.set(false);
			});
		});
	}
}

pub(super) fn microphone_input() -> String {
	settings::preference(INPUT, None).unwrap_or_default()
}

pub(super) fn options(client: Client, work: Option<&str>) -> Result<AgentVoiceOptions, String> {
	let Some(target) = target(client) else { return Ok(AgentVoiceOptions::default()) };
	let Some(overrides) = client
		.composer
		.voice
		.overrides
		.get()
		.filter(|o| o.target == target && Some(o.target.work.as_str()) == work)
	else {
		return Ok(AgentVoiceOptions::default());
	};
	let value = |i: usize| {
		let text = overrides.fields[i].trim();

		(!text.is_empty()).then_some(text)
	};

	Ok(AgentVoiceOptions {
		model: value(0).map(WireText::new).transpose().map_err(|_| "Voice model name too long.")?,
		start_instructions: value(1)
			.map(HistoryText::new)
			.transpose()
			.map_err(|_| "Voice start instructions too long.")?,
		end_instructions: value(2)
			.map(HistoryText::new)
			.transpose()
			.map_err(|_| "Voice end instructions too long.")?,
		..AgentVoiceOptions::default()
	})
}

pub(crate) fn preferences(client: Client) -> impl IntoElement {
	let test = Test {
		owner: Owner::current(),
		session: prelude::signal(None),
		level: prelude::signal(None),
		notice: prelude::signal(None),
	};
	let testing = move || test.session.get().is_some();
	let listening = prelude::computed(move || test.level.get().is_some());
	let input_level = prelude::dynamic(move || {
		let detail = if listening.get() {
			"Speak to check the input level."
		} else if testing() {
			"Starting microphone…"
		} else {
			"Check the selected microphone on this Mac."
		};

		settings::row(
			"Input level",
			detail,
			prelude::view()
				.w(prelude::px(190.))
				.flex_row()
				.items_center()
				.gap(prelude::px(8.))
				.child(
					prelude::view()
						.test_id("settings-microphone-level")
						.role(AccessibilityRole::Progressbar)
						.label(move || {
							format!(
								"Microphone input level: {}%",
								test.level.get().unwrap_or_default()
							)
						})
						.flex_1()
						.h(prelude::px(5.))
						.rounded_full()
						.bg(prelude::rgba(0x80879733))
						.child(
							prelude::view()
								.rounded_full()
								.h_full()
								.bg(|| prelude::rgb(settings::accent()))
								.w(move || {
									prelude::relative(
										f32::from(test.level.get().unwrap_or_default()) / 100.,
									)
								}),
						),
				)
				.child(
					settings::action(
						if testing() { "Stop test" } else { "Test microphone" },
						move || test.toggle(client),
					)
					.test_id("settings-microphone-test")
					.w(prelude::px(110.)),
				),
		)
	});

	settings::divided(vec![
		settings::row("Microphone", "Used for dictation and live voice.", microphone_picker(test))
			.into_element(),
		prelude::view()
			.child(input_level)
			.child(prelude::dynamic(move || {
				test.notice.get().map(|message| note(message).pb(prelude::px(8.)))
			}))
			.into_element(),
	])
}

pub(crate) fn account_preferences(client: Client) -> impl IntoElement {
	let identity = prelude::computed(move || target(client));

	prelude::dynamic(move || {
		let account = identity.get()?;

		Some(prelude::untracked(move || voice_settings(client, account)))
	})
}

fn device_label(input: &str) -> &str {
	if input.is_empty() { "System default" } else { input }
}

fn note(value: impl IntoReactive<SharedString>) -> Text {
	prelude::text(value)
		.text_size(prelude::px(11.5))
		.line_height(prelude::px(16.5))
		.text_color(|| prelude::rgb(settings::muted()))
}

fn action(title: impl Into<String>, press: impl Fn() + 'static) -> View {
	let title = title.into();

	composer::button(title.clone())
		.min_h(prelude::px(28.))
		.px(prelude::px(9.))
		.rounded(prelude::px(6.))
		.bg(prelude::rgba(0x8087971c))
		.on_press(press)
		.child(
			prelude::text(title)
				.text_size(prelude::px(12.5))
				.text_color(|| prelude::rgb(settings::ink())),
		)
}

fn microphone_picker(test: Test) -> impl IntoElement {
	let selected = prelude::signal(microphone_input());
	let active_input = move || device_label(&selected.get()).to_owned();
	let opened = prelude::signal(false);
	let inputs = prelude::signal(None::<Result<Vec<String>, String>>);
	let trigger = composer::button("Microphone")
		.test_id("settings-microphone-picker")
		.w(prelude::px(190.))
		.h(prelude::px(24.))
		.px(prelude::px(8.))
		.gap(prelude::px(8.))
		.rounded(prelude::px(5.))
		.border(prelude::px(0.5))
		.border_color(|| prelude::rgba(settings::tint()))
		.bg(|| prelude::rgba(if crate::dark() { 0xffffff08 } else { 0xffffff80 }))
		.child(
			prelude::text(active_input)
				.flex_1()
				.truncate()
				.text_size(prelude::px(11.5))
				.line_height(prelude::px(18.))
				.text_color(|| prelude::rgb(settings::ink())),
		)
		.child(crate::icon("chevron-down", 10., settings::muted));

	settings::choices(opened, trigger, 252.)
		.accessibility_label(move || {
			Some(SharedString::from(format!("Microphone: {}", active_input())))
		})
		.list_class("max-h-[168px]")
		.on_open(move || {
			inputs.set(None);
			test.owner
				.run(|| prelude::spawn(async move { inputs.set(Some(platform::inputs().await)) }));
		})
		.value(move || SelectValue::from(selected.get()))
		.items(move || {
			let mut devices = vec![SelectItem::new("", "System default")];
			let message = match inputs.get() {
				None => Some("Checking microphones…".to_owned()),
				Some(Err(error)) => Some(error),
				Some(Ok(names)) => {
					let selection = selected.get();
					let missing = !selection.is_empty() && !names.contains(&selection);

					devices.extend(
						names
							.into_iter()
							.filter(|name| !name.is_empty())
							.map(|name| SelectItem::new(name.clone(), name)),
					);

					missing.then(|| "The selected microphone is unavailable.".to_owned())
				},
			};

			if let Some(message) = message {
				devices.push(SelectItem::new(message.clone(), message).disabled(true));
			}

			devices
		})
		.render_item(move |entry: &SelectEntry| {
			if entry.disabled {
				prelude::view().p(prelude::px(6.)).child(note(entry.title.clone()))
			} else {
				settings::choice_label(
					entry.title.to_string(),
					entry.value.as_ref() == selected.get(),
				)
			}
		})
		.on_change(move |choice: &Option<SharedString>| {
			if let Some(value) = choice
				&& selected.get_untracked() != value.as_ref()
			{
				test.stop();

				settings::preference(INPUT, Some(value.as_ref()));

				selected.set(value.to_string());
			}
		})
}

fn target(client: Client) -> Option<Account> {
	let work = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	let item = snapshot.work_items.iter().find(|item| item.id == work)?;

	Some(Account {
		work: EntityId::new(work).ok()?,
		thread: item.codex_thread_id.clone()?,
		source: snapshot.runtime_source.clone(),
	})
}

fn feedback(
	voice: Option<&WireText>,
	outcome: Option<&Result<AgentCommandResponse, ClientFailure>>,
	state: &AgentVoiceSettingsResult,
) -> &'static str {
	match (voice, outcome, state) {
		(
			Some(voice),
			Some(Ok(AgentCommandResponse::Accepted { .. })),
			AgentVoiceSettingsResult::Available { selected, .. },
		) if selected == voice => "Account voice saved.",
		(Some(_), Some(Ok(AgentCommandResponse::Rejected { .. })), _) =>
			"Change rejected. Refresh before retrying.",
		(Some(_), _, _) => "Save unconfirmed. Refresh before retrying.",
		(None, _, AgentVoiceSettingsResult::Available { .. }) =>
			"Your next voice conversation uses this account’s ChatGPT voice.",
		(None, _, _) => "Voice settings unavailable. Refresh to retry.",
	}
}

fn voice_settings(client: Client, account: Account) -> View {
	let picker = Picker {
		owner: Owner::current(),
		review: prelude::signal(None),
		message: prelude::signal(String::new()),
		waiting: prelude::signal(false),
	};
	let overrides = client.composer.voice.overrides;
	let advanced = prelude::signal(
		overrides.with(|value| value.as_ref().is_some_and(|v| v.target == account)),
	);
	let opened = prelude::signal(false);
	let current = account.clone();
	let edit = account.clone();

	prelude::view()
		.gap(prelude::px(6.))
		.py(prelude::px(6.))
		.border_t(prelude::px(0.5))
		.border_color(prelude::rgba(0x80879733))
		.child(
			prelude::view()
				.flex_row()
				.gap(prelude::px(6.))
				.child(
					action("Voice settings", move || {
						opened.update(|open| *open = !*open);

						if opened.get() {
							picker.load(client, &current, None);
						}
					})
					.test_id("voice-settings-toggle"),
				)
				.child(prelude::when(
					move || opened.get() && !picker.waiting.get(),
					move || {
						let account = account.clone();

						action("Refresh", move || picker.load(client, &account, None))
					},
				)),
		)
		.child(prelude::when(
			move || opened.get(),
			move || {
				let account = edit.clone();
				let current = edit.clone();

				prelude::view()
					.gap(prelude::px(6.))
					.child(note(move || picker.message.get()))
					.child(prelude::dynamic(move || {
						let mut choices =
							prelude::view().flex_row().flex_wrap().gap(prelude::px(6.));

						if let Some(AgentVoiceSettingsResult::Available {
							voices, selected, ..
						}) = picker.review.get()
						{
							for option in voices {
								let target = account.clone();
								let label = format!(
									"{}{}",
									option.name.as_str(),
									if option.voice == selected { " (current)" } else { "" }
								);

								choices = choices.child(action(label, move || {
									picker.load(client, &target, Some(option.voice.clone()))
								}));
							}
						}

						choices
					}))
					.child(prelude::dynamic(move || call_options(client, &current, advanced)))
			},
		))
}

fn call_options(client: Client, account: &Account, advanced: Signal<bool>) -> View {
	let overrides = client.composer.voice.overrides;
	let editing = advanced.get();
	let account = account.clone();
	let mut panel = prelude::view().gap(prelude::px(6.)).child(action(
		if editing { "Clear call overrides" } else { "Advanced call options" },
		move || {
			overrides.replace(
				(!editing)
					.then(|| Overrides { target: account.clone(), fields: Default::default() }),
			);
			advanced.set(!editing);
		},
	));

	if editing {
		panel = panel.child(note("Blank fields use defaults."));

		for (index, label) in
			["Realtime model", "Instructions when voice starts", "Instructions when voice ends"]
				.into_iter()
				.enumerate()
		{
			let value = prelude::signal(
				overrides.with(|o| o.as_ref().map(|o| o.fields[index].clone()).unwrap_or_default()),
			);

			panel = panel.child(note(label)).child(
				element::input()
					.label(label)
					.value(move || value.get())
					.on_change(move |s: &str| {
						value.set(s.to_owned());

						overrides.with(|o| {
							if let Some(o) = o {
								o.fields[index] = s.to_owned();
							}
						});
					})
					.multiline(index > 0)
					.h(prelude::px(if index == 0 { 28. } else { 90. }))
					.px(prelude::px(8.))
					.text_size(prelude::px(12.5))
					.text_color(|| prelude::rgb(settings::ink()))
					.rounded(prelude::px(6.))
					.bg(prelude::rgba(0x8087971c)),
			);
		}
	}

	panel
}

#[cfg(test)]
mod tests {
	use crate::composer::voice::preferences::{
		self, AgentCommandResponse, AgentVoiceSettingsResult, EntityId, WireText,
	};

	#[test]
	fn account_voice_requires_acceptance_and_matching_readback() {
		let work_id = EntityId::new("work").unwrap();
		let voice = WireText::new("a").unwrap();
		let account = AgentVoiceSettingsResult::Available {
			work_id: work_id.clone(),
			review_token: WireText::new("review").unwrap(),
			voices: Vec::new(),
			selected: voice.clone(),
		};
		let accepted = Ok(AgentCommandResponse::Accepted { work_id });

		assert_eq!(
			preferences::feedback(Some(&voice), Some(&accepted), &account),
			"Account voice saved."
		);
		assert_eq!(
			preferences::feedback(Some(&WireText::new("b").unwrap()), Some(&accepted), &account),
			"Save unconfirmed. Refresh before retrying."
		);
		assert_eq!(
			preferences::feedback(Some(&voice), None, &account),
			"Save unconfirmed. Refresh before retrying."
		);
	}
}
