//! Required inputs form a DAG. Keep disconnected chains together, preserve the
//! list's order between chains and center parallel work between its neighbors.
use std::{
	collections::{HashMap, VecDeque},
	mem,
};

use crate::work::overview::flow::{InputState, WorkMap};

pub(in crate::work::overview) struct Plan {
	pub chains: Vec<Vec<Vec<usize>>>,
	pub singles: Vec<usize>,
	pub edges: Vec<(usize, usize)>,
}

pub(in crate::work::overview) fn plan(map: &WorkMap) -> Plan {
	let index =
		map.page.works.iter().enumerate().map(|(i, w)| (&w.id, i)).collect::<HashMap<_, _>>();
	let pairs = map
		.links
		.iter()
		.filter(|edge| edge.state != InputState::Reference)
		.filter_map(|e| Some((*index.get(&e.input_work_id)?, *index.get(&e.work_id)?)))
		.collect();

	order(index.len(), pairs)
}

fn order(count: usize, edges: Vec<(usize, usize)>) -> Plan {
	let mut inputs = vec![Vec::new(); count];
	let mut outputs = vec![Vec::new(); count];

	for &(from, to) in &edges {
		inputs[to].push(from);
		outputs[from].push(to);
	}

	let mut singles = vec![];
	let mut chains = vec![];
	let mut visited = vec![false; count];
	let mut pending = inputs.iter().map(Vec::len).collect::<Vec<_>>();
	let mut depth = vec![0; count];

	for root in 0..count {
		if visited[root] {
			continue;
		}
		if inputs[root].is_empty() && outputs[root].is_empty() {
			singles.push(root);

			continue;
		}

		let mut stack = vec![root];
		let mut members = vec![];
		let mut ready = VecDeque::new();

		while let Some(i) = stack.pop() {
			if mem::replace(&mut visited[i], true) {
				continue;
			}

			members.push(i);
			stack.extend(inputs[i].iter().chain(&outputs[i]));

			if inputs[i].is_empty() {
				ready.push_back(i);
			}
		}
		while let Some(i) = ready.pop_front() {
			for &next in &outputs[i] {
				depth[next] = depth[next].max(depth[i] + 1);
				pending[next] -= 1;

				if pending[next] == 0 {
					ready.push_back(next);
				}
			}
		}

		members.sort_unstable();

		let mut levels = Vec::new();

		for i in members {
			if levels.len() <= depth[i] {
				levels.resize_with(depth[i] + 1, Vec::new);
			}

			levels[depth[i]].push(i);
		}

		chains.push(levels);
	}

	Plan { chains, singles, edges }
}

#[cfg(test)]
mod tests {
	use crate::work::overview::flow::layout;

	#[test]
	fn each_outcome_has_one_place_even_when_two_paths_rejoin() {
		let plan = layout::order(9, vec![(2, 1), (2, 4), (4, 0), (1, 0), (2, 0), (6, 7), (3, 7)]);

		assert_eq!(plan.chains[0], [vec![2], vec![1, 4], vec![0]]);
		assert_eq!(plan.chains[1], [vec![3, 6], vec![7]]);
		assert_eq!(plan.singles, [5, 8]);
	}

	#[test]
	fn one_hundred_outcomes_fit_without_a_depth_limit() {
		let plan = layout::order(100, (1..100).map(|i| (i - 1, i)).collect());

		assert_eq!(plan.chains.len(), 1);
		assert_eq!(plan.chains[0].len(), 100);
		assert_eq!(plan.chains[0][99], [99]);
	}
}
