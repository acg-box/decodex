//! Start from the user's words. Project changes keep separate, unsent requests.
use super::{Client, WorkScope, eligible, new_goal, preferred, prepare_assistant};
use crate::work::{self, drafts};
use nsh_core::prelude::{
	Accessible, ComponentBuilder, Composition, Interactive, IntoElement, ParentElement, Signal,
	Styled, SubmitBehavior, View, computed, dynamic, px, rgb, rgba, signal, view,
};

pub(in crate::work) fn entry(client: Client, project: Signal<Option<String>>) -> impl IntoElement {
	let session = work::source(client);
	dynamic(move || {
		session.get()?;
		let scope = project.get().map_or(WorkScope::All, WorkScope::Project);
		let key = scope.project_id().unwrap_or_default();
		let draft = drafts::Draft::new(key, "", drafts::Form::Request);
		Some(request(client, scope, draft.field("goal", String::new())))
	})
}

fn request(client: Client, scope: WorkScope, goal: Signal<String>) -> View {
	let target = computed(move || {
		let snapshot = client.snapshot.get()?;
		let choices = eligible(&snapshot, &scope);
		let id = preferred(&snapshot, &scope, &choices)?;
		choices.into_iter().find(|v| v.0 == id)
	});
	let feedback = signal(None);
	let composing = signal(false);
	let options = move || {
		if !client.busy.get_untracked()
			&& let Some(draft) = new_goal(client, Some(goal))
		{
			client.work_draft.set(Some(draft));
		}
	};
	let empty = move || goal.with(|s| s.trim().is_empty());
	let valid = move || super::valid(goal, 16_384);
	let send = move |value: &str| {
		if composing.get_untracked()
			|| client.busy.get_untracked()
			|| !client.connected.get_untracked()
			|| value.trim().is_empty()
			|| value.trim().len() > 16_384
		{
			return;
		}
		let Some((owner, _)) = target.get_untracked() else { return options() };
		let Some(draft) = new_goal(client, Some(goal)) else { return };
		if draft.owner.as_ref() != Some(&owner) {
			feedback.set(Some("The owner changed. Check task options before starting."));
			return;
		}
		feedback.set(None);
		draft.save(client, owner, value.into(), String::new(), feedback, true);
	};
	let input = nsh_base::input()
		.label("Work request")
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
		.on_focus(move || {
			if target.get().is_none()
				&& work::overview::current_scope() == WorkScope::All
				&& client.snapshot.with_untracked(|s| {
					s.as_ref().is_some_and(|s| {
						s.assistant.agent_id.is_none() && eligible(s, &WorkScope::All).is_empty()
					})
				}) {
				prepare_assistant(client);
			}
		})
		.on_change(move |s: &str| {
			crate::islands::status::writing();
			goal.set(s.into());
			feedback.set(None)
		})
		.on_composition_change(move |value: &Composition| composing.set(value.composing))
		.submit_behavior(SubmitBehavior::Submit)
		.on_submit(send);
	let controls = work::actions()
		.child(
			work::control("Task options", options)
				.flex_row()
				.items_center()
				.gap(px(6.))
				.tooltip(crate::overlay::hint(
					"Task options, saved methods and saving without starting",
				))
				.child(crate::icon("navigation-assistant", 14., work::muted))
				.child(dynamic(move || {
					work::body(target.get().map_or_else(|| "Choose owner".into(), |v| v.1))
						.number_of_lines(1)
						.max_w(px(160.))
				}))
				.child(crate::icon("chevron-down", 10., work::muted)),
		)
		.child(view().flex_1())
		.child(dynamic(move || {
			if target.get().is_none() {
				return work::action("Options…", options).disabled(move || client.busy.get());
			}
			work::primary("Start", move || send(&goal.get_untracked()))
				.tooltip(crate::overlay::hint(
					"Start this task with the selected owner. Uses account quota.",
				))
				.disabled(move || !valid() || client.busy.get())
		}));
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
