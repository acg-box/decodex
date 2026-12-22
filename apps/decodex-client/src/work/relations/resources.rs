//! Shared resources retain their native category and exact identity. An
//! association alone is not evidence that an agent read the document.
use super::{Edge, Graph, Kind, Node, data::Source};

pub(super) fn append(source: &Source, graph: &mut Graph) {
	if source.resources.is_empty() {
		return;
	}
	for (owner, items) in &source.resources {
		if !graph.nodes.iter().any(|n| n.key == *owner && n.row.is_some()) {
			continue;
		}
		for resource in items {
			let key = format!(
				"resource:{}",
				serde_json::to_string(&(&resource.attachment_type, &resource.identity_key))
					.expect("string pair")
			);
			let payload: serde_json::Value =
				serde_json::from_str(&resource.payload_json).unwrap_or_default();
			let title = payload["title"]
				.as_str()
				.or_else(|| payload["name"].as_str())
				.unwrap_or(&resource.identity_key);
			if !graph.nodes.iter().any(|n| n.key == key) {
				graph.nodes.push(Node {
					key: key.clone(),
					title: title.to_owned(),
					status: resource.attachment_type.clone(),
					assignment: String::new(),
					color: Kind::Resource.color(),
					row: None,
					activity: Default::default(),
					navigation: (0., 0.),
					size: (184., 48.),
					attachment: None,
					identity: None,
					speech: None,
					base_height: 48.,
					layout_height: 48.,
					x: 0.,
					y: 0.,
				});
			}
			let mut detail = format!(
				"{}\nType: {}\nIdentity: {}\nAssociation: {}\nRecorded at: {} (Unix seconds)",
				title,
				resource.attachment_type,
				resource.identity_key,
				resource.id,
				resource.created_at
			);
			if resource.payload_omitted {
				detail.push_str("\nSome metadata is unavailable.");
			}
			graph.edges.push(Edge {
				id: format!("attachment:{owner}:{}", resource.id),
				from: owner.clone(),
				to: key,
				kind: Kind::Resource,
				in_progress: false,
				color: Kind::Resource.color(),
				label: "Attached".into(),
				detail,
				source: None,
			});
		}
	}
	place_resources(graph);
}

fn place_resources(graph: &mut Graph) {
	let x = graph
		.nodes
		.iter()
		.filter(|n| !n.key.starts_with("resource:"))
		.map(|n| n.x + n.width())
		.fold(24., f32::max)
		+ 256.;
	let keys: Vec<_> = graph
		.nodes
		.iter()
		.filter(|n| n.key.starts_with("resource:"))
		.map(|n| n.key.clone())
		.collect();
	let mut cursor = 24_f32;

	for key in keys {
		let owners: Vec<_> = graph
			.edges
			.iter()
			.filter(|e| e.kind == Kind::Resource && e.to == key)
			.filter_map(|e| graph.nodes.iter().find(|n| n.key == e.from))
			.collect();
		let count = owners.len();
		let y =
			if count > 0 { owners.iter().map(|n| n.y).sum::<f32>() / count as f32 } else { cursor };
		let y = y.max(cursor);
		let node = graph.nodes.iter_mut().find(|n| n.key == key).expect("resource key");

		node.x = x;
		node.y = y;
		node.navigation = (x, y);

		if count > 1 {
			node.status = format!("{} ({} agents)", node.status, count);
		}

		cursor = y + node.height() + 76.;
	}
}
