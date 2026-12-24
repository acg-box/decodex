//! Check the display channel contract for NSH's frame, timer and shutdown events.
#![allow(unused_crate_dependencies)]

use std::{
	thread,
	time::{Duration, Instant},
};

use crossbeam_channel::{RecvError, RecvTimeoutError};

#[test]
fn a_pending_frame_wins_over_an_expired_timer() {
	let (send, frames) = crossbeam_channel::unbounded();
	let deadline = Instant::now();

	assert_eq!(frames.recv_deadline(deadline), Err(RecvTimeoutError::Timeout));

	send.send(1).expect("queue first frame");
	send.send(2).expect("queue second frame");

	drop(send);

	assert_eq!(frames.recv_deadline(deadline), Ok(1));
	assert_eq!(frames.recv(), Ok(2));
	assert_eq!(frames.recv_deadline(deadline), Err(RecvTimeoutError::Disconnected));
	assert_eq!(frames.recv(), Err(RecvError));
}

#[test]
fn another_receiver_can_drain_a_batch_after_a_timeout() {
	struct Frame(u32);

	let (send, frames) = crossbeam_channel::unbounded();
	let batch = frames.clone();
	let deadline = Instant::now() + Duration::from_millis(1);

	assert!(matches!(frames.recv_deadline(deadline), Err(RecvTimeoutError::Timeout)));
	assert!(Instant::now() >= deadline);

	thread::scope(|scope| {
		scope.spawn(move || {
			for index in 0..3 {
				send.send(Frame(index)).expect("send frame");
			}
		});

		let until = Instant::now() + Duration::from_secs(5);

		assert_eq!(frames.recv_deadline(until).expect("receive frame").0, 0);
		assert_eq!(batch.recv().expect("receive next frame").0, 1);
	});

	assert_eq!(frames.try_recv().expect("drain last frame").0, 2);
	assert!(batch.is_empty());
}
