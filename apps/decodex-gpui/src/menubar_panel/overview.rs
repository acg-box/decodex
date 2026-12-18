use std::{
	collections::{BTreeMap, HashSet},
	mem,
	time::Instant,
};

use gpui::{RenderOnce, StyleRefinement};

use crate::shell::{
	account_activity,
	menubar_panel::{
		self, AnyElement, App, Cell, Context, InteractiveElement, IntoElement, MenuColors,
		ParentElement, Pixels, Rc, Render, Shell, Styled, Window, metrics, ui_theme, usage_chart,
	},
};
use decodex_protocol::{
	AccountProfileDailyUsageDto, AccountProfileDto, ClientProfile, EntityId, EntityRevision,
};

#[cfg(test)]
thread_local! { static RENDERS: Cell<usize> = const { Cell::new(0) }; }

#[derive(Default)]
pub(super) struct Cache {
	profile: Option<ClientProfile>,
	roster: HashSet<EntityId>,
	sources: Vec<(EntityId, EntityRevision, Instant)>,
	data: Option<Rc<Summary>>,
}
impl Cache {
	pub(super) fn summary(
		&mut self,
		shell: &Shell,
		colors: MenuColors,
		cache: bool,
	) -> Option<AnyElement> {
		let accounts = &shell.accounts.accounts;

		if self.profile != shell.reset_cards.profile
			|| self.roster.len() != accounts.len()
			|| accounts.iter().any(|account| !self.roster.contains(&account.account_id))
		{
			self.profile = shell.reset_cards.profile.clone();
			self.roster = accounts.iter().map(|account| account.account_id.clone()).collect();

			self.sources.clear();

			self.data = None;
		}
		if accounts.is_empty() {
			return Some(render_overview(
				&[],
				Some(usage_chart::empty(colors).into_any_element()),
				MenuColors { secondary: colors.primary.opacity(0.64), ..colors },
			));
		}
		// Keep the full aggregate while refreshing the same pool. Publishing
		// partial totals would also shrink the menu while account activity reloads.
		if accounts.iter().all(|account| {
			shell.account_activity.get(&account.account_id).is_some_and(|a| a.usage_loaded(account))
		}) {
			let current = profiles(shell).map(|(p, at)| (&p.account_id, p.account_revision, at));

			if !self.sources.iter().map(|(id, rev, at)| (id, *rev, *at)).eq(current) {
				self.sources = profiles(shell)
					.map(|(p, at)| (p.account_id.clone(), p.account_revision, at))
					.collect();

				let data = aggregate(profiles(shell).map(|(p, _)| p)).and_then(|combined| {
					let metrics = account_activity::metrics(&combined);
					let chart = usage_chart::Series::new(&combined.daily_usage);

					(!metrics.is_empty() || chart.is_some()).then_some(Summary { metrics, chart })
				});

				if self.data.as_deref() != data.as_ref() {
					self.data = data.map(Rc::new);
				}
			}
		}

		self.data.as_ref().map(|data| Slot { data: data.clone(), colors, cache }.into_any_element())
	}
}

#[derive(PartialEq)]
struct Summary {
	metrics: Vec<(&'static str, String)>,
	chart: Option<usage_chart::Series>,
}
impl Summary {
	fn render(&self, colors: MenuColors) -> AnyElement {
		render_overview(
			&self.metrics,
			self.chart
				.as_ref()
				.map(|chart| chart.render(colors, "menu-overview-usage").into_any_element()),
			colors,
		)
	}
}

#[derive(IntoElement)]
struct Slot {
	data: Rc<Summary>,
	colors: MenuColors,
	cache: bool,
}
impl RenderOnce for Slot {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let scheme = ui_theme::ColorScheme::current();
		let view = window.use_keyed_state("menu-overview-content", cx, |_, _| Overview {
			data: self.data.clone(),
			colors: self.colors,
			scheme,
			height: Rc::default(),
		});
		let previous = view.read(cx);

		if !Rc::ptr_eq(&previous.data, &self.data)
			|| previous.colors.primary != self.colors.primary
			|| previous.colors.secondary != self.colors.secondary
			|| previous.scheme != scheme
		{
			view.update(cx, |overview, cx| {
				overview.data = self.data;
				overview.colors = self.colors;
				overview.scheme = scheme;

				overview.height.set(None);
				cx.notify();
			});
		}
		// A cached GPUI scene cannot replay accessibility nodes or inherit a
		// changing modal opacity. The fixed-width menu measures its height from
		// the current activity text before reusing its scene and bar hitboxes.
		if self.cache
			&& !window.is_a11y_active()
			&& let Some(height) = view.read(cx).height.get()
		{
			return view
				.cached(StyleRefinement::default().w_full().h(height).flex_none())
				.into_any_element();
		}

		view.into_any_element()
	}
}

struct Overview {
	data: Rc<Summary>,
	colors: MenuColors,
	scheme: ui_theme::ColorScheme,
	height: Rc<Cell<Option<Pixels>>>,
}
impl Render for Overview {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		#[cfg(test)]
		RENDERS.update(|n| n + 1);

		let height = self.height.clone();

		menubar_panel::column()
			.w_full()
			.flex_none()
			.child(self.data.render(self.colors))
			.on_children_prepainted(move |children, _, _| {
				if let Some(bounds) = children.first() {
					height.set(Some(bounds.size.height));
				}
			})
	}
}

fn aggregate<'a>(
	mut profiles: impl Iterator<Item = &'a AccountProfileDto>,
) -> Option<AccountProfileDto> {
	let mut combined = profiles.next()?.clone();
	let mut days = BTreeMap::new();

	for day in mem::take(&mut combined.daily_usage) {
		days.insert(day.start_date.as_str().to_owned(), day);
	}
	for profile in profiles {
		if let Some(value) = profile.lifetime_tokens {
			combined.lifetime_tokens =
				Some(combined.lifetime_tokens.unwrap_or(0).saturating_add(value));
		}

		combined.peak_daily_tokens = combined.peak_daily_tokens.max(profile.peak_daily_tokens);
		combined.longest_task_seconds =
			combined.longest_task_seconds.max(profile.longest_task_seconds);
		combined.longest_streak_days =
			combined.longest_streak_days.max(profile.longest_streak_days);
		combined.current_streak_days =
			combined.current_streak_days.max(profile.current_streak_days);

		for day in &profile.daily_usage {
			days.entry(day.start_date.as_str().to_owned())
				.and_modify(|d: &mut AccountProfileDailyUsageDto| {
					d.tokens = d.tokens.saturating_add(day.tokens)
				})
				.or_insert_with(|| day.clone());
		}
	}

	combined.daily_usage = days.into_values().collect();

	Some(combined)
}

fn profiles(shell: &Shell) -> impl Iterator<Item = (&AccountProfileDto, Instant)> {
	shell
		.accounts
		.accounts
		.iter()
		.filter_map(|account| shell.account_activity.get(&account.account_id)?.usage())
}

fn render_overview(
	metrics: &[(&'static str, String)],
	chart: Option<AnyElement>,
	colors: MenuColors,
) -> AnyElement {
	let metrics = ["Total tokens", "Daily peak", "Streak", "Longest task"].map(|name| {
		metrics
			.iter()
			.find(|(label, _)| *label == name)
			.cloned()
			.unwrap_or_else(|| (name, "—".into()))
	});

	menubar_panel::column()
		.gap(gpui::px(4.))
		.px(gpui::px(2.))
		.child(metrics::grid(&metrics, colors).debug_selector(|| "menu-overview-metrics".into()))
		.children(chart)
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use crate::{
		client_lifecycle::ConnectionView,
		shell::menubar_panel::{
			MenuBarPanel,
			overview::{RENDERS, Rc, Shell},
		},
		ui_frame,
	};
	use decodex_protocol::AccountProfileResult;

	#[gpui::test]
	fn overview_reuses_bars_with_live_hints_and_refreshes_changed_activity(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, main) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(main, |s, _| {
			s.menu_accounts.visible = true;

			s.visual_accounts_and_health();
		});

		let (panel, window) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));

		for _ in 0..3 {
			window.update(ui_frame::draw_current_frame);
		}

		let chart = window.debug_bounds("menu-overview-usage").expect("activity chart");
		let builds = RENDERS.get();
		let data = panel.read_with(window, |p, _| p.overview.data.clone().unwrap());

		for _ in 0..3 {
			panel.update(window, |_, cx| cx.notify());
			window.update(ui_frame::draw_current_frame);
		}

		assert!(builds > 0);
		assert_eq!(builds, RENDERS.get(), "parent renders reuse the metrics and bars");
		assert_eq!(window.debug_bounds("menu-overview-usage"), Some(chart));

		let last =
			gpui::point(chart.right() - chart.size.width / 72., chart.bottom() - gpui::px(2.));

		window.simulate_mouse_move(last, None, Default::default());
		window.run_until_parked();
		window.executor().advance_clock(Duration::from_millis(500));
		window.run_until_parked();
		window.update(ui_frame::draw_current_frame);

		assert!(
			window.debug_bounds("hover-hint-surface").is_some(),
			"cached bars retain their original hover targets"
		);

		shell.update(window, |s, cx| {
			let id = s.accounts.accounts[0].account_id.clone();
			let activity = s.account_activity.get_mut(&id).unwrap();
			let Some(AccountProfileResult::Current(profile)) = &mut activity.snapshot.result else {
				panic!("current fixture")
			};

			profile.lifetime_tokens = Some(2_000_000_000);
			activity.captured_at += Duration::from_secs(1);

			cx.notify();
		});

		window.update(ui_frame::draw_current_frame);

		panel.read_with(window, |p, _| {
			let current = p.overview.data.as_ref().unwrap();

			assert!(!Rc::ptr_eq(&data, current));
			assert_ne!(data.metrics, current.metrics);
		});

		assert!(RENDERS.get() > builds);
	}

	#[gpui::test]
	fn overview_stays_in_place_while_the_same_pool_reloads(cx: &mut gpui::TestAppContext) {
		let (shell, main) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(main, |s, _| {
			s.menu_accounts.visible = true;

			s.visual_accounts_and_health();
		});

		let (panel, window) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));

		window.update(ui_frame::draw_current_frame);

		let before = window.debug_bounds("menu-overview-usage").expect("complete usage chart");
		let complete = panel.read_with(window, |p, _| p.overview.data.clone().unwrap());

		shell.update(window, |s, cx| {
			let row = &mut s.accounts.accounts[1];

			row.account_revision.0 += 1;

			s.account_activity.remove(&row.account_id);
			cx.notify();
		});

		window.update(ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(300));
		window.update(ui_frame::draw_current_frame);

		assert_eq!(window.debug_bounds("menu-overview-usage"), Some(before));

		panel.read_with(window, |p, _| {
			assert!(Rc::ptr_eq(&complete, p.overview.data.as_ref().unwrap()));
		});
		shell.update(window, |s, cx| {
			s.accounts.accounts.remove(0);
			cx.notify();
		});
		window.update(ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(300));
		window.update(ui_frame::draw_current_frame);

		assert!(window.debug_bounds("menu-overview-usage").is_none());

		panel.read_with(window, |p, _| assert!(p.overview.data.is_none()));
	}
}
