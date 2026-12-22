//! The cached layout reserves a stable footprint for each zoom tier. Only the
//! actually painted name, HUD and speech bubble are obstacles or hit targets.
use super::{
	Graph, Layout, Mode, Node, Presentation,
	data::{Brief, Source},
	layout, routing,
	stream::{LINE, Stream},
	width,
};
use std::{collections::BTreeMap, time::Instant};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Cache {
	placement: layout::Cache,
	paths: routing::Cache,
	streams: BTreeMap<String, Stream>,
}
pub(super) type Positions = BTreeMap<String, (f32, f32)>;
#[derive(Clone, Copy)]
pub(super) struct Plan<'a> {
	pub viewport: (f32, f32),
	pub mode: Mode,
	pub presentation: Presentation,
	pub positions: &'a Positions,
	pub density: f32,
	pub text_scale: f32,
	pub reduced: bool,
}

pub(super) fn lines(text: &str, max: f32, size: f32) -> Vec<String> {
	if text.is_empty() {
		return Vec::new();
	}
	if !text.contains('\n') && width(text, size) <= max {
		return vec![text.to_string()];
	}
	let mut output = vec![];
	for paragraph in text.lines() {
		let mut line = String::new();
		let mut remaining = max;
		for word in paragraph.split_word_bounds() {
			let w = width(word, size);
			if w > remaining && !line.is_empty() {
				output.push(line.trim_end().to_owned());
				line.clear();
				remaining = max;
			}
			if line.is_empty() && word.trim().is_empty() {
				continue;
			}
			if w <= max {
				line.push_str(word);
				remaining -= w;
				continue;
			}
			for ch in word.graphemes(true) {
				let w = width(ch, size);
				if w > remaining && !line.is_empty() {
					output.push(std::mem::take(&mut line));
					remaining = max;
				}
				line.push_str(ch);
				remaining -= w;
			}
		}
		output.push(line);
	}
	output
}

fn message_height(text: &str, layout: Layout) -> f32 {
	let count = lines(text, layout.text_width(), layout.activity_size()).len();
	if count == 0 {
		0.
	} else {
		(count as f32 + 2. * layout.bubble_padding() / layout.activity_line()) * LINE
	}
}
fn measured(text: &str, layout: Layout) -> (f32, f32) {
	let Some((min, max)) = layout.activity_range() else { return (0., 0.) };
	let reserved =
		[min, max].into_iter().map(|z| message_height(text, layout.at_zoom(z))).fold(0., f32::max);
	(if layout.activity_visible() { message_height(text, layout) } else { 0. }, reserved)
}
fn caption(text: &str, layout: Layout) -> Vec<String> {
	lines(text, layout.caption_width(), layout.activity_size())
}

fn detail(task: &str, height: f32, layout: Layout) -> f32 {
	let Some((min, max)) = layout.activity_range() else { return 0. };
	let tiers = [min, max].map(|z| layout.at_zoom(z));
	let count = tiers.into_iter().map(|l| caption(task, l).len()).max().unwrap_or_default();
	let gap = if height > 0. {
		tiers
			.into_iter()
			.map(|l| -l.spacing(2.) / l.activity_line())
			.fold(f32::NEG_INFINITY, f32::max)
	} else {
		0.
	};
	height / LINE + count.saturating_sub(1) as f32 + gap
}

fn compact(mut value: f64) -> String {
	let units = ["", "K", "M", "B", "T", "P", "E", "Z"];
	let mut unit = 0;
	while value >= 999.95 && unit + 1 < units.len() {
		value /= 1000.;
		unit += 1;
	}
	format!("{value:.1}{}", units[unit])
}
impl Brief {
	fn age(&self) -> u64 {
		self.read_at.map_or(0, |at| at.elapsed().as_millis() as u64)
	}

	pub(super) fn time(&self) -> Option<u64> {
		let stats = self.stats?;
		Some(
			stats
				.completed_ms?
				.saturating_add(stats.active_ms.map_or(0, |ms| ms.saturating_add(self.age()))),
		)
	}

	pub(super) fn rate(&self) -> Option<f64> {
		let rate = self.stats?.rate?;
		let ms = rate.duration_ms.saturating_add(if !rate.estimated && rate.active {
			self.age()
		} else {
			0
		});
		(ms > 0).then(|| rate.output_tokens as f64 * 1000. / ms as f64)
	}

	pub(super) fn labels(&self) -> [String; 3] {
		[
			self.tokens.map_or_else(
				|| "—".into(),
				|v| if v < 1000 { v.to_string() } else { compact(v as f64) },
			),
			self.time().map_or_else(|| "—".into(), crate::timeline::metrics::duration),
			self.rate().map_or_else(|| "—/s".into(), |v| format!("{}/s", compact(v))),
		]
	}

	pub(super) fn hud_width(&self, l: Layout) -> f32 {
		let widest = self.labels().iter().map(|s| width(s, l.metric_size())).fold(0., f32::max);
		l.pixel(l.spacing(64.).max(54.).max(widest.ceil() + 6.))
	}
}

impl Cache {
	pub(super) fn build(
		&mut self,
		source: &Source,
		plan: Plan<'_>,
		layout: Layout,
		now: Instant,
	) -> Graph {
		let layout = layout.with_text_scale(plan.text_scale);
		let mut graph = Graph {
			layout,
			scopes: vec![],
			nodes: Vec::with_capacity(source.rows.len()),
			edges: source.edges.clone(),
			paths: BTreeMap::new(),
		};
		let native = layout.on_display(plan.density);
		self.streams.retain(|k, _| source.rows.iter().any(|r| r.key == *k));
		for row in &source.rows {
			let ops = row.operations();
			let stream = self
				.streams
				.entry(row.key.clone())
				.or_insert_with(|| Stream::new(&row.scope, ops, now));
			stream.sync(&row.scope, ops, now);
			let activity = stream.measured_frame(now, plan.reduced, |text| measured(text, native));
			let height = layout.world_height(detail(&row.task, activity.layout_height, native));
			let rows = activity.height / LINE;
			let mut attachment = native.character_bounds(rows);
			if !layout.overview() {
				let half = row.brief.hud_width(native) / native.zoom / 2.;
				let center = (attachment[0] + attachment[2]) / 2.;
				attachment[0] = attachment[0].min(center - half);
				attachment[2] = attachment[2].max(center + half);
			}
			let task = if native.activity_visible() { caption(&row.task, native) } else { vec![] };
			let mut identity = native.identity_bounds(rows, task.len());
			if let Some(b) = &mut identity {
				let w = task.iter().map(|s| width(s, native.title_size())).fold(0., f32::max);
				let total = (width(&row.number, native.title_size())
					+ if native.points() { 0. } else { 7. }
					+ if w > 0. { 6. + w } else { 0. })
					/ layout.zoom;
				// The identity follows its portrait through the point transition.
				b[0] = (attachment[0] + attachment[2] - total) / 2.;
				b[2] = b[0] + total;
			}
			let mut speech = native.speech_bounds(rows);
			if let Some(b) = &mut speech {
				let w = activity
					.lines
					.iter()
					.map(|op| {
						let w = width(&op.text, native.activity_size()).ceil();
						if w > native.text_width() {
							native.details_width()
						} else {
							(w + 1. + 2. * native.bubble_padding() + native.title_size() + 5.)
								.min(native.details_width())
						}
					})
					.fold(0., f32::max)
					/ layout.zoom;
				b[0] = (layout.world_width() - w) / 2.;
				b[2] = b[0] + w;
			}
			graph.nodes.push(Node {
				key: row.key.clone(),
				title: row.title.clone(),
				assignment: row.task.clone(),
				status: row.status.clone(),
				color: row.color(),
				row: Some(row.clone()),
				activity,
				size: (layout.world_width(), height),
				base_height: layout.world_height(0.),
				layout_height: height,
				navigation: (0., 0.),
				attachment: Some(attachment),
				identity,
				speech,
				x: 0.,
				y: 0.,
			});
		}
		self.placement.place(&mut graph, plan.viewport, plan.mode, plan.presentation);
		for node in &mut graph.nodes {
			if layout.overview() {
				let inset = layout.node_inset();
				node.x += inset.0;
				node.y += inset.1;
				node.size = layout.node_size(node.height());
				node.layout_height = node.height();
			}
			if let Some(&(x, y)) = plan.positions.get(&node.key) {
				let center = node.connection_center();
				node.x += x - center.0;
				node.y += y - center.1;
			}
			node.navigation = (node.x, node.y);
		}
		super::resources::append(source, &mut graph);
		graph.scope_bounds(&source.projects);
		graph
	}

	pub(super) fn connect(&mut self, graph: &mut Graph) {
		let captions = graph
			.scopes
			.iter()
			.filter_map(|scope| Some((scope.id.clone(), scope.caption_bounds(graph.layout)?)))
			.collect::<Vec<_>>();
		graph.paths = self.paths.paths(&graph.nodes, &graph.connections(), &captions);
	}
}
