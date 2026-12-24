//! Review app tool visibility against a single native connector and its current configuration.
use decodex_protocol::{
	AgentActionDto, AgentAppExposureResult as Review, AgentClient, AgentCommandResponse,
	AgentToolExposureSurface as Surface, IdempotencyKey, WireText,
};
use nsh_core::prelude::{
	AnyElement, FluentBuilder, ParentElement, Styled, dynamic, px, signal, view,
};

use super::{Request, action, actions, choice_button, connections::Source, note, row, toggle};

const SURFACES: [(Surface, &str); 3] = [
	(Surface::Direct, "Hide from initial tools"),
	(Surface::Deferred, "Hide from tool search"),
	(Surface::CodeMode, "Hide from Code Mode"),
];

type Preference = Option<Vec<Surface>>;

fn known(values: &Option<Vec<String>>) -> Option<Preference> {
	match values {
		None => Some(None),
		Some(omit) => omit
			.iter()
			.map(|id| {
				SURFACES
					.iter()
					.find_map(|(surface, _)| (surface.as_str() == id).then_some(*surface))
			})
			.collect::<Option<Vec<_>>>()
			.map(Some),
	}
}

fn summary(values: &Option<Vec<String>>) -> String {
	match values {
		None => "Inherited".into(),
		Some(ids) if ids.is_empty() => "No omissions".into(),
		Some(ids) => format!("Hidden from {}", ids.join(", ")),
	}
}

async fn review(
	target: Source,
	connector: WireText,
	change: Option<(WireText, Preference)>,
) -> Result<Review, String> {
	crate::background(async move {
		let api = AgentClient::new(target.profile);
		if let Some((review_token, omit)) = &change {
			let key = IdempotencyKey::new(crate::request_id())
				.map_err(|_| "Invalid settings request.")?;
			let action = AgentActionDto::SetAppToolExposure {
				work_id: target.work.clone(),
				connector_id: connector.clone(),
				review_token: review_token.clone(),
				omit: omit.clone(),
			};
			match api.execute(action, key).await {
				Ok(AgentCommandResponse::Accepted { work_id }) if work_id == target.work => {},
				Ok(AgentCommandResponse::Rejected { .. }) =>
					return Err(
						"Codex rejected the change. Refresh and review the saved settings.".into()
					),
				_ =>
					return Err("Could not confirm the change. Refresh before trying again.".into()),
			}
		}
		let review = api
			.app_tool_exposure(target.work, connector)
			.await
			.map_err(|_| "Could not read tool visibility. Refresh to try again.")?;
		let Review::Available { preference, .. } = &review else {
			return Err("Tool visibility is unavailable. Refresh to try again.".into());
		};
		if let Some((_, value)) = change
			&& known(preference) != Some(value)
		{
			return Err("The saved value has changed. Refresh before trying again.".into());
		}
		Ok(review)
	})
	.await?
}

pub(super) fn panel(
	target: Source,
	connector: WireText,
	name: &str,
	status: &'static str,
) -> AnyElement {
	let request = Request::new();
	let expanded = signal(false);
	let detail = if name == connector.as_str() {
		status.to_owned()
	} else {
		format!("{} ({status})", connector.as_str())
	};
	let name = name.to_owned();
	let load = move |change: Option<(WireText, Preference)>| {
		let message = if change.is_some() {
			"Saving tool visibility…"
		} else {
			"Reading tool visibility…"
		};
		request.run(message, review(target.clone(), connector.clone(), change));
	};
	// Bind one copy per connector so expanding another app cannot redirect a save.
	let load = std::rc::Rc::new(load);
	dynamic(move || {
		let shown = expanded.get();
		let open = load.clone();
		let mut v = view().child(row(
			&name,
			&detail,
			choice_button(
				if shown { "Hide details" } else { "Tool visibility" },
				format!("Tool visibility for {name}"),
				shown,
				move || {
					expanded.set(!shown);
					if !shown {
						open(None);
					}
				},
			)
			.disabled(request.active()),
		));
		if !shown {
			return v;
		}
		let refresh = load.clone();
		let header = row(
			"Tool visibility",
			"These settings apply to conversations using this configuration. App connections and approvals stay unchanged.",
			action("Refresh", move || refresh(None)).disabled(request.active()),
		);
		v = v.child(header).child(request.feedback());
		if request.active() || request.error.get().is_some() {
			return v;
		}
		let Some(Review::Available {
			review_token,
			effective,
			preference,
			can_update,
			last_outcome,
			..
		}) = request.data.get()
		else {
			return v;
		};
		v = v.child(note(format!(
			"Saved: {}\nEffective: {}",
			summary(&preference),
			summary(&effective)
		)));
		if preference.is_some() && effective != preference {
			v = v.child(note("Another configuration overrides the saved value."));
		}
		if let Some(outcome) = last_outcome {
			v = v.child(note(match outcome.as_str() {
				"saved" | "target_observed" => "Codex confirmed the last save.",
				"overridden" => "Another configuration overrides the last save.",
				"superseded" => "Settings changed after the last save.",
				"rejected" => "Codex rejected the last change.",
				_ => "The last save could not be confirmed.",
			}));
		}
		if !can_update {
			return v.child(note("Refresh the settings to continue.").py(px(8.)));
		}
		let (Some(saved), Some(inherited)) = (known(&preference), known(&effective)) else {
			return v.child(note("This version cannot edit these restrictions.").py(px(8.)));
		};
		let save = load.clone();
		v.child(editor(saved, inherited, move |value| save(Some((review_token.clone(), value)))))
	})
}

fn editor(
	saved: Preference,
	inherited: Preference,
	save: impl Fn(Preference) + Clone + 'static,
) -> AnyElement {
	let draft = signal(saved.clone());
	dynamic(move || {
		let value = draft.get();
		let current = value.clone().or_else(|| inherited.clone()).unwrap_or_default();
		let save = save.clone();
		view()
			.py(px(8.))
			.child(
				actions()
					.child(choice_button(
						"Inherit",
						"Use inherited settings",
						value.is_none(),
						move || draft.set(None),
					))
					.child(choice_button(
						"Show everywhere",
						"Show in all tool surfaces",
						value.as_ref().is_some_and(Vec::is_empty),
						move || draft.set(Some(Vec::new())),
					)),
			)
			.children(SURFACES.map(|(surface, label)| {
				let mut values = current.clone();
				let hidden = values.contains(&surface);
				if hidden {
					values.retain(|item| *item != surface);
				} else {
					values.push(surface);
				}
				toggle(label, "", hidden, true, move |_| draft.set(Some(values.clone())))
			}))
			.when(value != saved, |v| {
				v.child(actions().justify_end().child(action("Save", move || save(value.clone()))))
			})
	})
}

#[cfg(test)]
mod tests {
	use super::{Surface, known};

	#[test]
	fn inherited_empty_and_unrecognized_omissions_are_distinct() {
		assert_eq!(known(&None), Some(None));
		assert_eq!(known(&Some(vec![])), Some(Some(vec![])));
		assert_eq!(known(&Some(vec!["direct".into()])), Some(Some(vec![Surface::Direct])));
		assert_eq!(known(&Some(vec!["future".into()])), None);
	}
}
