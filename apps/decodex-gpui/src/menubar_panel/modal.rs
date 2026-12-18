//! Preserves both layers' geometry while exposing only the sign-in dialog to VoiceOver.
use std::{panic::Location, sync::atomic::Ordering, time::Duration};

use gpui::{
	AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, FocusHandle,
	GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Role, Style, Window,
	accesskit::Node,
};

use crate::{
	shell::menubar_panel::{Login, Shell},
	ui_feedback::Feedback,
	ui_motion::{self, Tween},
};
use decodex_protocol::AccountLoginState;

pub(super) type DialogFrame = (f32, Vec<(View, f32, bool)>);

pub(super) struct Layer {
	id: ElementId,
	modal: bool,
	hidden: bool,
	child: AnyElement,
}
impl Layer {
	pub(super) fn dialog(child: impl IntoElement) -> Self {
		Self {
			id: "menu-dialog-layer".into(),
			modal: true,
			hidden: false,
			child: child.into_any_element(),
		}
	}

	pub(super) fn underlay(
		id: impl Into<ElementId>,
		hidden: bool,
		child: impl IntoElement,
	) -> Self {
		Self { id: id.into(), modal: false, hidden, child: child.into_any_element() }
	}
}

impl Element for Layer {
	type PrepaintState = ();
	type RequestLayoutState = ();

	fn id(&self) -> Option<ElementId> {
		Some(self.id.clone())
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn a11y_role(&self) -> Option<Role> {
		Some(if self.modal { Role::Dialog } else { Role::GenericContainer })
	}

	fn write_a11y_info(&self, node: &mut Node) {
		if self.modal {
			node.set_modal();
			node.set_label("Account sign-in");
		} else if self.hidden {
			node.set_hidden();
			node.set_disabled();
		}
	}

	fn request_layout(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		window: &mut Window,
		cx: &mut App,
	) -> (LayoutId, ()) {
		(self.child.request_layout(window, cx), ())
	}

	fn prepaint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		_: Bounds<Pixels>,
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		self.child.prepaint(window, cx);
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		_: Bounds<Pixels>,
		_: &mut (),
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		self.child.paint(window, cx);
	}
}

/// Keep departing content until its own fade finishes. Changing back to a
/// visible item reverses its current tween, including during a third change.
pub(super) struct Crossfade<T> {
	layers: Vec<(T, Tween)>,
}
impl<T> Crossfade<T>
where
	T: PartialEq + Clone,
{
	pub(super) fn frame(
		&mut self,
		target: Option<&T>,
		immediate_first: bool,
		window: &Window,
		cx: &mut App,
	) -> Vec<(T, f32, bool)> {
		let now = cx.background_executor().now();

		if let Some(next) = target
			&& self.layers.iter().all(|(old, _)| old != next)
		{
			let initial = f32::from(immediate_first && self.layers.is_empty());

			self.layers.push((
				next.clone(),
				Tween::panel_width(initial).duration(Duration::from_millis(160)),
			));
		}

		let mut frame = Vec::with_capacity(self.layers.len());
		let mut moving = false;

		self.layers.retain_mut(|(view, tween)| {
			let selected = Some(&*view) == target;

			tween.target(f32::from(selected), now);

			let opacity = tween.sample(now);
			let live = tween.moving(now);

			if selected || live {
				moving |= live;

				frame.push((view.clone(), opacity, selected));

				true
			} else {
				false
			}
		});

		if moving {
			ui_motion::request_frame(window, cx);
		}

		frame.sort_by_key(|(_, _, selected)| *selected);

		frame
	}
}

impl<T> Default for Crossfade<T> {
	fn default() -> Self {
		Self { layers: Vec::new() }
	}
}

#[derive(Clone, PartialEq)]
pub(super) struct View {
	pub stage: Login,
	pub identity: Option<String>,
	pub busy: bool,
	pub installing: bool,
	pub cancelling: bool,
	pub feedback: Option<Feedback>,
	pub code: Option<String>,
	pub link: bool,
}
impl View {
	pub(super) fn read(stage: Login, shell: &Shell) -> Self {
		let target = match &stage {
			Login::Choose(a) => a.as_deref(),
			Login::Active => shell
				.accounts
				.accounts
				.iter()
				.find(|a| Some(&a.account_id) == shell.account_login_target.as_ref()),
		};
		let busy = shell.account_login_task.is_some();
		let status = shell.account_login_status.as_ref().filter(|_| busy);

		Self {
			identity: target.map(|a| shell.menu_account_identity(a)),
			feedback: matches!(stage, Login::Active)
				.then(|| {
					super::super::account_login_feedback(shell)
						.or_else(|| busy.then(|| Feedback::loading("Starting sign-in…")))
				})
				.flatten(),
			installing: status.is_some_and(|s| s.state == AccountLoginState::Installing),
			cancelling: busy
				&& shell
					.account_login_cancellation
					.as_ref()
					.is_some_and(|flag| flag.load(Ordering::Acquire)),
			code: status.and_then(|s| s.prompt.as_ref()).map(|p| p.user_code.as_str().to_owned()),
			link: status.is_some_and(|s| s.authorization_url.is_some()),
			stage,
			busy,
		}
	}

	pub(super) fn actions(&self) -> (usize, usize) {
		if self.installing || self.cancelling {
			(0, 0)
		} else if matches!(self.stage, Login::Choose(_)) {
			(3, 1)
		} else if self.code.is_some() {
			(2, 1)
		} else if self.link {
			(3, 0)
		} else {
			(1, 0)
		}
	}
}

pub(super) struct Presentation {
	visible: Tween,
	layers: Crossfade<View>,
	current: Option<View>,
	restore: Option<FocusHandle>,
	focus_phase: Option<(usize, usize)>,
	pub(super) trap: Option<FocusHandle>,
}
impl Presentation {
	pub(super) fn frame(
		&mut self,
		incoming: Option<View>,
		focus: &[FocusHandle; 3],
		window: &mut Window,
		cx: &mut App,
	) -> Option<DialogFrame> {
		let now = cx.background_executor().now();
		let open = incoming.is_some();

		if incoming.as_ref().is_some_and(|view| Some(view) != self.current.as_ref())
			|| (!open && self.focus_phase.is_some())
		{
			// The system can deliver the next phase long after the opening click.
			ui_motion::begin_interaction();
		}
		if self.current.is_none() && open {
			self.restore = window.focused(cx);
			self.trap = Some(cx.focus_handle());
		}

		if let Some(next) = incoming {
			let phase = next.actions();

			if self.focus_phase != Some(phase)
				|| !focus[..phase.0].iter().chain(self.trap.iter()).any(|f| f.is_focused(window))
			{
				let target = if phase.0 == 0 {
					self.trap.get_or_insert_with(|| cx.focus_handle())
				} else {
					&focus[phase.1]
				};

				window.focus(target, cx);
			}

			self.focus_phase = Some(phase);
			self.current = Some(next);
		} else if self.focus_phase.take().is_some()
			&& let Some(trap) = &self.trap
		{
			window.focus(trap, cx);
		}

		self.visible.target(f32::from(open), now);

		let opacity = self.visible.sample(now);

		if self.visible.moving(now) {
			ui_motion::request_frame(window, cx);
		} else if !open {
			if self.current.take().is_some() {
				if let Some(restore) = self.restore.take() {
					window.focus(&restore, cx);
				} else {
					window.blur(cx);
				}

				self.trap = None;
				self.layers = Default::default();
			}

			return None;
		}

		let mut layers = self.layers.frame(self.current.as_ref(), true, window, cx);

		if !open {
			for (_, _, active) in &mut layers {
				*active = false;
			}
		}

		Some((opacity, layers))
	}
}

impl Default for Presentation {
	fn default() -> Self {
		Self {
			visible: Tween::new(0.).duration(Duration::from_millis(300)),
			layers: Default::default(),
			current: None,
			restore: None,
			focus_phase: None,
			trap: None,
		}
	}
}

/// Measure each login phase at its natural height, then interpolate the card's
/// height at the same rate as the crossfade. Both phases paint at the same origin.
pub(super) struct Stages {
	pub width: Pixels,
	pub layers: Vec<(f32, AnyElement)>,
}
impl Element for Stages {
	type PrepaintState = ();
	type RequestLayoutState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn request_layout(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		window: &mut Window,
		cx: &mut App,
	) -> (LayoutId, ()) {
		let mut height = gpui::px(0.);
		let mut weight = 0.;

		for (alpha, layer) in &mut self.layers {
			let size = layer.layout_as_root(
				gpui::size(self.width.into(), AvailableSpace::MinContent),
				window,
				cx,
			);

			height += size.height * *alpha;
			weight += *alpha;
		}

		let style = Style {
			size: gpui::size(self.width.into(), (height / weight.max(f32::EPSILON)).into()),
			..Default::default()
		};

		(window.request_layout(style, [], cx), ())
	}

	fn prepaint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		window.with_content_mask(Some(ContentMask { bounds }), |window| {
			for (_, layer) in &mut self.layers {
				layer.prepaint_at(bounds.origin, window, cx);
			}
		})
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		_: &mut (),
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		window.with_content_mask(Some(ContentMask { bounds }), |window| {
			for (_, layer) in &mut self.layers {
				layer.paint(window, cx);
			}
		})
	}
}
