//! Keep feedback out of chat. The local editor offers a previously approved method
//! only for the selected owner and project. Selection never changes a typed goal.
use nsh_core::prelude::{
	self, Element as _, IntoElement, ParentElement as _, Signal, Styled as _, View,
};

use crate::{
	Client,
	work::{self, MenuButtonItem},
};
use decodex_protocol::{AgentClient, EntityId, work::RetainedMethod};

pub(super) fn picker(
	client: Client,
	project: Signal<Option<String>>,
	owner: Signal<Option<String>>,
	selected: Signal<Option<RetainedMethod>>,
	criteria: Signal<String>,
) -> impl IntoElement {
	prelude::effect(move || {
		let id = owner.get();
		let scope = project.get();

		if selected.with_untracked(|m| {
			m.as_ref()
				.is_some_and(|m| id.as_ref() != Some(&m.owner_agent_id) || scope != m.project_id)
		}) {
			choose(selected, criteria, None);
		}
	});

	let session = work::source(client);
	let key = prelude::computed(move || {
		if selected.with(Option::is_some) {
			return None;
		}

		let owner = EntityId::new(owner.get()?).ok()?;
		let project = project.get().as_ref().map(EntityId::new).transpose().ok()?;

		Some((session.get()?, work::version(client)?, owner, project))
	});
	let choices = prelude::resource(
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

	prelude::dynamic(move || {
		if let Some(item) = selected.get() {
			return Some(
				details(
					item,
					work::action("Remove method", move || choose(selected, criteria, None)),
				)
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

		Some(work::filter_menu("Method", "Use a saved method", labels, move |id| {
			if let Some(m) = items.iter().find(|m| m.reference() == id) {
				choose(selected, criteria, Some(m.clone()));
			}
		}))
	})
}

pub(in crate::work) fn details(item: RetainedMethod, control: impl IntoElement) -> View {
	let expanded = prelude::signal(false);

	prelude::view()
		.gap(prelude::px(4.))
		.child(work::body(format!("{} ({})", item.title, item.observed_on)).number_of_lines(1))
		.child(work::note(format!("Applies to: {}", item.scope)).selectable(true))
		.child(prelude::when(
			move || expanded.get(),
			move || {
				prelude::view()
					.gap(prelude::px(4.))
					.child(work::body(item.prior_example.clone()).selectable(true))
					.child(work::note(format!("Source: {}", item.source)).selectable(true))
			},
		))
		.child(
			work::actions()
				.child(prelude::dynamic(move || {
					work::action(
						if expanded.get() { "Hide example" } else { "Previous example" },
						move || expanded.update(|v| *v = !*v),
					)
				}))
				.child(control),
		)
}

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

#[cfg(test)]
mod tests {
	use crate::work::keep::methods::{self, RetainedMethod};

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
		let draft = methods::criteria_after("", None, Some(&saved));

		assert_eq!(draft, saved.criterion);
		assert!(methods::criteria_after(&draft, Some(&saved), None).is_empty());
		assert_eq!(methods::criteria_after("Edited", Some(&saved), None), "Edited");
		assert_eq!(methods::criteria_after("My measure", None, Some(&saved)), "My measure");
	}
}
