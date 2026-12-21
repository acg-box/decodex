//! Selection reveals the whole ownership branch.
use super::{BTreeMap, BTreeSet, Graph};
pub(super) fn focus(graph: &Graph, picked: Option<&str>) -> BTreeMap<String, f32> {
	let mut result = BTreeMap::new();
	let Some(picked) = picked else {
		return result;
	};
	let depths = descendants(graph, picked);

	for edge in graph.edges.iter().filter(|edge| edge.kind.hierarchy()) {
		if let Some(depth) = depths.get(&edge.from) {
			result.insert(edge.id.clone(), if *depth == 0 { 0.84 } else { 0.58 });
		}
	}

	let mut ancestors = BTreeSet::from([picked.to_owned()]);
	let mut queue = vec![picked.to_owned()];

	while let Some(child) = queue.pop() {
		for edge in graph.edges.iter().filter(|edge| edge.kind.hierarchy() && edge.to == child) {
			result.entry(edge.id.clone()).or_insert(0.34);

			if ancestors.insert(edge.from.clone()) {
				queue.push(edge.from.clone());
			}
		}
	}

	result
}

pub(super) fn descendants(graph: &Graph, picked: &str) -> BTreeMap<String, usize> {
	let mut depths = BTreeMap::from([(picked.to_owned(), 0_usize)]);
	let mut queue = vec![picked.to_owned()];

	while let Some(parent) = queue.pop() {
		let depth = depths[&parent];

		for edge in graph.edges.iter().filter(|edge| edge.kind.hierarchy() && edge.from == parent) {
			if !depths.contains_key(&edge.to) {
				depths.insert(edge.to.clone(), depth + 1);
				queue.push(edge.to.clone());
			}
		}
	}

	depths
}
