//! Serialize service requests independently of microphone capture. Dropping
//! the UI session queues its terminal operation after any in-flight request.
use std::{
	future::Future,
	sync::mpsc::{self, Receiver, TryRecvError},
};

use nsh_core::prelude;
use tokio::sync::mpsc::Sender;

use decodex_protocol::ClientFailure;

pub(super) struct Exchange<Q, R> {
	requests: Sender<Q>,
	replies: Receiver<R>,
	pending: bool,
}
impl<Q, R> Exchange<Q, R>
where
	Q: Send + 'static,
	R: Send + 'static,
{
	pub(super) fn new<F>(terminate: Q, send: impl Fn(Q) -> F + Send + 'static) -> Self
	where
		F: Future<Output = Result<R, ClientFailure>> + Send + 'static,
	{
		let (requests, mut incoming) = tokio::sync::mpsc::channel(1);
		let (results, replies) = mpsc::sync_channel(1);

		prelude::spawn(crate::background(async move {
			while let Some(request) = incoming.recv().await {
				let Ok(response) = send(request).await else { break };

				if results.try_send(response).is_err() {
					break;
				}
			}

			drop(results);

			let _ = send(terminate).await;
		}));

		Self { requests, replies, pending: false }
	}

	pub(super) fn poll(&mut self) -> Result<Option<R>, ()> {
		match self.replies.try_recv() {
			Ok(reply) => {
				self.pending = false;

				Ok(Some(reply))
			},
			Err(TryRecvError::Empty) => Ok(None),
			Err(TryRecvError::Disconnected) => Err(()),
		}
	}

	pub(super) fn send(&mut self, next: impl FnOnce() -> Option<Q>) -> Result<(), ()> {
		if !self.pending
			&& let Some(request) = next()
		{
			self.requests.try_send(request).map_err(|_| ())?;

			self.pending = true;
		}

		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use crate::composer::voice::exchange::{Exchange, mpsc};

	#[test]
	fn a_pending_request_never_discards_queued_speech_or_audio() {
		let (requests, mut incoming) = tokio::sync::mpsc::channel(1);
		let (results, replies) = mpsc::sync_channel(1);
		let mut service = Exchange { requests, replies, pending: false };
		let mut queued = Some("speak");

		service.send(|| Some("start")).unwrap();

		assert_eq!(incoming.try_recv().unwrap(), "start");

		service.send(|| queued.take()).unwrap();

		assert_eq!(queued, Some("speak"));
		assert_eq!(service.poll().unwrap(), None);

		results.send("ready").unwrap();

		assert_eq!(service.poll().unwrap(), Some("ready"));

		service.send(|| queued.take()).unwrap();

		assert_eq!(incoming.try_recv().unwrap(), "speak");
		assert!(queued.is_none());

		drop(results);

		assert!(service.poll().is_err());
	}
}
