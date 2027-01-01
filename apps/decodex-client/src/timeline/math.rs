//! Preserve display geometry and the per-expression budget while NSH owns TeX layout and copy.
use nsh_base::text_view::{Block, CodeBlock, Inline, MarkdownPlugin, ParseContext, mdast::Node};

const MAX_MATH_BYTES: usize = 4_096;

pub(super) struct ReplyMath;
impl MarkdownPlugin for ReplyMath {
	fn name(&self) -> &'static str {
		"Decodex reply formulas"
	}

	fn block(&self, node: &Node, cx: &mut ParseContext<'_>) -> Option<Block> {
		match node {
			// Markdown reads a one-line double-dollar expression as inline math. When the
			// expression fills the paragraph it needs a centered, horizontally scrollable block.
			Node::Paragraph(paragraph) => {
				let [child @ Node::InlineMath(math)] = paragraph.children.as_slice() else {
					return None;
				};
				let raw = cx.node_source(child)?;

				if !raw.starts_with("$$") || !raw.ends_with("$$") {
					return None;
				}

				Some(if math.value.len() >= MAX_MATH_BYTES {
					Block::paragraph(vec![Inline::text(raw)])
				} else {
					Block::Math { tex: math.value.clone() }
				})
			},
			Node::Math(math) => {
				let raw = cx.node_source(node)?;
				let closed = raw.trim_end().strip_prefix("$$")?.strip_suffix("$$");
				// A growing display may have no closer yet. Markdown also treats any TeX
				// on the opening line as fence metadata and otherwise drops it.
				let Some(body) = closed else {
					return Some(Block::paragraph(vec![Inline::text(raw)]));
				};

				if math.value.len() >= MAX_MATH_BYTES || body.trim().len() >= MAX_MATH_BYTES {
					return Some(Block::paragraph(vec![Inline::text(raw)]));
				}

				math.meta.as_ref().map(|_| Block::Math { tex: body.trim().into() })
			},
			Node::Code(code)
				if code.lang.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("math"))
					&& code.value.len() >= MAX_MATH_BYTES =>
			{
				let mut literal = CodeBlock::new(code.lang.clone(), code.value.clone());

				literal.meta.clone_from(&code.meta);

				Some(Block::CodeBlock(literal))
			},
			_ => None,
		}
	}

	fn inline(&self, node: &Node, cx: &mut ParseContext<'_>) -> Option<Inline> {
		let Node::InlineMath(math) = node else {
			return None;
		};
		let raw = cx.node_source(node)?;
		// Shell variables and prices can have two matching dollars in ordinary prose.
		let value = math.value.as_str();
		let prose = raw.starts_with('$')
			&& !raw.starts_with("$$")
			&& (value.starts_with(['(', '{'])
				|| node
					.position()
					.and_then(|p| cx.source().get(p.end.offset..))
					.is_some_and(|tail| tail.starts_with(char::is_alphanumeric))
				|| (value.len() > 1 && value.bytes().all(|b| b.is_ascii_uppercase()))
				|| (value != "0"
					&& value.starts_with(|c: char| c.is_ascii_digit())
					&& !value.contains(['\\', '^', '_', '=', '+', '-', '*', '/', '<', '>'])));

		(value.len() >= MAX_MATH_BYTES || prose).then(|| Inline::text(raw))
	}
}

#[cfg(test)]
mod tests {
	use nsh_base::text_view::{MarkdownOptions, Parser};
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		platform::Os,
		prelude::{self, Environment, IntoElement, component},
	};

	use crate::{
		timeline,
		timeline::math::{Block, Inline, MAX_MATH_BYTES, ReplyMath},
	};

	#[test]
	fn a_standalone_equation_gets_display_layout_without_splitting_inline_prose() {
		let parser = Parser::new().plugin(ReplyMath);
		let tex = r"\frac{a+b}{c+d}";

		for display in [format!("$${tex}$$"), format!("$$\n{tex}\n$$"), format!("\\[{tex}\\]")] {
			assert_eq!(
				parser.markdown(&display).blocks,
				vec![Block::Math { tex: tex.into() }],
				"{display}"
			);
		}

		let inline = parser.markdown("Before $$x$$ and $0$.");

		assert!(matches!(&inline.blocks[..], [Block::Paragraph {content,..}]
            if content.iter().filter(|part| matches!(part, Inline::Math{..})).count() == 2));
	}

	#[test]
	fn streamed_display_keeps_its_opening_line_until_the_expression_is_complete() {
		let parser = Parser::new()
			.plugin(ReplyMath)
			.options(MarkdownOptions { streaming: true, ..Default::default() });

		for source in ["$$", "$$x^2", "$$\nx^2", "$$\nx^2\n$"] {
			assert_eq!(
				parser.markdown(source).blocks,
				vec![Block::paragraph(vec![Inline::text(source)])]
			);
		}
		for source in ["$$x^2\n$$", "$$\nx^2\n$$"] {
			assert_eq!(parser.markdown(source).blocks, vec![Block::Math { tex: "x^2".into() }]);
		}
	}

	#[test]
	fn oversized_formulas_remain_literal_and_leave_the_next_formula_available() {
		let parser = Parser::new().plugin(ReplyMath);
		let body = "α".repeat(MAX_MATH_BYTES / 2);

		for display in [format!("${body}$"), format!("$${body}$$"), format!("$$\n{body}\n$$")] {
			let document = parser.markdown(&format!("{display}\n\n$$x^2$$"));

			assert_eq!(
				document.blocks,
				vec![
					Block::paragraph(vec![Inline::text(display)]),
					Block::Math { tex: "x^2".into() }
				]
			);
		}

		let fenced = parser.markdown(&format!("```math\n{body}\n```"));

		assert!(matches!(&fenced.blocks[..], [Block::CodeBlock(code)] if code.code == body));
	}

	#[test]
	fn formulas_inside_code_and_price_or_shell_text_remain_literal() {
		let parser = Parser::new().plugin(ReplyMath);

		for source in ["$HOME$", "$100$", "$x$abc", "It costs $5 and $10."] {
			assert_eq!(
				parser.markdown(source).blocks,
				vec![Block::paragraph(vec![Inline::text(source)])]
			);
		}

		let code = parser.markdown("```sh\necho '$x^2$'\n```");

		assert!(
			matches!(&code.blocks[..], [Block::CodeBlock(code)] if code.code == "echo '$x^2$'")
		);
	}

	#[component]
	fn MathReply() -> impl IntoElement {
		timeline::response(
			r"Inline $\alpha^2$ and `$x^2$`.

$$\frac{a+b}{c+d}$$

\[\begin{pmatrix}a&b\\c&d\end{pmatrix}\]

$$\unknown{x}$$",
		)
	}

	#[test]
	fn native_reply_draws_formulas_and_keeps_their_tex_for_assistive_technology() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(210.), prelude::px(420.)));

		core.set_environment(Environment { os: Os::MacOs, ..Default::default() });
		core.mount_root(&Root::of::<MathReply>());

		let batch = core.commit().expect("mounted formula reply");
		let drawings = batch
			.items
			.iter()
			.filter(
				|item| matches!(item, MountItem::Canvas { drawing, .. } if !drawing.ops.is_empty()),
			)
			.count();

		assert_eq!(drawings, 3);

		let labeled = |tex: &str| {
			batch.items.iter().any(|item| {
				matches!(item, MountItem::ViewProps {props, ..}
                    if props.accessibility.label.as_deref() == Some(tex))
			})
		};

		assert!(labeled(r"\alpha^2"));
		assert!(labeled(r"\frac{a+b}{c+d}"));
		assert!(labeled(r"\begin{pmatrix}a&b\\c&d\end{pmatrix}"));
		assert!(batch.items.iter().any(|item| {
			matches!(item, MountItem::Text {text, ..} if text.text == r"\unknown{x}")
		}));
	}
}
