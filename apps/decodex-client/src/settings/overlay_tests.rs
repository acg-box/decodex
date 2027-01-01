use nsh_base::SelectItem;
use nsh_core::{
	ApproxTextEngine, Core, GlassEffect, MountBatch, MountItem,
	element::Root,
	prelude::{
		self, Accessible as _, Component, EventKind, EventPayload, Interactive as _, IntoElement,
		MacOsBackdropMaterial, NoEvent, ParentElement as _, Scope, Styled as _, view,
	},
};

use crate::{
	overlay::{self, Overlay},
	settings::{ClearGlass, Material, Materials, appearance},
	workspace,
};

struct Surfaces;
impl Component for Surfaces {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		view()
			.child(Overlay::Dialog.view().size(prelude::px(90.)))
			.child(Overlay::Panel.view().size(prelude::px(90.)))
			.child(overlay::hint("More options"))
			.child(
				overlay::select(180.)
					.open(Some(true))
					.trigger(
						view()
							.w(prelude::px(120.))
							.h(prelude::px(26.))
							.child(prelude::text("Font")),
					)
					.items(vec![SelectItem::new("default", "System font")]),
			)
			.child(view().label("Change style").on_press(|| {
				if super::overlay_clear_glass() {
					prelude::global::<Materials>().update(|v| v.0[2] = Material::Thin);
				} else {
					prelude::global::<ClearGlass>().update(|v| v.0[1] = true);
				}
			}))
	}
}

struct WindowFixture;
impl Component for WindowFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		view().child(workspace::backdrop()).child(view().label("Change theme").on_press(|| {
			if super::clear_glass() {
				prelude::global::<super::WindowTint>().set(super::WindowTint(0));
			} else {
				super::preference("DecodexColorTheme", Some("solarized-dark"));
				appearance::restore();

				prelude::global::<ClearGlass>().update(|v| v.0[0] = true);
			}
		}))
	}
}

#[test]
fn open_overlays_follow_the_same_style_without_losing_their_elevation() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(620.), prelude::px(620.)));

	core.mount_root(&Root::new::<Surfaces>(|| ()));

	let initial = core.commit().expect("surfaces");
	let change = initial
		.items
		.iter()
		.find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some("Change style") =>
				Some(*id),
			_ => None,
		})
		.expect("style switch");
	// Check the rendered NSH properties, including the popup owned by Select.
	let count = |batch: &MountBatch, radius, glass| {
		batch
			.items
			.iter()
			.filter(|item| {
				matches!(item, MountItem::ViewStyle { style, .. }
			if style.border_radius == prelude::px(radius) && style.glass_effect == glass)
			})
			.count()
	};

	for (radius, blur, surfaces) in [(22., 15., 1), (16., 6., 1), (12., 3., 2)] {
		let elevated = initial
			.items
			.iter()
			.filter(|item| {
				matches!(item,
					MountItem::ViewStyle { style, .. } if style.border_radius == prelude::px(radius)
						&& style.effects.as_ref().is_some_and(|e| e.box_shadows.iter().any(|s| s.blur == prelude::px(blur)))
				)
			})
			.count();

		assert_eq!(elevated, surfaces, "shadow at {radius} pt");
		assert_eq!(count(&initial, radius, GlassEffect::Regular), surfaces, "glass at {radius} pt");
	}

	assert!(core.component_event(change, EventKind::Press, &EventPayload::None));

	let clear = core.commit().expect("clear");

	for (radius, surfaces) in [(22., 1), (16., 1), (12., 2)] {
		assert_eq!(count(&clear, radius, GlassEffect::Clear), surfaces);
	}

	assert!(core.component_event(change, EventKind::Press, &EventPayload::None));

	let thin = core.commit().expect("thin");

	assert_eq!(
		thin.items
			.iter()
			.filter(|item| matches!(item,
				MountItem::ViewStyle {style, ..} if style.glass_effect == GlassEffect::None
					&& style.macos_backdrop.as_ref().is_some_and(|b| b.material == MacOsBackdropMaterial::Sidebar)
			))
			.count(),
		4
	);
}

#[test]
fn window_glass_reacts_to_theme_and_tint_without_tinting_the_content() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(620.), prelude::px(480.)));

	core.mount_root(&Root::new::<WindowFixture>(|| ()));

	let initial = core.commit().unwrap();
	let change = initial
		.items
		.iter()
		.find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some("Change theme") =>
				Some(*id),
			_ => None,
		})
		.unwrap();
	let tint = |batch: &MountBatch, glass| {
		assert!(batch.items.iter().any(
			|item| matches!(item, MountItem::ViewStyle {style, ..} if style.glass_effect == glass)
		));

		let fills = batch
			.items
			.iter()
			.filter_map(|item| match item {
				MountItem::ViewStyle { id, style } if style.background_color.0 & 0xff != 0 =>
					Some((*id, style.background_color.0)),
				_ => None,
			})
			.collect::<Vec<_>>();

		assert_eq!(fills.len(), 1);

		fills[0]
	};
	let (_, a) = tint(&initial, GlassEffect::Regular);

	assert!(a & 0xff < 255);
	assert!(core.component_event(change, EventKind::Press, &EventPayload::None));

	let (plane, b) = tint(&core.commit().unwrap(), GlassEffect::Clear);

	assert_ne!(a >> 8, b >> 8);
	assert_eq!(a & 0xff, b & 0xff);
	assert!(core.component_event(change, EventKind::Press, &EventPayload::None));
	assert!(core.commit().unwrap().items.iter().any(|item| matches!(item, MountItem::ViewStyle {id, style} if *id == plane && style.background_color.0 & 0xff == 0)));
}
