//! Native Mermaid diagrams with selectable source while rendering or after a failed parse.
mod svg;

use std::{
	cell::RefCell,
	collections::VecDeque,
	sync::Arc,
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use nsh_base::text_view::{Block, CodeBlock, Document, TextViewCodeAction, text_view};
use nsh_core::{
	element::{ClipboardWrite, ImageSrc},
	prelude::{
		AccessibilityRole, Accessible, AnyElement, Interactive, IntoElement, ParentElement, Styled,
		View, blocking, dark, dynamic, image, px, rgb, rgba, scroll, set_clipboard_text, signal,
		spawn, text, timer, view,
	},
};
use ondine::Rendered;

#[derive(Clone, Copy, PartialEq)]
struct Palette {
	colors: [u32; 4],
	dark: bool,
}

fn palette() -> Palette {
	use crate::settings;
	Palette {
		colors: [settings::canvas(), settings::ink(), settings::muted(), settings::accent()],
		dark: dark(),
	}
}

// Bound the decoded pixels as well as the SVG. A short source can describe a very large canvas.
const MAX_PIXELS: f64 = 8. * 1_024. * 1_024.;
const MAX_SIDE: f64 = 8_192.;
const OPTIONS: &str = r#"{"fontSize":13,"padding":12,"responsive":false,"autoDirection":false,"images":false,"links":false,"maxEdges":512,"outputLimit":1048576}"#;

fn canvas_fits(width: f64, height: f64) -> bool {
	width > 0.
		&& height > 0.
		&& width * 2. <= MAX_SIDE
		&& height * 2. <= MAX_SIDE
		&& width * height * 4. <= MAX_PIXELS
}

fn compile(source: &str, theme: Palette) -> Result<Rendered, String> {
	let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?;
	let mut rendered =
		ondine::render(source, OPTIONS, now.as_secs_f64() * 1000.).map_err(|e| e.message)?;
	if !canvas_fits(rendered.width, rendered.height) {
		return Err("Diagram exceeds the desktop image limit.".into());
	}
	rendered.svg = svg::desktop(&rendered.svg, theme)?;
	Ok(rendered)
}

fn raster(source: &str, theme: Palette) -> Result<nsh_core::svg::Raster, String> {
	let rendered = compile(source, theme)?;
	// The NSH vector canvas skips SVG text. Its rasterizer lays labels out with system fonts.
	nsh_core::svg::rasterize_scaled(rendered.svg.as_bytes(), 2.).map_err(|e| e.to_string())
}

#[derive(Clone, PartialEq)]
struct Diagram {
	image: ImageSrc,
	width: f32,
	height: f32,
	bytes: usize,
}

fn prepare(source: &str, theme: Palette) -> Result<Diagram, String> {
	let mut raster = raster(source, theme)?;
	// NSH's rasterizer produces premultiplied pixels. The native image source takes straight RGBA.
	for pixel in raster.pixels.as_chunks_mut::<4>().0 {
		let alpha = u32::from(pixel[3]);
		if (1..255).contains(&alpha) {
			for channel in &mut pixel[..3] {
				*channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
			}
		}
	}
	Ok(Diagram {
		width: raster.size.width.0,
		height: raster.size.height.0,
		bytes: raster.pixels.len(),
		image: ImageSrc::rgba(raster.width, raster.height, raster.pixels).size(raster.size),
	})
}

// Reuse the rendered block while a reply streams after it and as virtualized rows remount.
#[derive(Default)]
struct Images {
	entries: VecDeque<(Arc<str>, Palette, Option<Diagram>)>,
	bytes: usize,
}

impl Images {
	fn get(&mut self, source: &str, theme: Palette) -> Option<Option<Diagram>> {
		let index =
			self.entries.iter().position(|(s, d, _)| s.as_ref() == source && *d == theme)?;
		let entry = self.entries.remove(index)?;
		let value = entry.2.clone();
		self.entries.push_back(entry);
		Some(value)
	}

	fn insert(&mut self, source: Arc<str>, theme: Palette, diagram: Option<Diagram>) {
		if self.get(&source, theme).is_some() {
			return;
		}
		self.bytes += source.len() + diagram.as_ref().map_or(0, |d| d.bytes);
		self.entries.push_back((source, theme, diagram));
		while self.bytes > 64 * 1024 * 1024 || self.entries.len() > 64 {
			let (source, _, diagram) = self.entries.pop_front().expect("cache exceeds its limit");
			self.bytes -= source.len() + diagram.map_or(0, |d| d.bytes);
		}
	}
}

thread_local! { static IMAGES: RefCell<Images> = RefCell::default(); }

pub(super) fn diagram(source: &str) -> impl IntoElement {
	let source: Arc<str> = source.into();
	dynamic(move || {
		let theme = palette();
		if let Some(diagram) = IMAGES.with_borrow_mut(|cache| cache.get(&source, theme)) {
			return frame(source.clone(), diagram);
		}
		let pending = signal(None);
		let input = source.clone();
		spawn(async move {
			let block = input.clone();
			let diagram = blocking(move || prepare(&block, theme)).await.ok().and_then(Result::ok);
			IMAGES.with_borrow_mut(|cache| cache.insert(input, theme, diagram.clone()));
			pending.set(Some(diagram));
		});
		let input = source.clone();
		dynamic(move || match pending.get() {
			Some(result) => frame(input.clone(), result),
			None => fallback(&input, "Rendering diagram…").into_element(),
		})
		.into_element()
	})
}

fn fallback(source: &str, message: &'static str) -> View {
	let block = CodeBlock::new(Some("mermaid".into()), source);
	view()
		.w_full()
		.min_w_0()
		.gap(px(4.))
		.child(
			text(message)
				.role(AccessibilityRole::Status)
				.text_size(px(11.))
				.text_color(|| rgb(super::muted())),
		)
		.child(
			text_view()
				.document(Some(Document::new(vec![Block::CodeBlock(block)])))
				.selectable(true)
				.code_block_actions(vec![
					TextViewCodeAction::new("copy").with_label("Copy Mermaid source"),
				]),
		)
}

fn frame(source: Arc<str>, diagram: Option<Diagram>) -> AnyElement {
	let Some(diagram) = diagram else {
		return fallback(
			&source,
			"Could not render this diagram. Its Mermaid source is shown below.",
		)
		.into_element();
	};
	let copy = signal("Copy Mermaid source");
	view()
		.test_id("mermaid")
		.w_full()
		.min_w_0()
		.p(px(12.))
		.gap(px(4.))
		.border(px(1.))
		.border_color(rgba(0x8897ad25))
		.rounded(px(8.))
		.child(
			view().flex_row().justify_end().child(
				super::control("Copy Mermaid source")
					.px(px(6.))
					.h(px(24.))
					.on_press(move || {
						let write = set_clipboard_text(source.to_string());
						spawn(async move {
							copy.set(if write.await == ClipboardWrite::Failed {
								"Copy failed"
							} else {
								"Copied"
							});
							timer(Duration::from_secs(2)).await;
							copy.set("Copy Mermaid source");
						});
					})
					.child(
						text(move || copy.get())
							.text_size(px(11.))
							.text_color(|| rgb(super::muted())),
					),
			),
		)
		.child(
			scroll().horizontal().w_full().min_w_0().h(px(diagram.height)).child(
				view().w_full().min_w(px(diagram.width)).items_center().child(
					image(diagram.image)
						.test_id("mermaid-image")
						.role(AccessibilityRole::Image)
						.label("Mermaid diagram")
						.w(px(diagram.width))
						.h(px(diagram.height))
						.flex_none(),
				),
			),
		)
		.into_element()
}

#[cfg(test)] mod tests;
