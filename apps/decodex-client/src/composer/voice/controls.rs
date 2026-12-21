//! The waveform shares the toolbar during dictation and replaces the editor during Live.
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Bounds, FluentBuilder, Interactive, IntoElement, Painter,
	ParentElement, Points, Styled, View, bounds, canvas, dynamic, point, px, reduce_motion, rgb,
	rgba, signal, size, text, view,
};

use super::{Panel, State, cancel_dictation, dictation, live};
use crate::{
	Client,
	composer::{accent, button, hint, ink, muted},
	icon,
};

pub(crate) fn controls(client: Client) -> impl IntoElement {
	let state = client.composer.voice;
	dynamic(move || {
		let panel = state.panel.get();
		if live(client) {
			let meter = if panel.connected {
				waveform(state, "live-waveform", "Live microphone waveform", panel.muted)
			} else {
				view()
					.test_id("voice-waiting")
					.h(px(28.))
					.items_center()
					.justify_center()
					.child(loading("Connecting voice (microphone off)"))
			};
			view().w_full().child(meter).child(toolbar(client, &panel))
		} else {
			dictation_controls(client, &panel)
		}
	})
}

pub(crate) fn background_controls(client: Client) -> impl IntoElement {
	let state = client.composer.voice;
	dynamic(move || {
		let Some(target) = state.target.get() else { return view() };
		let work = target.work;
		let label = client
			.snapshot
			.with(|snapshot| {
				let snapshot = snapshot.as_ref()?;
				let item =
					snapshot.work_items.iter().find(|item| Some(&item.id) == work.as_ref())?;
				Some(
					item.codex_thread_id
						.as_ref()
						.and_then(|id| snapshot.conversation_titles.get(id))
						.unwrap_or(&item.title)
						.clone(),
				)
			})
			.unwrap_or_else(|| "Conversation".into());
		view()
			.test_id("background-voice")
			.w_full()
			.max_w(px(880.))
			.flex_row()
			.items_center()
			.px(px(12.))
			.py(px(8.))
			.gap(px(8.))
			.child(
				button("Return to voice conversation")
					.min_w(px(0.))
					.px(px(6.))
					.h(px(26.))
					.on_press(move || {
						if let Some(work) = &work {
							client.open(work.clone());
						} else {
							client.new_chat(target.project.clone());
						}
					})
					.child(
						text(format!("Voice: {label}"))
							.text_size(px(12.))
							.text_color(|| rgb(ink()))
							.truncate(),
					),
			)
			.child(view().flex_1())
			.child(toolbar(client, &state.panel.get()))
	})
}

fn label_button(label: &'static str, tip: &'static str, action: impl Fn() + 'static) -> View {
	button(tip)
		.tooltip(hint(tip))
		.h(px(26.))
		.px(px(6.))
		.on_press(action)
		.child(text(label).text_size(px(12.)).text_color(|| rgb(ink())))
}

fn toolbar(client: Client, panel: &Panel) -> View {
	let status = if !panel.connected {
		panel.status.as_str()
	} else if panel.muted {
		"Microphone muted"
	} else {
		"Live"
	};
	view()
		.flex_row()
		.items_center()
		.justify_end()
		.gap(px(8.))
		.h(px(28.))
		.pr(px(7.))
		.child(
			view()
				.test_id("voice-status")
				.role(AccessibilityRole::Status)
				.label(status.to_owned())
				.when(panel.connected && panel.muted, |v| {
					v.child(text(status.to_owned()).text_size(px(11.)).text_color(|| rgb(muted())))
				}),
		)
		.when(panel.connected, |v| {
			let label = if panel.muted { "Unmute" } else { "Mute" };
			v.child(
				label_button(label, label, move || live::mute(client))
					.test_id("composer-voice-mute"),
			)
		})
		.child(
			label_button(
				if panel.connected { "End" } else { "Cancel" },
				"End voice call and continue work",
				move || client.composer.voice.retire(),
			)
			.test_id("composer-voice-end"),
		)
}

fn loading(label: &'static str) -> View {
	view()
		.role(AccessibilityRole::Status)
		.label(label)
		.size(px(13.))
		.rounded_full()
		.border(px(1.6))
		.border_color(rgb(muted()))
		.border_r_color(rgba(0))
		.when(!reduce_motion(), |spinner| spinner.animate_spin())
}

fn dictation_controls(client: Client, panel: &Panel) -> View {
	let state = client.composer.voice;
	let meter = if !panel.finishing && panel.connected {
		waveform(state, "dictation-waveform", "Dictation microphone waveform", false)
	} else {
		view()
			.test_id("dictation-status")
			.role(AccessibilityRole::Status)
			.label(panel.status.clone())
			.min_w(px(0.))
			.when(!panel.finishing, |v| {
				v.child(
					text(panel.status.clone())
						.text_size(px(11.))
						.text_color(|| rgb(muted()))
						.truncate(),
				)
			})
	};
	let control =
		|label: &'static str| button(label).tooltip(hint(label)).size(px(26.)).rounded_full();
	view()
		.test_id("dictation-controls")
		.flex_row()
		.h(px(28.))
		.items_center()
		.gap(px(8.))
		.pr(px(7.))
		.child(view().flex_1().min_w(px(0.)).child(meter))
		.child(
			view()
				.test_id("dictation-actions")
				.flex_row()
				.p(px(1.))
				.rounded_full()
				.bg(rgba(0xffffff06))
				.child(
					control("Cancel dictation and restore the draft")
						.test_id("composer-dictation-cancel")
						.on_press(move || cancel_dictation(client))
						.child(icon("close", 14., muted)),
				)
				.child(if panel.finishing {
					view()
						.test_id("dictation-finishing")
						.w(px(56.))
						.h(px(26.))
						.flex_row()
						.items_center()
						.when(panel.sending, |v| v.justify_end())
						.child(view().w(px(26.)).items_center().child(loading(if panel.sending {
							"Finishing dictation before sending"
						} else {
							"Finishing dictation"
						})))
				} else {
					view()
						.flex_row()
						.gap(px(4.))
						.child(
							control("Finish dictation and keep the draft")
								.test_id("composer-dictation-finish")
								.on_press(move || dictation::finish(client, false))
								.child(icon("confirm", 14., muted)),
						)
						.child(
							control("Finish dictation and send (Enter)")
								.test_id("composer-send")
								.bg(rgb(if crate::dark() { 0x426fbf } else { 0x4766b8 }))
								.on_press(move || dictation::finish(client, true))
								.child(icon("send", 16., 0xffffff)),
						)
				}),
		)
}

fn waveform(state: State, id: &'static str, label: &'static str, inactive: bool) -> View {
	let width = signal(0_f32);
	let ink = if inactive { muted() } else { accent() };
	view()
		.test_id(id)
		.role(AccessibilityRole::Image)
		.label(if inactive { "Microphone inactive" } else { label })
		.h(px(28.))
		.px(px(8.))
		.min_w(px(0.))
		.overflow_hidden()
		.child(
			canvas(move || {
				let levels = state.levels.get();
				let width = width.get();
				let count = ((width + 2.) / 4.5).floor().max(1.) as usize;
				let stride = if count > 1 { (width - 2.5) / (count - 1) as f32 } else { 0. };
				let mut painter = Painter::new();
				for i in 0..count {
					let distance = if count > 1 {
						(2. * i as f32 / (count - 1) as f32 - 1.).abs()
					} else {
						0.
					};
					let envelope = 0.25 + 0.75 * (1. - distance).powf(0.7);
					let rms = levels[(distance * 6.).round() as usize];
					let height = if inactive {
						2.
					} else {
						2. + 22. * microphone_meter_level(rms) * envelope
					};
					let alpha = if inactive { 0.35 } else { 0.3 + 0.7 * envelope };
					let color = rgba((ink << 8) | (alpha * 255.) as u32);
					let bar = bounds(
						point(px(i as f32 * stride), px(14. - height / 2.)),
						size(px(2.5), px(height)),
					);
					painter =
						painter.fill_color(color).begin_path().round_rect(bar, px(1.25)).fill();
				}
				painter
			})
			.w_full()
			.h_full()
			.on_layout(move |frame: &Bounds<Points>| width.set(frame.size.width.0)),
		)
}

fn microphone_meter_level(rms: f32) -> f32 {
	// Display speech between -42 and -12 dBFS. This floor affects only the meter;
	// captured PCM still reaches dictation unchanged.
	let decibels = 20. * rms.max(0.000_001).log10();

	((decibels + 42.) / 30.).clamp(0., 1.)
}
#[cfg(test)]
mod tests {
	#[test]
	fn microphone_meter_ignores_quiet_noise_and_keeps_speech_dynamics() {
		for rms in [0., 0.000_1, 0.001, 0.003, 0.007] {
			assert_eq!(super::microphone_meter_level(rms), 0.);
		}

		let quiet = super::microphone_meter_level(0.02);
		let normal = super::microphone_meter_level(0.06);
		let loud = super::microphone_meter_level(0.15);

		assert!(quiet > 0. && quiet < normal && normal < loud && loud < 1.);
		assert_eq!(super::microphone_meter_level(1.), 1.);
	}
}
