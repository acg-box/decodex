//! Selection reveals the whole ownership branch.
use crate::work::relations::{BTreeSet, Graph};

pub(super) fn focus<'a>(graph: &'a Graph, picked: Option<&str>) -> BTreeSet<&'a str> {
	let Some(picked) = picked else { return BTreeSet::new() };
	let members = descendants(graph, picked);
	let mut result = BTreeSet::new();

	for edge in graph.edges.iter().filter(|edge| edge.kind.hierarchy()) {
		if members.contains(edge.from.as_str()) {
			result.insert(edge.id.as_str());
		}
	}

	let mut ancestors = BTreeSet::from([picked]);
	let mut queue = vec![picked];

	while let Some(child) = queue.pop() {
		for edge in graph.edges.iter().filter(|edge| edge.kind.hierarchy() && edge.to == child) {
			result.insert(edge.id.as_str());

			if ancestors.insert(&edge.from) {
				queue.push(&edge.from);
			}
		}
	}

	result
}

pub(super) fn descendants<'a>(graph: &'a Graph, picked: &'a str) -> BTreeSet<&'a str> {
	let mut members = BTreeSet::from([picked]);
	let mut queue = vec![picked];

	while let Some(parent) = queue.pop() {
		for edge in graph.edges.iter().filter(|edge| edge.kind.hierarchy() && edge.from == parent) {
			if members.insert(&edge.to) {
				queue.push(&edge.to);
			}
		}
	}

	members
}
