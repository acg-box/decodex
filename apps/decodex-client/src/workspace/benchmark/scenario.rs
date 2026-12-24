//! The benchmark workload and measurement boundaries are independent of the UI toolkit.
use std::{
	io::Error,
	mem::MaybeUninit,
	process,
	sync::mpsc::SyncSender,
	thread,
	time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use libc::{RUSAGE_INFO_V4, RUSAGE_SELF, rusage, rusage_info_v4, timeval};
use serde::Serialize;
use tokio::sync::mpsc::{self, Sender};

pub(super) const UPDATES: u32 = 240;

const TIMEOUT: Duration = Duration::from_secs(8);
const STRIDE: u32 = 17;
const EDITS: u32 = 96;
const TOGGLES: u32 = 6;

pub(super) enum Step {
	Ready,
	NewChat,
	Open(&'static str),
	Entries,
	Position,
	Scroll(u32),
	Draft(String),
	Sidebar,
	Dock,
}

pub(super) struct Request {
	pub step: Step,
	pub reply: SyncSender<i64>,
}

pub(super) struct Usage {
	pub(super) at: Instant,
	cpu_us: i64,
	footprint: u64,
	peak: u64,
}
impl Usage {
	pub(super) fn read() -> Result<Self, String> {
		let mut r = MaybeUninit::<rusage>::uninit();
		let mut info = MaybeUninit::<rusage_info_v4>::uninit();
		// SAFETY: The buffers match the requested flavor and are read only on success.
		let (r, info) = unsafe {
			if libc::getrusage(RUSAGE_SELF, r.as_mut_ptr()) != 0
				|| libc::proc_pid_rusage(libc::getpid(), RUSAGE_INFO_V4, info.as_mut_ptr().cast())
					!= 0
			{
				return Err(Error::last_os_error().to_string());
			}

			(r.assume_init(), info.assume_init())
		};
		let micros = |v: timeval| v.tv_sec * 1_000_000 + i64::from(v.tv_usec);

		Ok(Self {
			at: Instant::now(),
			cpu_us: micros(r.ru_utime) + micros(r.ru_stime),
			footprint: info.ri_phys_footprint,
			// XNU reads the lifetime peak before the current footprint. A new
			// allocation between those reads is also an observed high-water mark.
			peak: info.ri_lifetime_max_phys_footprint.max(info.ri_phys_footprint),
		})
	}

	pub(super) fn finish(self) -> Result<Phase, String> {
		let end = Self::read()?;

		Ok(Phase {
			wall_us: (end.at - self.at).as_micros() as u64,
			cpu_us: end.cpu_us - self.cpu_us,
			footprint_bytes: end.footprint,
			peak_bytes: end.peak,
		})
	}
}

#[derive(Serialize)]
pub(super) struct Phase {
	pub(super) wall_us: u64,
	pub(super) cpu_us: i64,
	pub(super) footprint_bytes: u64,
	pub(super) peak_bytes: u64,
}

#[derive(Serialize)]
struct Run {
	ready_unix_us: u64,
	tasks: i64,
	entries: i64,
	idle: Phase,
	history: Phase,
	reading: Phase,
	scroll: Phase,
	scroll_lag_us: Vec<u64>,
	draft: Phase,
	sidebar: Phase,
	dock: Phase,
	live: Phase,
	graph: Phase,
}

struct Driver {
	send: Sender<Request>,
	reply: SyncSender<i64>,
	receive: std::sync::mpsc::Receiver<i64>,
}
impl Driver {
	fn step(&self, step: Step) -> Result<i64, String> {
		self.send
			.blocking_send(Request { step, reply: self.reply.clone() })
			.map_err(|_| "The workspace closed.")?;

		self.receive.recv_timeout(TIMEOUT).map_err(|_| "The workspace did not respond.".into())
	}

	fn wait_for(&self, step: impl Fn() -> Step, expected: i64, name: &str) -> Result<i64, String> {
		let start = Instant::now();

		loop {
			let observed = self.step(step())?;

			if observed == expected {
				return Ok(observed);
			}
			if start.elapsed() >= TIMEOUT {
				return Err(format!(
					"Expected {expected} {name}. The workspace reported {observed}."
				));
			}

			pause(5);
		}
	}

	fn scroll(&self) -> Result<(Phase, Vec<u64>), String> {
		self.step(Step::Scroll(0))?;

		pause(460);

		self.wait_for(|| Step::Position, 0, "initial scroll offset")?;

		let mut lag = Vec::with_capacity(2 * UPDATES as usize);
		let measure = Usage::read()?;

		for forward in [true, false] {
			let start = Instant::now();

			for n in 1..=UPDATES {
				let due = start + Duration::from_secs_f64(f64::from(n - 1) / 60.);

				thread::sleep(due.saturating_duration_since(Instant::now()));

				let y = if forward { n } else { UPDATES - n };

				self.step(Step::Scroll(y * STRIDE))?;
				lag.push(due.elapsed().as_micros() as u64);
			}

			pause(450);

			let pos = self.step(Step::Position)?;

			if (forward && pos <= 0) || (!forward && pos != 0) {
				return Err(format!(
					"The transcript did not scroll to the expected position ({pos})."
				));
			}
		}

		Ok((measure.finish()?, lag))
	}

	fn draft(&self) -> Result<Phase, String> {
		let phrase = "Compare nearby stations. 明天的潮位有什么变化？ **Chart datum** ";
		let mut text = String::new();
		let measure = Usage::read()?;

		for (i, c) in phrase.chars().cycle().take(EDITS as usize).enumerate() {
			let due = measure.at + Duration::from_secs_f64(i as f64 / 24.);

			thread::sleep(due.saturating_duration_since(Instant::now()));

			text.push(c);

			if self.step(Step::Draft(text.clone()))? != text.len() as i64 {
				return Err("The editor did not accept the draft.".into());
			}
		}

		pause(450);

		let phase = measure.finish()?;

		self.step(Step::Draft(String::new()))?;

		pause(400);

		Ok(phase)
	}

	fn toggle(&self, action: impl Fn() -> Step) -> Result<Phase, String> {
		let measure = Usage::read()?;

		for i in 0..TOGGLES {
			if self.step(action())? != i64::from(i % 2 == 0) {
				return Err("A panel did not change state.".into());
			}

			pause(650);
		}

		measure.finish()
	}

	fn run(&self) -> Result<Run, String> {
		let tasks = self.wait_for(|| Step::Ready, 35, "workspace tasks")?;
		let ready_unix_us =
			SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_micros()
				as u64;

		self.step(Step::NewChat)?;

		pause(1_500);

		let idle = interval(5_000)?;
		let open = Usage::read()?;

		self.step(Step::Open("tides"))?;

		let entries = self.wait_for(|| Step::Entries, 303, "saved timeline entries")?;

		// A response alone does not prove that the list has laid out a scrolled viewport.
		while self.step(Step::Position)? <= 0 {
			if open.at.elapsed() >= TIMEOUT {
				return Err("The history viewport never reached the saved messages.".into());
			}

			pause(5);
		}

		let history = open.finish()?;
		let reading = interval(1_450)?;
		let (scroll, scroll_lag_us) = self.scroll()?;
		let draft = self.draft()?;
		let sidebar = self.toggle(|| Step::Sidebar)?;
		let dock = self.toggle(|| Step::Dock)?;

		self.step(Step::Open("lisbon"))?;
		self.wait_for(|| Step::Entries, 4, "live timeline entries")?;

		pause(1_200);

		let live = interval(3_500)?;

		if self.step(Step::Dock)? != 1 {
			return Err("The live graph did not open.".into());
		}

		pause(1_100);

		let graph = interval(3_500)?;

		Ok(Run {
			ready_unix_us,
			tasks,
			entries,
			idle,
			history,
			reading,
			scroll,
			scroll_lag_us,
			draft,
			sidebar,
			dock,
			live,
			graph,
		})
	}
}

/// Only one command can be outstanding. A blocked UI must not queue a burst of future inputs.
pub(super) fn start() -> mpsc::Receiver<Request> {
	let (send, requests) = mpsc::channel(1);
	let (reply, receive) = std::sync::mpsc::sync_channel(1);

	thread::spawn(move || {
		let driver = Driver { send, reply, receive };

		match driver.run() {
			Ok(run) => println!("BENCHMARK {}", serde_json::json!(run)),
			Err(error) => {
				eprintln!("Desktop benchmark failed. {error}");

				process::exit(1);
			},
		}

		drop(driver);
	});

	requests
}

fn pause(ms: u64) {
	thread::sleep(Duration::from_millis(ms));
}

fn interval(ms: u64) -> Result<Phase, String> {
	let start = Usage::read()?;

	pause(ms);

	start.finish()
}
