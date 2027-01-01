//! Desktop integration contracts, independent of Ondine's parser and layout test suite.
use roxmltree::{Document, Node};

use crate::timeline::mermaid::{self, Images, svg};

const DARK: mermaid::Palette =
	mermaid::Palette { colors: [0x141a24, 0xdee2ea, 0xa7b1c0, 0x89b2f7], dark: true };
const LIGHT: mermaid::Palette =
	mermaid::Palette { colors: [0xf6f7f9, 0x252c39, 0x556378, 0x2b5eb8], dark: false };

#[test]
fn every_diagram_type_rasterizes_with_the_desktop_theme() {
	let fixtures: Vec<(String, String)> =
		serde_json::from_str(include_str!("fixtures.json")).expect("diagram fixtures");

	assert_eq!(fixtures.len(), 33);

	for (kind, source) in fixtures {
		let raster =
			mermaid::raster(&source, DARK).unwrap_or_else(|error| panic!("{kind}: {error}"));

		assert!(
			raster.pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0),
			"{kind}: empty image"
		);
		assert!(
			raster
				.pixels
				.as_chunks::<4>()
				.0
				.iter()
				.any(|pixel| pixel[3] > 0 && pixel[..3] != [0x14, 0x1a, 0x24]),
			"{kind}: no content"
		);
	}
}

#[test]
fn supported_diagrams_use_ondine_and_keep_authored_labels() {
	for (source, kind, label) in [
		(
			"flowchart LR\nsubgraph Client\nA[\"用户\"] --> B[(Database)]\nend\nB -.-> A",
			"flowchart",
			"用户",
		),
		(
			"flowchart TD; A([\"请求<br>Ready\"]) --> B[Work<br/>next] --> C{\"Done?<br />Retry?\"}",
			"flowchart",
			"Ready",
		),
		("sequenceDiagram\nautonumber\nA->>+B: Request\nB-->>-A: Reply", "sequence", "Request"),
		(
			"stateDiagram-v2\nstate Work {\n[*] --> Ready\nReady --> Done\n}\n[*] --> Work",
			"state",
			"Ready",
		),
		(
			"classDiagram\nnamespace Models {\nclass Animal\nclass Dog\n}\nAnimal <|-- Dog",
			"class",
			"Animal",
		),
		("erDiagram\nORDER ||--|{ LINE-ITEM : contains", "er", "LINE-ITEM"),
		("pie\n\"Cats\" : 2\n\"Dogs\" : 3", "pie", "Cats"),
		("mindmap\n  root((Project))\n    Design\n    Build", "mindmap", "Project"),
	] {
		let rendered = mermaid::compile(source, DARK).expect("supported diagram");

		assert_eq!(rendered.r#type, kind);

		let document = Document::parse(&rendered.svg).expect("valid SVG");

		assert!(
			document
				.descendants()
				.any(|node| node.is_text() && node.text().is_some_and(|text| text.contains(label)))
		);

		for node in document.descendants().filter(Node::is_element) {
			for attribute in node.attributes().filter(|attribute| {
				matches!(attribute.name(), "style" | "fill" | "stroke" | "font-weight")
			}) {
				assert!(
					!attribute.value().contains("var("),
					"unresolved presentation: {attribute:?}"
				);
				assert!(!attribute.value().contains("color-mix("));
			}
		}
	}
}

#[test]
fn theme_resolution_preserves_label_text_and_xml_escaping() {
	let input = r#"<svg xmlns="http://www.w3.org/2000/svg" style="--_fg:var(--ondine-fg,#000);--font:&quot;A &amp; B&quot;;font-family:var(--font)"><text fill="var(--_fg)">var(--_fg) &amp; &lt;literal&gt;</text><path stroke="color-mix(in srgb,var(--ondine-surface-alt) 50%,var(--ondine-bg))"/></svg>"#;
	let svg = svg::desktop(input, DARK).expect("desktop SVG");
	let document = Document::parse(&svg).expect("escaping remains valid XML");
	let root = document.root_element();

	assert_eq!(root.attribute("style"), Some("font-family:\"A & B\""));

	let text = root.first_element_child().expect("text element");

	assert_eq!(text.text(), Some("var(--_fg) & <literal>"));
	assert_eq!(text.attribute("fill"), Some("#dee2ea"));

	let path = root.last_element_child().expect("path element");

	assert_eq!(path.attribute("stroke"), Some("#222933"));
}

#[test]
fn light_and_dark_diagrams_keep_the_same_geometry_and_authored_fills() {
	let source = "flowchart LR\nA[Request] --> B[Response]\nstyle A fill:#ff1234";
	let dark = mermaid::compile(source, DARK).expect("dark diagram");
	let light = mermaid::compile(source, LIGHT).expect("light diagram");
	let tokyo = mermaid::compile(
		source,
		mermaid::Palette { colors: [0x1a1b26, 0xc0caf5, 0xa9b1d6, 0xbb9af7], dark: true },
	)
	.expect("Tokyo Night diagram");

	assert_eq!((light.width, light.height), (dark.width, dark.height));
	assert_eq!((tokyo.width, tokyo.height), (dark.width, dark.height));
	assert!(tokyo.svg.contains("#c0caf5"));
	assert!(light.svg.contains("#252c39"));
	assert!(dark.svg.contains("#dee2ea"));

	for diagram in [light, dark, tokyo] {
		assert!(diagram.svg.contains("#ff1234"), "authored fills remain literal");
	}
}

#[test]
fn rectangle_corners_use_svg_geometry_and_keep_authored_overrides() {
	let input = r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="40" height="24" rx="2" style="rx:var(--ondine-radius,0);rx:8px;ry:3px;fill:var(--ondine-surface)"/></svg>"#;
	let svg = svg::desktop(input, DARK).expect("desktop corners");
	let document = Document::parse(&svg).expect("valid SVG");
	let rect = document.root_element().first_element_child().expect("rect");

	assert_eq!(rect.attribute("rx"), Some("8px"));
	assert_eq!(rect.attribute("ry"), Some("3px"));
	assert!(rect.attribute("style").is_some_and(|style| !style.contains("rx:")));
}

#[test]
fn authored_styles_remain_and_links_do_not_become_interactive_resources() {
	let rendered = mermaid::compile(
		"flowchart TD\nA --> B\nstyle A fill:#f00\nclick A \"https://example.test\"",
		DARK,
	)
	.expect("styled diagram");
	let document = Document::parse(&rendered.svg).expect("valid SVG");

	assert!(
		document
			.descendants()
			.any(|node| node.attributes().any(|attribute| attribute.value().contains("#f00")))
	);
	assert!(rendered.links.is_empty());
	assert!(
		!document
			.descendants()
			.any(|node| matches!(node.tag_name().name(), "a" | "image" | "script"))
	);
}

#[test]
fn invalid_and_excessive_diagrams_return_to_the_source_fallback() {
	for source in [
		"not a diagram".into(),
		"flowchart TD\nA[unclosed".into(),
		"x".repeat(50_001),
		format!("flowchart TD\n{}", "A --> B\n".repeat(513)),
	] {
		assert!(mermaid::compile(&source, DARK).is_err());
	}

	assert!(mermaid::canvas_fits(1_024., 1_024.));

	for (width, height) in
		[(0., 10.), (f64::NAN, 10.), (f64::INFINITY, 10.), (4_097., 1.), (2_048., 2_048.)]
	{
		assert!(!mermaid::canvas_fits(width, height));
	}
}

#[test]
fn rasterization_paints_the_label_inside_the_node() {
	let diagram = mermaid::compile("flowchart LR\nA[Forecast]", DARK).expect("flow chart");
	let blank = diagram.svg.replace("Forecast", "        ");
	let render = |svg: &str| nsh_core::svg::rasterize_scaled(svg.as_bytes(), 2.).expect("image");
	let labelled = render(&diagram.svg);
	let control = render(&blank);

	assert_eq!(control.size, labelled.size);
	assert!(control.pixels != labelled.pixels, "NSH dropped the text from the desktop image");
}

#[test]
fn recently_used_diagrams_survive_remounts_and_themes_are_independent() {
	let mut images = Images::default();
	let source = "flowchart LR\nA[Forecast]";
	let diagram = mermaid::prepare(source, DARK).expect("diagram");
	let bytes = diagram.bytes + source.len();

	images.insert(source.into(), DARK, Some(diagram.clone()));
	images.insert(source.into(), DARK, Some(diagram));

	assert_eq!(images.bytes, bytes);
	assert!(images.get(source, LIGHT).is_none());

	for index in 0..63 {
		images.insert(index.to_string().into(), LIGHT, None);
	}

	assert!(images.get(source, DARK).flatten().is_some());

	images.insert("another".into(), LIGHT, None);

	assert!(images.get("0", LIGHT).is_none());
	assert!(images.get(source, DARK).flatten().is_some());
	assert_eq!(images.entries.len(), 64);
}
