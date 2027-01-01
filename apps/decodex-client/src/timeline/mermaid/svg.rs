//! Resolve Ondine's presentation variables for NSH's SVG 1.1 rasterizer, without changing labels.
// Variable resolution follows Ondine's terminal adapter; see NOTICE.md and LICENSE-ONDINE.
use std::{collections::HashMap, ops::Range};

use roxmltree::Document;

use crate::timeline::mermaid::Palette;

pub(super) fn desktop(svg: &str, theme: Palette) -> Result<String, String> {
	let [canvas, ink, muted, blue] = theme.colors;
	let [green, amber, error] =
		if theme.dark { [0xa0baa9, 0xd4b58a, 0xe19fa4] } else { [0x3c6b51, 0x875720, 0xae3843] };
	let document = Document::parse(svg).map_err(|e| e.to_string())?;
	let style = document.root_element().attribute("style").unwrap_or_default();
	let mut variables = HashMap::new();

	for declaration in declarations(style) {
		if let Some((name, value)) = declaration.split_once(':')
			&& name.trim().starts_with("--")
		{
			variables.insert(name.trim().to_owned(), value.trim().to_owned());
		}
	}

	let tint = |color, opacity| blend(canvas, color, opacity);

	for (name, color) in [
		("bg", canvas),
		("fg", ink),
		("muted", muted),
		("line", tint(muted, 0.8)),
		("border", tint(muted, 0.72)),
		("accent", blue),
		("surface", tint(blue, 0.08)),
		// This fill marks excluded periods and completed work, so it must remain visible.
		("surface-alt", tint(muted, 0.2)),
		("critical", error),
	] {
		variables.insert(format!("--ondine-{name}"), format!("#{color:06x}"));
	}
	for (index, color) in
		[blue, green, amber, blue, error, muted, 0xc4a7e7, 0x7dc4cf].into_iter().enumerate()
	{
		variables.insert(format!("--ondine-series-{}", index + 1), format!("#{color:06x}"));
	}

	variables.insert("--ondine-font".into(), "Menlo, monospace".into());

	for (name, value) in [
		("stroke", "1.25px"),
		("radius", "6px"),
		("title-weight", "600"),
		("heading-weight", "600"),
		("bold-weight", "600"),
	] {
		variables.insert(format!("--ondine-{name}"), value.into());
	}

	let mut replacements = Vec::new();

	for node in document.descendants().filter(roxmltree::Node::is_element) {
		let corners = rect_corners(node, &variables)?;

		for attribute in node.attributes() {
			let value = match attribute.name() {
				"style" => declarations(attribute.value())
					.into_iter()
					.filter(|declaration| !declaration.trim_start().starts_with("--"))
					.filter(|declaration| {
						!declaration.split_once(':').is_some_and(|(name, _)| {
							corners.iter().any(|(corner, _)| *corner == name.trim())
						})
					})
					.map(|declaration| resolve(declaration, &variables, 0))
					.collect::<Result<Vec<_>, _>>()?
					.join(";"),
				"rx" | "ry" => corners
					.iter()
					.find(|(name, _)| *name == attribute.name())
					.map(|(_, value)| Ok(value.clone()))
					.unwrap_or_else(|| resolve(attribute.value(), &variables, 0))?,
				"fill" | "stroke" | "color" | "font-family" | "font-weight" | "font-size"
				| "stroke-width" | "stroke-dasharray" | "opacity" | "fill-opacity"
				| "stroke-opacity" | "stop-color" | "stop-opacity" =>
					resolve(attribute.value(), &variables, 0)?,
				_ => continue,
			};

			if value != attribute.value() {
				replacements.push((attribute.range_value(), escape_attribute(&value)));
			}
		}

		insert_corners(node, corners, &mut replacements);
	}

	replacements.sort_unstable_by_key(|(range, _)| range.start);

	let mut output = String::with_capacity(svg.len());
	let mut cursor = 0;

	for (range, value) in replacements {
		output.push_str(&svg[cursor..range.start]);
		output.push_str(&value);

		cursor = range.end;
	}

	output.push_str(&svg[cursor..]);

	Ok(output)
}

// SVG color-mix(in srgb, ...) interpolates the encoded channels.
fn blend(background: u32, foreground: u32, weight: f32) -> u32 {
	let mut rgb = 0;

	for offset in [0, 8, 16] {
		let left = ((background >> offset) & 255) as f32;
		let right = ((foreground >> offset) & 255) as f32;

		rgb |= ((left + (right - left) * weight) as u32) << offset;
	}

	rgb
}

fn hex(value: &str) -> Result<u32, String> {
	let digits = value.trim().strip_prefix('#').ok_or("Invalid SVG hex color")?;
	let color = u32::from_str_radix(digits, 16).map_err(|e| e.to_string())?;

	match digits.len() {
		3 => Ok(((color & 0xf00) << 8 | (color & 0x0f0) << 4 | color & 0xf) * 17),
		6 => Ok(color),
		_ => Err("Invalid SVG hex color".into()),
	}
}

// usvg supports SVG 1.1 geometry attributes, but ignores CSS rx/ry emitted by Ondine.
fn rect_corners(
	node: roxmltree::Node<'_, '_>,
	variables: &HashMap<String, String>,
) -> Result<Vec<(&'static str, String)>, String> {
	let mut corners = Vec::new();

	if node.has_tag_name("rect") {
		let style = declarations(node.attribute("style").unwrap_or_default());

		for name in ["rx", "ry"] {
			if let Some((_, value)) = style
				.iter()
				.filter_map(|declaration| declaration.split_once(':'))
				.rfind(|(property, _)| property.trim() == name)
			{
				corners.push((name, resolve(value.trim(), variables, 0)?));
			}
		}
	}

	Ok(corners)
}

fn insert_corners(
	node: roxmltree::Node<'_, '_>,
	corners: Vec<(&str, String)>,
	replacements: &mut Vec<(Range<usize>, String)>,
) {
	let mut attributes = String::new();

	for (name, value) in corners {
		if !node.has_attribute(name) {
			attributes.push_str(&format!(" {name}=\"{}\"", escape_attribute(&value)));
		}
	}

	if !attributes.is_empty() {
		let after_name = node.range().start + "<rect".len();

		replacements.push((after_name..after_name, attributes));
	}
}

fn declarations(style: &str) -> Vec<&str> {
	let (mut depth, mut start) = (0, 0);
	let mut parts = Vec::new();

	for (index, ch) in style.char_indices() {
		match ch {
			'(' => depth += 1,
			')' => depth -= 1,
			';' if depth == 0 => {
				parts.push(&style[start..index]);

				start = index + 1;
			},
			_ => {},
		}
	}

	parts.push(&style[start..]);

	parts
}

fn resolve(
	text: &str,
	variables: &HashMap<String, String>,
	depth: usize,
) -> Result<String, String> {
	if depth > 8 {
		return Err("SVG theme contains a variable cycle".into());
	}

	let mut output = String::new();
	let mut rest = text;

	while let Some(start) = rest.find("var(") {
		output.push_str(&rest[..start]);

		let after = &rest[start + 4..];
		let mut nesting = 1;
		let end = after
			.char_indices()
			.find_map(|(index, ch)| {
				if ch == '(' {
					nesting += 1;
				}
				if ch == ')' {
					nesting -= 1;
				}

				(nesting == 0).then_some(index)
			})
			.ok_or("Unclosed SVG theme variable")?;
		let (name, fallback) = after[..end]
			.split_once(',')
			.map(|(name, value)| (name, Some(value)))
			.unwrap_or((&after[..end], None));
		let value = variables
			.get(name.trim())
			.map(String::as_str)
			.or(fallback)
			.ok_or("Unknown SVG theme variable")?;

		output.push_str(&resolve(value, variables, depth + 1)?);

		rest = &after[end + 1..];
	}

	output.push_str(rest);

	mix_colors(&output)
}

// Ondine uses hex sRGB mixes for cluster-title halos. Resolve them before resvg sees them.
fn mix_colors(text: &str) -> Result<String, String> {
	const PREFIX: &str = "color-mix(in srgb,";

	let mut output = String::new();
	let mut rest = text;

	while let Some(start) = rest.find(PREFIX) {
		output.push_str(&rest[..start]);

		let after = &rest[start + PREFIX.len()..];
		let end = after.find(')').ok_or("Unclosed SVG color mix")?;
		let (first, second) = after[..end].split_once(',').ok_or("Invalid SVG color mix")?;
		let (color, share) = first.trim().rsplit_once(' ').ok_or("Missing SVG color share")?;
		let weight = share
			.strip_suffix('%')
			.ok_or("Invalid SVG color share")?
			.parse::<f32>()
			.map_err(|e| e.to_string())?
			/ 100.;
		let mixed = blend(hex(second)?, hex(color)?, weight.clamp(0., 1.));

		output.push_str(&format!("#{mixed:06x}"));

		rest = &after[end + 1..];
	}

	output.push_str(rest);

	Ok(output)
}

fn escape_attribute(value: &str) -> String {
	value
		.replace('&', "&amp;")
		.replace('"', "&quot;")
		.replace('\'', "&apos;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
}
