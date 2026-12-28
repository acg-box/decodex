//! Start from the user's words. Project changes keep separate, unsent requests.
use super::{Client, WorkScope, eligible, new_goal, owner_menu, plan_request, preferred};
use crate::work::{self, drafts};
use nsh_core::prelude::{
	Accessible, ComponentBuilder, Composition, IntoElement, ParentElement, Signal, Styled,
	SubmitBehavior, View, computed, dynamic, effect, px, rgb, rgba, signal, stored, view,
};

pub(super) fn draft(scope: &WorkScope) -> drafts::Draft {
	drafts::Draft::new(scope.project_id().unwrap_or_default(), "", drafts::Form::Request)
}

pub(in crate::work) fn entry(client: Client, project: Signal<Option<String>>) -> impl IntoElement {
	let session = work::source(client);
	dynamic(move || {
		session.get()?;
		let scope = project.get().map_or(WorkScope::All, WorkScope::Project);
		let draft = draft(&scope);
		Some(request(client, scope, draft.field("goal", String::new())))
	})
}

fn editor(
	goal: Signal<String>,
	composing: Signal<bool>,
	feedback: Signal<Option<&'static str>>,
	send: impl Fn(&str) + 'static,
) -> impl IntoElement {
	nsh_base::input()
		.label("Work request")
		.auto_focus(true)
		.placeholder("What would you like done?")
		.value(move || goal.get())
		.multiline(true)
		.text_size(px(14.))
		.line_height(px(20.))
		.text_color(|| rgb(work::ink()))
		.min_h(px(38.))
		.max_h(px(112.))
		.px(px(4.))
		.py(px(3.))
		.on_change(move |s: &str| {
			crate::islands::status::writing();
			goal.set(s.into());
			feedback.set(None)
		})
		.on_composition_change(move |value: &Composition| composing.set(value.composing))
		.submit_behavior(SubmitBehavior::Submit)
		.on_submit(send)
}

fn request(client: Client, scope: WorkScope, goal: Signal<String>) -> View {
	let scope = stored(scope);
	let owners = computed(move || {
		let Some(snapshot) = client.snapshot.get() else { return Default::default() };
		let choices = eligible(&snapshot, &scope.get());
		let default = preferred(&snapshot, &scope.get(), &choices);
		(choices, default)
	});
	let choice = signal(None);
	effect(move || {
		let default = owners.with(|(_, default)| default.clone());
		if choice.with_untracked(Option::is_none) {
			choice.set(default);
		}
	});
	let target = computed(move || {
		let id = choice.get()?;
		owners.with(|(choices, _)| choices.iter().any(|(owner, _)| owner == &id)).then_some(id)
	});
	let feedback = signal(None);
	let composing = signal(false);
	let draft = move || {
		let mut draft = new_goal(client, Some(goal))?;
		if draft.scope != scope.get() {
			feedback.set(Some("The project changed. Check the project before starting."));
			return None;
		}
		draft.owner = target.get_untracked();
		Some(draft)
	};
	let empty = move || goal.with(|s| s.trim().is_empty());
	let valid = move || super::valid(goal, 16_384);
	let plan = move || plan_request(client, &scope.get(), &goal.get_untracked());
	let send = move |value: &str| {
		if composing.get_untracked()
			|| client.busy.get_untracked()
			|| !client.connected.get_untracked()
			|| value.trim().is_empty()
			|| value.trim().len() > 16_384
		{
			return;
		}
		if owners.with_untracked(|(choices, _)| choices.is_empty()) {
			return plan_request(client, &scope.get(), value);
		}
		let Some(draft) = draft() else { return };
		let Some(owner) = draft.owner.clone() else {
			feedback.set(Some("Choose the owner who will start this task."));
			return;
		};
		feedback.set(None);
		draft.save(client, owner, value.into(), String::new(), feedback, true);
	};
	let input = editor(goal, composing, feedback, send);
	let controls = dynamic(move || {
		let (choices, _) = owners.get();
		if choices.is_empty() {
			return work::actions()
				.child(
					work::note("Review the plan in Work before starting tasks.").flex_1().min_w_0(),
				)
				.child(
					work::primary("Draft plan in chat…", plan)
						.tooltip(crate::overlay::hint(
							"Open an editable request. Nothing is sent yet.",
						))
						.disabled(move || client.busy.get() || (!empty() && !valid())),
				);
		}
		work::actions()
			.child(owner_menu(&choices, choice))
			.child(view().flex_1())
			.child(
				work::action("Task options…", move || {
					if !client.busy.get_untracked()
						&& let Some(draft) = draft()
					{
						client.work_draft.set(Some(draft));
					}
				})
				.tooltip(crate::overlay::hint(
					"Set criteria, reuse a method, or save without starting.",
				))
				.disabled(move || client.busy.get()),
			)
			.child(
				work::primary("Start", move || send(&goal.get_untracked()))
					.tooltip(crate::overlay::hint(
						"Send this task to the owner and use account quota.",
					))
					.disabled(move || !valid() || client.busy.get() || target.get().is_none()),
			)
	});
	view()
		.flex_none()
		.gap(px(5.))
		.child(
			view()
				.gap(px(6.))
				.rounded(px(16.))
				.bg(rgba(work::tint()))
				.p(px(8.))
				.child(input)
				.child(controls),
		)
		.child(dynamic(move || {
			if !empty() && !valid() {
				Some(work::note("Shorten the request to 16 KiB or less."))
			} else {
				feedback.get().map(work::note)
			}
		}))
}

#[test]
fn a_hidden_owner_offers_one_plan_action_and_keeps_the_original_request() {
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	#[component]
	fn WorkEntry() -> impl IntoElement {
		let client = crate::Client::new();
		let mut data = crate::client::tests::snapshot(&[]);
		data.assistant.agent_id = Some("hidden".into());
		client.snapshot.set(Some(data.into()));
		client.connected.set(true);
		// A space left in a visually empty chat must not displace the plan.
		client.draft.set(" \n\u{3000}".into());
		client.section.set(crate::Section::Work);
		let goal = signal("Compare trains, hotels and costs in Japan.".to_owned());
		view().child(request(client, WorkScope::All, goal)).child(
			view().label("Check draft").on_press(move || {
				assert_eq!(client.section.get(), crate::Section::Chat);
				assert!(client.selected.get().is_none());
				assert_eq!(goal.get(), "Compare trains, hotels and costs in Japan.");
				assert!(client.draft.get().ends_with(&goal.get()));
				assert!(client.work_draft.get().is_none());
				assert!(client.pending.get().is_none());
			}),
		)
	}
	let mut core = Core::new(ApproxTextEngine, size(px(420.), px(220.)));
	core.mount_root(&Root::of::<WorkEntry>());
	let first = core.commit().unwrap();
	let find = |label: &str| {
		first.items.iter().find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some(label) =>
				Some(*id),
			_ => None,
		})
	};
	for label in ["Task options", "Task options…", "Options…", "Start"] {
		assert!(find(label).is_none());
	}
	for label in ["Draft plan in chat…", "Check draft"] {
		assert!(core.component_event(find(label).unwrap(), EventKind::Press, &EventPayload::None));
	}
}
