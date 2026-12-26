//! Keep feedback out of chat. The local editor offers a previously approved method
//! only for the selected owner and project. Selection never changes a typed goal.
use crate::{
	Client,
	work::{MenuButtonItem, action, actions, body, filter_menu, note, source, version},
};
use decodex_protocol::{AgentClient, EntityId, work::RetainedMethod};
use nsh_core::prelude::{
	Element, IntoElement, ParentElement, Signal, Styled, View, computed, dynamic, effect, px,
	resource, signal, view, when,
};

fn criteria_after(
	current: &str,
	old: Option<&RetainedMethod>,
	new: Option<&RetainedMethod>,
) -> String {
	if current.trim().is_empty() || old.is_some_and(|m| m.criterion == current) {
		new.map_or_else(String::new, |m| m.criterion.clone())
	} else {
		current.to_owned()
	}
}

fn choose(
	selected: Signal<Option<RetainedMethod>>,
	criteria: Signal<String>,
	next: Option<RetainedMethod>,
) {
	let text =
		criteria_after(&criteria.get_untracked(), selected.get_untracked().as_ref(), next.as_ref());
	criteria.set(text);
	selected.set(next);
}

pub(super) fn picker(
	client: Client,
	project: Signal<Option<String>>,
	owner: Signal<Option<String>>,
	selected: Signal<Option<RetainedMethod>>,
	criteria: Signal<String>,
) -> impl IntoElement {
	effect(move || {
		let id = owner.get();
		let scope = project.get();
		if selected.with_untracked(|m| {
			m.as_ref()
				.is_some_and(|m| id.as_ref() != Some(&m.owner_agent_id) || scope != m.project_id)
		}) {
			choose(selected, criteria, None);
		}
	});
	let session = source(client);
	let key = computed(move || {
		if selected.with(Option::is_some) {
			return None;
		}
		let owner = EntityId::new(owner.get()?).ok()?;
		let project = project.get().as_ref().map(EntityId::new).transpose().ok()?;
		Some((session.get()?, version(client)?, owner, project))
	});
	let choices = resource(
		move || key.get(),
		|((profile, _), _, agent, project), _| async move {
			crate::background(async move {
				AgentClient::new(profile).retained_methods(agent, project).await
			})
			.await
			.ok()
			.and_then(Result::ok)
			.flatten()
			.ok_or(())
		},
	);
	dynamic(move || {
		if let Some(item) = selected.get() {
			return Some(
				details(item, action("Remove method", move || choose(selected, criteria, None)))
					.into_element(),
			);
		}
		if choices.loading() || choices.error().is_some() {
			return None;
		}
		let items = choices.with(|methods| methods.cloned())?;
		let owner = owner.get()?;
		let scope = project.get();
		if items.is_empty()
			|| items.iter().any(|m| m.owner_agent_id != owner || m.project_id != scope)
		{
			return None;
		}
		let labels = items
			.iter()
			.map(|m| MenuButtonItem::new(m.reference(), format!("{} ({})", m.title, m.observed_on)))
			.collect();
		Some(filter_menu("Method", "Use a saved method", labels, move |id| {
			if let Some(m) = items.iter().find(|m| m.reference() == id) {
				choose(selected, criteria, Some(m.clone()));
			}
		}))
	})
}

pub(in crate::work) fn details(item: RetainedMethod, control: impl IntoElement) -> View {
	let expanded = signal(false);
	view()
		.gap(px(4.))
		.child(body(format!("{} ({})", item.title, item.observed_on)).number_of_lines(1))
		.child(note(format!("Applies to: {}", item.scope)).selectable(true))
		.child(when(
			move || expanded.get(),
			move || {
				view()
					.gap(px(4.))
					.child(body(item.prior_example.clone()).selectable(true))
					.child(note(format!("Source: {}", item.source)).selectable(true))
			},
		))
		.child(
			actions()
				.child(dynamic(move || {
					action(
						if expanded.get() { "Hide example" } else { "Previous example" },
						move || expanded.update(|v| *v = !*v),
					)
				}))
				.child(control),
		)
}

#[cfg(test)]
mod tests {
	use super::{RetainedMethod, criteria_after};

	#[test]
	fn switching_or_removing_a_method_never_erases_a_custom_criterion_or_copies_an_old_prediction()
	{
		let saved = RetainedMethod {
			feedback_id: "f".into(),
			work_id: "w".into(),
			owner_agent_id: "sage".into(),
			project_id: None,
			title: "Attendance".into(),
			observed_on: "2026-04-02".into(),
			scope: "Weekdays".into(),
			criterion: "Compare absolute errors".into(),
			prior_example: "Exclude refunds. Estimate 125.".into(),
			source: "Ticket office".into(),
		};
		let draft = criteria_after("", None, Some(&saved));
		assert_eq!(draft, saved.criterion);
		assert!(criteria_after(&draft, Some(&saved), None).is_empty());
		assert_eq!(criteria_after("Edited", Some(&saved), None), "Edited");
		assert_eq!(criteria_after("My measure", None, Some(&saved)), "My measure");
	}
}
