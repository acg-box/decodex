//! The window drains events on notification. Slow reads must never delay Stop or a new selection.
use std::{sync::Arc, time::Duration};

use SnapshotFailure::{Transport, Workspace};
use mpsc::{Sender, UnboundedReceiver};
use tokio::{
	sync::{Notify, mpsc},
	task::JoinSet,
	time,
};

use crate::service::{
	Command, Destination, Event, Publisher, mutation,
	view::{Source, View},
};
use decodex_protocol::{
	AgentAccountQuotaRecovery, AgentActionDto, AgentClient, AgentRequestResult, AgentSnapshotDto,
	AgentSnapshotResult, ClientFailure, ClientProfile,
};

/// A service can answer a read even when it cannot return the workspace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SnapshotFailure {
	Transport(ClientFailure),
	Workspace(WorkspaceIssue),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceIssue {
	Quota(AgentAccountQuotaRecovery),
	Unavailable,
	CapacityExceeded,
}

pub(crate) fn connection_error(failure: ClientFailure) -> String {
	match failure {
		ClientFailure::ServiceVersionMismatch =>
			"The app and service versions differ. Restart the service with the current app.".into(),
		ClientFailure::ProtocolDisconnected | ClientFailure::ProtocolTimeout =>
			"Could not reach the local service. Reconnecting…".into(),
		other => format!("Could not connect because {other}."),
	}
}

pub(super) async fn run(
	profile: ClientProfile,
	mut commands: UnboundedReceiver<Command>,
	events: Publisher,
) {
	let client = Arc::new(AgentClient::new(profile));
	let refresh = Arc::new(Notify::new());
	let (updates, mut snapshots) = mpsc::channel(1);
	let mut tasks = JoinSet::new();

	tasks.spawn(poll_snapshot(client.clone(), updates, refresh.clone()));

	let mut selected = None;
	let mut snapshot = None;
	let mut view: Option<View> = None;
	let mut previous_error = None;
	let mut force = false;

	loop {
		tokio::select! {
					Some(result) = snapshots.recv() => match result {
						Ok(next) => {
							previous_error = None;

							if snapshot.as_ref() != Some(&next) || force {
								// On this single-thread runtime new reads cannot run until we yield.
								// Discard the old live paint before making the new binding visible.
								if force || view.as_ref().zip(snapshot.as_ref())
									.is_none_or(|(view, previous)| view.source.changed(previous, &next))
								{
									bind(&mut view, &client, &events, Some(&next), selected.as_ref(), force);
								}

								events.publish(Event::Snapshot(Box::new(next.clone())));

								snapshot = Some(next);
							}

							force = false;
						},
						Err(problem) => {
							// Keep already displayed history. Discard all authority to update it.
							snapshot = None;
							view = None;

							events.clear_output();

							if previous_error != Some(problem) || force {
								events.publish(Event::SnapshotFailed(problem));
							}

							previous_error = Some(problem);
							force = false;
						},
					},
					command = commands.recv() => match command {
						None => return,
						Some(Command::Select(work, generation)) => {
							selected = work.map(|work| (work, generation));

							bind(&mut view, &client, &events, snapshot.as_ref(), selected.as_ref(), true);
						},
						Some(Command::Refresh) => {
							force = true;

							refresh.notify_one();
						},
						Some(Command::Older(cursor)) => {
							if let Some(view) = &view {
								view.older(cursor);
							}
						},
						Some(Command::Request(event_id)) => {
							let client = client.clone();
							let events = events.clone();

							tasks.spawn(async move {
								let result = client.request(event_id).await
									.unwrap_or(AgentRequestResult::Unavailable);

								events.publish(Event::Request { event_id, result: Box::new(result) });
							});
						},
						Some(Command::Check(receipt, key)) => {
							let client = client.clone();
							let events = events.clone();

							tasks.spawn(async move {
								let id = key.as_str().to_owned();
								let work = receipt.confirmed(&client, key).await.map(|w| w.as_str().to_owned());

								events.publish(Event::Checked { key: id, work });
							});
						},
						Some(Command::Execute(action, key, target)) => {
							let current = match command_snapshot(snapshot.as_ref(), &action, target) {
		   Ok(current) => current,
		   Err(message) => {
			   events.publish(Event::Rejected { key: key.as_str().to_owned(), message: message.into() });

			   continue;
		   },
		};
		let receipt = mutation::Receipt::capture(&action, &key, current);
							let client = client.clone();
							let events = events.clone();
							let refresh = refresh.clone();

							tasks.spawn(async move {
								events.publish(mutation::execute(&client, *action, key, receipt).await);
								refresh.notify_one();
							});
						},
					},
					Some(result) = tasks.join_next() => {
						if result.is_err() {
							events.publish(Event::Error("The connection stopped. Check recent activity before retrying.".into()));

							return;
						}
					}
				}
	}
}

fn command_snapshot<'a>(
	snapshot: Option<&'a AgentSnapshotDto>,
	action: &AgentActionDto,
	target: Option<Destination>,
) -> Result<&'a AgentSnapshotDto, &'static str> {
	let current = snapshot
		.filter(|s| !s.connection_initializing)
		.ok_or("The workspace is offline or still connecting. Try again when it is ready.")?;

	if target.is_some_and(|expected| !expected.matches(action, current)) {
		return Err("The conversation changed. Check the original conversation before sending.");
	}

	Ok(current)
}

fn bind(
	view: &mut Option<View>,
	client: &Arc<AgentClient>,
	events: &Publisher,
	snapshot: Option<&AgentSnapshotDto>,
	selected: Option<&(String, u64)>,
	force: bool,
) {
	let source = snapshot.and_then(|snapshot| {
		let (work, generation) = selected?;

		Source::from_snapshot(snapshot, work, *generation)
	});

	match source {
		Some((source, active)) if view.as_ref().is_some_and(|v| v.source == source) =>
			if let Some(v) = view {
				v.refresh(active, force);
			},
		_ => {
			// Drop cancels all reads for the old runtime, including output observation.
			*view = None;

			events.clear_output();

			*view = source.map(|(source, active)| View::open(source, active, client, events));
		},
	}
}

async fn poll_snapshot(
	client: Arc<AgentClient>,
	updates: Sender<Result<AgentSnapshotDto, SnapshotFailure>>,
	refresh: Arc<Notify>,
) {
	loop {
		let result = match client.query().await {
			Ok(AgentSnapshotResult::Available(snapshot)) => Ok(*snapshot),
			Ok(AgentSnapshotResult::AccountQuotaRecovery(reason)) =>
				Err(Workspace(WorkspaceIssue::Quota(reason))),
			Ok(AgentSnapshotResult::Unavailable) => Err(Workspace(WorkspaceIssue::Unavailable)),
			Ok(AgentSnapshotResult::CapacityExceeded { .. }) =>
				Err(Workspace(WorkspaceIssue::CapacityExceeded)),
			Err(failure) => Err(Transport(failure)),
		};
		let delay = if result.is_err() { 3 } else { 1 };

		if updates.send(result).await.is_err() {
			return;
		}

		tokio::select! {
			() = refresh.notified() => {},
			() = time::sleep(Duration::from_secs(delay)) => {},
		}
	}
}
