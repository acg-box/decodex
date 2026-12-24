//! Keep NSH on its native frame clock. On macOS the yield in Crossbeam 0.5.17's
//! unbounded receive backoff can last longer than a frame under CPU contention.
//! Select parks on the same channel without that backoff. Retire this patch when
//! NSH's engine or Crossbeam waits without yielding on an empty inbox.

#[cfg(not(target_os = "macos"))] pub use upstream::*;

#[cfg(target_os = "macos")] pub use macos::*;

#[cfg(target_os = "macos")]
mod macos {
	use std::{ops::Deref, time::Instant};

	use upstream::Select;
	pub use upstream::{RecvError, RecvTimeoutError, SendError, Sender};

	/// The unbounded channel that NSH uses between the engine and AppKit.
	pub fn unbounded<T>() -> (Sender<T>, Receiver<T>) {
		let (tx, rx) = upstream::unbounded();
		(tx, Receiver(rx))
	}

	/// Only the blocking waits differ. Forward nonblocking reads and queue queries.
	pub struct Receiver<T>(upstream::Receiver<T>);

	impl<T> Clone for Receiver<T> {
		fn clone(&self) -> Self {
			Self(self.0.clone())
		}
	}

	impl<T> Deref for Receiver<T> {
		type Target = upstream::Receiver<T>;

		fn deref(&self) -> &Self::Target {
			&self.0
		}
	}

	impl<T> Receiver<T> {
		fn incoming(&self) -> Select<'_> {
			let mut select = Select::new_biased();
			select.recv(&self.0);
			select
		}

		/// Wait for one message or disconnection.
		pub fn recv(&self) -> Result<T, RecvError> {
			self.incoming().select().recv(&self.0)
		}

		/// Process queued work before the engine handles an expired timer.
		pub fn recv_deadline(&self, deadline: Instant) -> Result<T, RecvTimeoutError> {
			self.incoming()
				.select_deadline(deadline)
				.map_err(|_| RecvTimeoutError::Timeout)?
				.recv(&self.0)
				.map_err(|_| RecvTimeoutError::Disconnected)
		}
	}
}
