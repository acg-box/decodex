"""Check the macOS benchmark contract without a display or a model account."""

from contextlib import nullcontext, redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import signal
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from scripts.macos import benchmark as bench


def sample(ready=100_000):
    phase = dict(wall_us=5_000_000, cpu_us=100_000, footprint_bytes=9 * bench.MIB, peak_bytes=10 * bench.MIB)
    return {
        "workspace_us": ready,
        "window": dict(width=1280, height=850, scale=2),
        "tasks": 35, "entries": 303,
        "scroll_lag_us": [16_667] * 24 + [16_666] * 456,
        **{phase_name: phase.copy() for phase_name in bench.PHASES},
    }


class DesktopBenchmarkTests(unittest.TestCase):
    def test_inactive_desktop_allows_history_but_cannot_start_a_measurement(self):
        state = json.dumps(dict(active=False, scale=2, refresh_hz=165))
        with patch.object(bench, "output", side_effect=[state, state, "test", "100", "test", "test", "test"]):
            with self.assertRaisesRegex(RuntimeError, "Unlock the Mac"):
                bench.environment()
            history = bench.environment(history=True)
        self.assertNotIn("active", history)
        self.assertEqual(history["refresh_hz"], 165)

    def test_display_assertion_ends_when_settings_change_or_the_app_times_out(self):
        host = dict(refresh_hz=165)
        with patch.object(bench, "environment") as probe, patch.object(subprocess, "Popen") as start:
            probe.side_effect = RuntimeError("locked")
            with self.assertRaisesRegex(RuntimeError, "locked"), bench.active_display(host):
                self.fail("The locked display entered the measurement.")
            start.assert_not_called()
            probe.side_effect = [host, host, dict(refresh_hz=60)]
            with self.assertRaisesRegex(RuntimeError, "settings changed"), bench.active_display(host) as check:
                check()
                check()
            start.assert_called_once_with(["/usr/bin/caffeinate", "-d", "-w", str(bench.os.getpid())])
            assertion = start.return_value.__enter__.return_value
            assertion.terminate.assert_called_once()
            probe.side_effect = [host, RuntimeError("locked")]
            with self.assertRaisesRegex(RuntimeError, "locked"), bench.active_display(host):
                raise subprocess.TimeoutExpired("client", 90)
            self.assertEqual(assertion.terminate.call_count, 2)

    def test_high_refresh_counts_component_updates_independently_of_surface_fps(self):
        trace = dict(wall_us=4_000_000, updates_us=list(range(0, 4_000_000, 20_000)),
                     refresh_hz=100, nsh_fps=99, over_budget=0.018)
        stats = bench.refresh_metrics("working", trace)
        self.assertEqual(stats["updates_s"], 50)
        self.assertEqual(stats["nsh_fps"], 99)
        self.assertEqual(stats["p95_ms"], 20)
        self.assertEqual(stats["long_pct"], 100)
        self.assertAlmostEqual(stats["over_pct"], 1.8)
        fast = dict(trace, updates_us=list(range(0, 4_000_000, 10_000)))
        rows = [{**sample(), "refresh": dict.fromkeys(bench.REFRESH, probe)} for probe in [trace, fast]]
        self.assertEqual(bench.refresh_summary(rows)["graph"]["updates_s"], 75)
        self.assertEqual(bench.refresh_summary(rows)["graph"]["max_gap_ms"], 20)
        self.assertEqual(bench.lowest_rate(rows, "graph"), 50)
        self.assertEqual(bench.medians(rows), bench.medians([sample()]))
        for change in (dict(updates_us=[]), dict(updates_us=[30_000, 20_000]), dict(refresh_hz=None),
                       dict(wall_us=100_000), dict(updates_us=[10_000, 4_500_000]),
                       dict(over_budget=1.01), dict(nsh_fps=float("nan"))):
            with self.assertRaisesRegex(ValueError, "working"):
                bench.refresh_metrics("working", dict(trace, **change))

    def test_zoomed_graph_keeps_the_lifetime_peak_separate_from_the_fitted_graph(self):
        host = dict(refresh_hz=100)
        trace = dict(wall_us=4_000_000, updates_us=[0, 10_000], refresh_hz=100, monitor=False,
                     frames_us=[[0, 0], [10_000, 10_000]], cpu_us=1_000_000, footprint_bytes=11 * bench.MIB)
        rows = [dict(sample(), refresh={name: dict(trace, peak_bytes=p * bench.MIB)
                                       for name in bench.REFRESH}) for p in (12, 100, 14)]
        report = dict(renderer="NSH", suite=bench.SUITE, environment=host, samples=rows,
                      median=bench.medians(rows), refresh=bench.refresh_summary(rows))
        self.assertEqual(bench.compare(report, host)["peak_mib"], 10)
        self.assertEqual(report["refresh"]["graph"]["peak_through_mib"], 14)
        with redirect_stdout(StringIO()) as live:
            bench.show_refresh(report)
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(StringIO()) as history:
            folder = Path(tmp)
            (folder / "20250101T120000Z-graph.json").write_text(json.dumps(report))
            bench.history(folder, host)
        for text in (live.getvalue(), history.getvalue()):
            self.assertIn("Graph at 100%", text)
            self.assertIn("CPU 25.0%", text)
            self.assertIn("End 11.0 MiB", text)
            self.assertIn("Peak through pass 14.0 MiB (max 100.0 MiB)", text)
        for change in (dict(peak_bytes=1), dict(cpu_us=-1), dict(footprint_bytes=None), {}):
            with self.assertRaisesRegex(ValueError, "process usage"):
                bench.refresh_metrics("graph", {**trace, **change})
        rows[1]["refresh"]["working"]["peak_bytes"] -= 1
        with self.assertRaisesRegex(ValueError, "lifetime peak"):
            bench.refresh_summary(rows)

    def test_zoom_stalls_are_visible_and_do_not_change_steady_state_measurements(self):
        trace = dict(wall_us=4_000_000, updates_us=[0, 10_000], refresh_hz=100, monitor=False,
                     frames_us=[[0, 0], [10_000, 10_000]], cpu_us=110_000, footprint_bytes=10 * bench.MIB,
                     peak_bytes=20 * bench.MIB)
        runs = [dict(sample(), refresh={name: trace.copy() for name in bench.REFRESH}) for _ in range(3)]
        steady = bench.refresh_summary(runs)["graph"]
        for run, start, gap in zip(runs, (5_000, 8_000, 32_000), (10_000, 92_000, 10_000)):
            run["refresh"]["graph"]["zoom"] = dict(trace, wall_us=1_000_000, updates_us=[start, start + gap])
        summary = bench.refresh_summary(runs)
        self.assertEqual({k: summary["graph"][k] for k in steady}, steady)
        with redirect_stdout(StringIO()) as output:
            bench.show_display_details(dict(refresh=summary, samples=runs))
        self.assertIn("First pose 8.00 ms (max 32.00 ms)", output.getvalue())
        self.assertIn("Max gap in first second 92.00 ms", output.getvalue())
        graph = runs[-1]["refresh"]["graph"]
        zoom = graph.pop("zoom")
        with self.assertRaisesRegex(ValueError, "graph zoom"):
            bench.refresh_summary(runs)
        for change in (dict(monitor=True), dict(wall_us=200_000), dict(peak_bytes=22 * bench.MIB)):
            graph["zoom"] = dict(zoom, **change)
            with self.assertRaisesRegex(ValueError, "graph zoom"):
                bench.refresh_summary(runs)

    def test_callback_interval_and_delivery_use_separate_percentiles_per_launch(self):
        samples = []
        for interval, delay in [(6_000, 900), (10_000, 200), (7_000, 7_000)]:
            frames = [[t, t + delay] for t in range(0, interval * 20, interval)]
            frames[-1][1] += 100_000
            samples.append(dict(refresh=dict(graph=dict(frames_us=frames))))
        self.assertEqual(bench.callback_timing(samples, "graph"), (7, 0.9))

    def test_fresh_and_saved_reports_show_long_gaps_even_when_median_is_zero(self):
        host = dict(refresh_hz=100)
        samples = []
        for end in (25_000, 25_001, 25_000):
            times = [0, 10_000, end]
            trace = dict(wall_us=4_000_000, updates_us=times, refresh_hz=100, monitor=False,
                         frames_us=[[t, t] for t in times])
            samples.append(dict(sample(), refresh=dict.fromkeys(bench.REFRESH, trace)))
        report = dict(renderer="NSH", suite=bench.SUITE, environment=host, samples=samples,
                      median=bench.medians(samples), refresh=bench.refresh_summary(samples))
        self.assertEqual(report["refresh"]["graph"]["long_pct"], 0)
        with redirect_stdout(StringIO()) as live:
            bench.show_refresh(report)
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(StringIO()) as history:
            path = Path(tmp) / "20250101T120000Z-timing.json"
            path.write_text(json.dumps(report))
            bench.history(path.parent, host)
        for output in (live, history):
            self.assertIn("Long/total", output.getvalue())
            self.assertIn("NSH P95 ms (callback interval / delivery)  graph 15.00/0.00", output.getvalue())
            self.assertEqual(output.getvalue().count("1/6"), 4)

    def test_history_verifies_display_summaries_against_all_passes(self):
        host = dict(refresh_hz=100)
        trace = dict(wall_us=4_000_000, updates_us=list(range(0, 4_000_000, 10_000)),
                     refresh_hz=100, monitor=False, frames_us=[[t, t] for t in range(0, 4_000_000, 10_000)])
        rows = [dict(sample(), refresh=dict.fromkeys(bench.REFRESH, trace))]
        report = dict(renderer="NSH", suite=bench.SUITE, environment=host, samples=rows,
                      median=bench.medians(rows), refresh=bench.refresh_summary(rows))
        with self.assertRaisesRegex(ValueError, "Incomplete baseline"):
            bench.compare(dict(report, environment=dict(refresh_hz=60)), dict(refresh_hz=60))
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(StringIO()) as out:
            folder = Path(tmp)
            good = folder / "20250101T120000Z-good.json"
            good.write_text(json.dumps(report))
            for day, change in enumerate([dict(refresh={}), dict(samples=[sample()]), dict(refresh=None)], 2):
                (folder / f"2025010{day}T120000Z-bad.json").write_text(json.dumps(dict(report, **change)))
            bench.history(folder, host)
            self.assertIn("scroll_1800 100.0", out.getvalue())
            self.assertIn("Lowest/s", out.getvalue())
            self.assertIn("Max gap ms", out.getvalue())
            self.assertNotIn("bad", out.getvalue())
            old = dict(trace, nsh_fps=100, over_budget=0)
            del old["monitor"]
            monitored = [dict(sample(), refresh=dict.fromkeys(bench.REFRESH, old))]
            stored = dict(report, samples=monitored, refresh=bench.refresh_summary(monitored))
            (folder / "20250105T120000Z-monitored.json").write_text(json.dumps(stored))
            bench.history(folder, host)
            self.assertIn("NSH monitor on", out.getvalue())
            with self.assertRaisesRegex(ValueError, "monitor setting changed"):
                bench.refresh_summary(rows + monitored)
            self.assertEqual(bench.find_baseline(None, folder, host, refresh=True)[0], good)
            plain = folder / "20250106T120000Z-plain.json"
            plain.write_text(json.dumps(dict(renderer="NSH", suite=bench.SUITE, environment=host,
                                             samples=[sample()], median=bench.medians([sample()]))))
            self.assertEqual(bench.find_baseline(None, folder, host)[0], plain)
            self.assertEqual(bench.find_baseline(None, folder, host, refresh=True)[0], good)
            self.assertEqual(bench.find_baseline(plain, folder, host, refresh=True)[0], plain)
            good.unlink()
            self.assertEqual(bench.find_baseline(None, folder, host, refresh=True)[0], plain)

    def test_requested_refresh_requires_all_four_passes(self):
        row = sample()
        window = row.pop("window")
        row["ready_unix_us"] = row.pop("workspace_us") + 1_000_000
        data = f"WINDOW {json.dumps(window)}\nBENCHMARK {json.dumps(row)}\n"
        with (
            patch.object(bench, "workspace", return_value=nullcontext(Path("/private/tmp/.tmp-fixture"))),
            patch.object(bench.time, "time_ns", return_value=1_000_000_000),
            patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, data)) as launch,
            self.assertRaisesRegex(ValueError, "display-paced workload"),
        ):
            bench.run_once("client", "server", refresh_hz=165)
        self.assertIn("--benchmark-refresh", launch.call_args.args[0])

    def test_monitor_cannot_keep_the_display_link_running_in_scored_passes(self):
        with self.assertRaisesRegex(ValueError, "only during warm-up"):
            bench.run_once("client", "server", monitor=True, refresh_hz=165)
        trace = dict(wall_us=4_000_000, updates_us=[5, 15, 25], refresh_hz=165, monitor=False,
                     frames_us=[[0, 3], [4, 10], [11, 18], [20, 25]])
        result = bench.refresh_metrics("working", trace)
        self.assertEqual(result["updates_s"], 0.75)
        self.assertEqual(result["callbacks_s"], 1)
        self.assertNotIn("nsh_fps", result)
        for state in (True, None):
            with self.assertRaisesRegex(ValueError, "unmonitored"):
                bench.refresh_metrics("working", dict(trace, monitor=state))

    def test_motion_counts_visible_changes_within_each_scroll_pass(self):
        bounds = [10_000, 90_000, 550_000, 650_000]
        frames = [
            [0, 1], [15_000, 1], [35_000, 1], [50_000, 0], [105_000, 1], [160_000, 1],
            [400_000, 1], [555_000, 1], [565_000, 1], [599_000, 1], [750_000, 1],
        ]
        self.assertEqual(bench.motion_summary(bounds, frames), {
            "forward": dict(samples=4, changes=3, gap_p95_ms=70),
            "reverse": dict(samples=3, changes=3, gap_p95_ms=34),
        })
        for invalid in ([], bounds[:3], bounds[::-1]):
            with self.assertRaises(ValueError):
                bench.motion_summary(invalid, frames)
        with self.assertRaisesRegex(ValueError, "reverse"):
            bench.motion_summary(bounds, frames[:6])

    def test_motion_probe_stops_if_the_client_fails(self):
        binary = Path("/private/tmp/test/Benchmark.app/Contents/MacOS/client")
        with (
            patch.object(subprocess, "Popen") as launch,
            patch.object(subprocess, "run"),
            patch.object(bench, "run_once", side_effect=ValueError("No window.")),
        ):
            process = launch.return_value.__enter__.return_value
            process.poll.return_value = None
            with self.assertRaisesRegex(ValueError, "No window"):
                bench.observe_warmup(binary, "server")
            self.assertEqual(launch.call_args.args[0][1], binary.parents[2])
            process.kill.assert_called_once()

    def test_phase_units_and_response_deadline(self):
        row = sample()
        row["graph"]["peak_bytes"] = 37 * bench.MIB
        metrics = bench.metrics(row)
        self.assertEqual(metrics["workspace_ms"], 100)
        self.assertEqual(metrics["idle_cpu_pct"], 2)
        self.assertEqual(metrics["scroll_cpu_ms"], 100)
        self.assertEqual(metrics["scroll_ack_p95_ms"], 16.666)
        self.assertEqual(metrics["scroll_late_pct"], 5)
        self.assertEqual(metrics["reading_mib"], 9)
        self.assertEqual(metrics["pre_dock_peak_mib"], 10)
        self.assertEqual(metrics["peak_mib"], 37)

    def test_incomplete_or_incomparable_work_is_rejected(self):
        for change in (
            dict(tasks=34), dict(entries=3), dict(scroll_lag_us=[0] * 479),
            dict(scroll_lag_us=[-1] * 480), dict(workspace_us=0),
            dict(window=dict(width=640, height=850, scale=2)),
            dict(idle=dict(sample()["idle"], wall_us=0)),
            dict(dock=dict(sample()["dock"], peak_bytes=0)),
        ):
            with self.assertRaises(ValueError):
                bench.metrics({**sample(), **change})
        with self.assertRaises(ValueError):
            bench.medians([])

    def test_latest_match_skips_corrupt_reports_and_other_displays(self):
        host = dict(chip="test", refresh_hz=60, rust="stable")
        report = dict(renderer="NSH", suite=bench.SUITE, environment=host,
                      samples=[sample()], median=bench.medians([sample()]))
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            self.assertEqual(bench.find_baseline(None, folder, host), (None, None))
            good = folder / "20250101T120000Z-abcdef.json"
            good.write_text(json.dumps(report))
            other = folder / "20250102T120000Z-abcdef.json"
            other.write_text(json.dumps(dict(report, environment=dict(host, refresh_hz=120))))
            (folder / "20250103T120000Z-abcdef.json").write_text("{")
            invalid = folder / "20250104T120000Z-abcdef.json"
            invalid.write_text(json.dumps(dict(report, samples=[sample(123)])))
            self.assertEqual(bench.find_baseline(None, folder, host), (good, report))
            with self.assertRaisesRegex(ValueError, "refresh_hz"):
                bench.find_baseline(other, folder, host)
            with self.assertRaisesRegex(ValueError, "saved medians"):
                bench.find_baseline(invalid, folder, host)
            with self.assertRaisesRegex(ValueError, "Incomplete baseline"):
                bench.compare(dict(report, samples=[{}]), host)
        for change in (dict(suite="older"), dict(median={}), dict(median=dict(report["median"], peak_mib=-1))):
            with self.assertRaises(ValueError):
                bench.compare(dict(report, **change), host)
        with redirect_stderr(StringIO()) as out:
            self.assertEqual(bench.compare(report, dict(host, rust="new")), report["median"])
            self.assertIn("rust", out.getvalue())

    def test_history_reads_saved_measurements_without_building_or_starting_the_client(self):
        samples = [sample(), sample(), dict(sample(), scroll_lag_us=[47_000] * 480)]
        host = dict(chip="test")
        report = dict(renderer="NSH", suite=bench.SUITE, environment=host, dirty=True,
                      samples=samples, median=bench.medians(samples))
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.dict(bench.os.environ, {"DECODEX_BENCHMARK_DIR": tmp}),
            patch.object(bench.sys, "platform", "darwin"),
            patch.object(bench.sys, "argv", ["benchmark", "--history"]),
            patch.object(bench, "target_directory", return_value=Path(tmp) / "target"),
            patch.object(bench, "environment", return_value=host),
            patch.object(bench, "build") as build,
            redirect_stdout(StringIO()) as out,
        ):
            for day, probe in enumerate(({}, {"forward": {"gap_p95_ms": 43}, "reverse": {"gap_p95_ms": 53}}), 1):
                saved = dict(report, warmup_motion=probe)
                (Path(tmp) / f"2025010{day}T120000Z-abcdef.json").write_text(json.dumps(saved))
            bench.main()
            build.assert_not_called()
            text = out.getvalue()
            self.assertLess(text.index("20250102"), text.index("20250101"))
            self.assertIn("abcdef*", text)
            self.assertIn("16.67", text)
            self.assertIn("47.00", text)
            self.assertIn("53.00", text)

    def test_only_nsh_reports_with_verifiable_samples_can_supply_an_explicit_baseline(self):
        report = dict(suite=bench.SUITE, environment={}, median=bench.medians([sample()]))
        with self.assertRaisesRegex(ValueError, "NSH report"):
            bench.compare(report, {})
        with self.assertRaisesRegex(ValueError, "Incomplete baseline"):
            bench.compare(dict(report, renderer="NSH"), {})

    def test_refresh_compares_explicit_prior_launches_and_preserves_the_date(self):
        host = dict(refresh_hz=100, reduce_motion=False, voice_over=False, scale=2)

        def launch(interval):
            stamps = list(range(0, 4_000_000, interval))
            trace = dict(wall_us=4_000_000, updates_us=stamps, refresh_hz=host["refresh_hz"],
                         monitor=False, frames_us=[[t, t] for t in stamps])
            return dict(sample(), refresh=dict.fromkeys(bench.REFRESH, trace))

        rows = [launch(20_000)]
        prior = dict(renderer="NSH", suite=bench.SUITE, environment=host, revision="b" * 40,
                     started="20250101T120000Z", median=bench.medians(rows),
                     samples=rows, refresh=bench.refresh_summary(rows))
        row = launch(10_000)
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.dict(bench.os.environ, {"DECODEX_BENCHMARK_DIR": tmp}),
            patch.object(bench.sys, "platform", "darwin"),
            patch.object(bench.sys, "argv", ["benchmark", "--refresh", "--samples", "1", "--baseline", str(Path(tmp) / "previous.json")]),
            patch.object(bench, "target_directory", return_value=Path(tmp)),
            patch.object(bench, "environment", return_value=host),
            patch.object(bench, "output", side_effect=["a" * 40, ""]),
            patch.object(bench, "build", return_value=("client", "server")),
            patch.object(bench, "application", return_value=nullcontext("signed")),
            patch.object(bench, "active_display", return_value=nullcontext(lambda: None)),
            patch.object(bench, "run_once", side_effect=[(sample(), [{"fps": 60}]), (row, [])]) as run,
            redirect_stdout(StringIO()) as out,
        ):
            (Path(tmp) / "previous.json").write_text(json.dumps(prior))
            bench.main()
            report = json.loads(next(Path(tmp).glob("*-aaaaaaaaaa.json")).read_text())
        self.assertEqual(report["baseline"]["refresh"], prior["refresh"])
        self.assertEqual(report["baseline"]["started"], prior["started"])
        self.assertEqual(run.call_args_list[0].kwargs, {"monitor": True})
        self.assertEqual(run.call_args_list[1].kwargs, {"refresh_hz": host["refresh_hz"], "workers": 0})
        self.assertIn("Base/s shows the prior NSH", out.getvalue())
        for name in bench.REFRESH:
            line = next(line for line in out.getvalue().splitlines() if line.startswith(name + " "))
            self.assertEqual(line.split()[1:4], ["100.0", f"{prior['refresh'][name]['updates_s']:.1f}", "100.0"])
            self.assertEqual(line.split()[4], "100.0")

    def test_pressure_is_part_of_the_baseline_in_both_directions(self):
        host = dict(refresh_hz=165, scale=2)
        loaded = dict(host, pressure_workers=8)
        row = sample()
        report = dict(renderer="NSH", suite=bench.SUITE, samples=[row], median=bench.medians([row]))
        for source, target in ((loaded, host), (host, loaded), (loaded, dict(loaded, pressure_workers=4))):
            with self.assertRaisesRegex(ValueError, "pressure_workers"):
                bench.compare(dict(report, environment=source), target)
        bench.compare(dict(report, environment=loaded), loaded)

    def test_invalid_pressure_is_rejected_before_opening_the_display(self):
        for count in (0, -1, 9):
            with (
                patch.object(bench.sys, "argv", ["benchmark", "--pressure", str(count)]),
                patch.object(bench.os, "cpu_count", return_value=8),
                patch.object(bench, "environment") as host,
                redirect_stderr(StringIO()),
                self.assertRaises(SystemExit),
            ):
                bench.main()
            host.assert_not_called()

    def test_refuse_a_personal_profile_and_stop_the_fixture(self):
        with patch.object(subprocess, "Popen") as launch, patch.object(bench.select, "select") as select:
            service = launch.return_value.__enter__.return_value
            service.stdout.readline.return_value = f"{bench.PROFILE}=/Users/example/.decodex\n"
            service.poll.return_value = None
            select.return_value = ([service.stdout], [], [])
            with self.assertRaisesRegex(RuntimeError, "isolated profile"), bench.workspace("server"):
                self.fail("The benchmark accepted a personal profile.")
            service.send_signal.assert_called_once_with(signal.SIGINT)
            service.wait.assert_called_once()

    def test_missing_background_reply_invalidates_an_otherwise_complete_run(self):
        with (
            patch.object(subprocess, "Popen") as launch,
            patch.object(bench.select, "select", return_value=([1], [], [])),
            patch.object(Path, "resolve", lambda p: p),
            patch.object(Path, "is_dir", return_value=True),
            patch.object(Path, "stat") as stat,
            patch.object(Path, "touch"),
        ):
            stat.return_value.st_uid = bench.os.getuid()
            service = launch.return_value.__enter__.return_value
            service.stdout.readline.return_value = f"{bench.PROFILE}=/private/tmp/.tmp-fixture/.decodex\n"
            service.stdout.read.return_value = "Unhandled benchmark query desktop-settings\n"
            service.poll.return_value = None
            service.returncode = 0
            with self.assertRaisesRegex(RuntimeError, "desktop-settings"):
                with bench.workspace("server", workers=4) as home:
                    self.assertEqual(home.name, ".tmp-fixture")
            self.assertEqual(launch.call_args.kwargs["env"]["DECODEX_BENCHMARK_WORKERS"], "4")
            self.assertNotIn("DECODEX_BENCHMARK_WORKERS", bench.CLEAN_ENV)
            service.wait.assert_called_once()

    def test_client_receives_only_the_fixture_home_and_an_opt_in_monitor(self):
        home = Path("/private/tmp/.tmp-fixture")
        row = sample()
        window = row.pop("window")
        row["ready_unix_us"] = row.pop("workspace_us") + 1_000_000
        data = f"WINDOW {json.dumps(window)}\nBENCHMARK {json.dumps(row)}\n"
        with (
            patch.object(bench, "workspace", return_value=nullcontext(home)),
            patch.object(bench.time, "time_ns", return_value=1_000_000_000),
            patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, data)) as launch,
        ):
            for monitor in (True, False):
                run, _ = bench.run_once("client", "server", monitor=monitor)
                self.assertEqual(run["workspace_us"], 100_000)
                self.assertNotIn("--benchmark-refresh", launch.call_args.args[0])
                env = launch.call_args.kwargs["env"]
                self.assertEqual(env["HOME"], str(home))
                self.assertEqual(env["CFFIXED_USER_HOME"], str(home))
                self.assertEqual(env["CODEX_HOME"], str(home / ".codex"))
                self.assertEqual(env[bench.PROFILE], str(home / ".decodex"))
                self.assertEqual(env.get("NSH_FPS"), "hidden" if monitor else None)
                self.assertLessEqual(set(env) - bench.CLEAN_ENV.keys(), {
                    "HOME", "CFFIXED_USER_HOME", "CODEX_HOME", bench.PROFILE, "NSH_FPS",
                })

    def test_cli_discards_warmup_and_never_overwrites_reports(self):
        result = [(sample(8_000_000), [{"fps": 60}])] + [(sample(n), []) for n in (200_000, 300_000, 900_000)]
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.dict(bench.os.environ, {"DECODEX_BENCHMARK_DIR": str(Path(tmp) / "benchmarks")}),
            patch.object(bench.sys, "platform", "darwin"),
            patch.object(bench.sys, "argv", ["benchmark", "--samples", "3"]),
            patch.object(bench, "target_directory", return_value=Path(tmp)),
            patch.object(bench, "environment", return_value=dict(scale=2)),
            patch.object(bench, "output", side_effect=["a" * 40, ""]),
            patch.object(bench, "build", return_value=("client", "server")),
            patch.object(bench, "application", return_value=nullcontext("signed")),
            patch.object(bench, "active_display", return_value=nullcontext(lambda: None)),
            patch.object(bench, "run_once", side_effect=result) as run,
            redirect_stdout(StringIO()), redirect_stderr(StringIO()),
        ):
            bench.main()
            report_path, = (Path(tmp) / "benchmarks").glob("*.json")
            report = json.loads(report_path.read_text())
            self.assertEqual(len(report["samples"]), 3)
            self.assertEqual(report["median"]["workspace_ms"], 300)
            self.assertEqual(report["warmup_frames"], [{"fps": 60}])
            self.assertEqual([c.kwargs.get("monitor", False) for c in run.call_args_list], [True, False, False, False])
            with (
                patch.object(bench.sys, "argv", ["benchmark", "--output", str(report_path)]),
                patch.object(bench, "output", return_value="b" * 40),
                self.assertRaises(SystemExit),
            ):
                bench.main()
            self.assertEqual(json.loads(report_path.read_text()), report)

    def test_refresh_respects_motion_preferences_before_building(self):
        with (
            patch.object(bench.sys, "platform", "darwin"),
            patch.object(bench.sys, "argv", ["benchmark", "--refresh"]),
            patch.object(bench, "environment") as host,
            patch.object(bench, "build") as build,
            redirect_stderr(StringIO()) as error,
        ):
            for setting in ("reduce_motion", "voice_over"):
                host.return_value = {"reduce_motion": False, "voice_over": False, setting: True}
                with self.assertRaises(SystemExit):
                    bench.main()
            self.assertIn("Run without --refresh", error.getvalue())
            build.assert_not_called()

    def test_longest_gap_counts_only_callbacks_issued_or_resumed_in_the_interval(self):
        trace = dict(wall_us=4_000_000, updates_us=[5_000, 15_000, 55_000, 65_000],
                     refresh_hz=100, nsh_fps=96, over_budget=0)
        samples = [{"refresh": {"graph": trace}}]
        self.assertIsNone(bench.longest_gap(samples))
        trace["frames_us"] = [[10_000, 15_000], [14_000, 29_000], [36_000, 37_000],
                              [51_000, 60_000], [61_000, 62_000]]
        self.assertEqual(bench.refresh_metrics("graph", trace)["max_gap_ms"], 40)
        detail = bench.longest_gap(samples)
        self.assertIn("40.00 ms in graph, sample 1 at 0.015 s", detail)
        self.assertIn("issued 2, resumed 2, maximum delivery delay 15.00 ms", detail)
        self.assertIn("longest callback interval 22.00 ms", detail)
        trace["frames_us"] = [[10_000, 13_000], [56_000, 61_000]]
        self.assertIn("longest callback interval n/a", bench.longest_gap(samples))
        for frames in ([], [[0, 1], [5, 4]], [[2, 4], [1, 8]], [[0, 1], [5, 4_100_000]]):
            with self.assertRaisesRegex(ValueError, "callback timing"):
                bench.refresh_metrics("graph", dict(trace, frames_us=frames))


if __name__ == "__main__":
    unittest.main()
