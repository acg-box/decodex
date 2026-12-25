use nsh_base::SelectItem;
use nsh_core::{
	ApproxTextEngine, Core, GlassEffect, MountBatch, MountItem, element::Root, prelude::*,
};

use super::{ClearGlass, Material, Materials};
use crate::overlay::{self, Overlay};

struct Surfaces;

impl Component for Surfaces {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		view()
			.child(Overlay::Dialog.view().size(px(90.)))
			.child(Overlay::Panel.view().size(px(90.)))
			.child(overlay::hint("More options"))
			.child(
				overlay::select(180.)
					.open(Some(true))
					.trigger(view().w(px(120.)).h(px(26.)).child(text("Font")))
					.items(vec![SelectItem::new("default", "System font")]),
			)
			.child(view().label("Change style").on_press(|| {
				if super::overlay_clear_glass() {
					global::<Materials>().update(|v| v.0[2] = Material::Thin);
				} else {
					global::<ClearGlass>().update(|v| v.0[1] = true);
				}
			}))
	}
}

#[test]
fn open_overlays_follow_the_same_style_without_losing_their_elevation() {
	let mut core = Core::new(ApproxTextEngine, size(px(620.), px(620.)));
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
			if style.border_radius == px(radius) && style.glass_effect == glass)
			})
			.count()
	};
	for (radius, blur, surfaces) in [(22., 15., 1), (16., 6., 1), (12., 3., 2)] {
		let elevated = initial
			.items
			.iter()
			.filter(|item| {
				matches!(item,
					MountItem::ViewStyle { style, .. } if style.border_radius == px(radius)
						&& style.effects.as_ref().is_some_and(|e| e.box_shadows.iter().any(|s| s.blur == px(blur)))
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
