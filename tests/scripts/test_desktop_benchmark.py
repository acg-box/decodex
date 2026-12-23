"""Check the macOS benchmark contract without a display or a model account."""

from contextlib import nullcontext, redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import signal
import statistics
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
        report = dict(renderer="NSH", suite=bench.SUITE, environment=host, median=bench.medians([sample()]))
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            self.assertEqual(bench.find_baseline(None, folder, host), (None, None))
            good = folder / "20250101T120000Z-abcdef.json"
            good.write_text(json.dumps(report))
            other = folder / "20250102T120000Z-abcdef.json"
            other.write_text(json.dumps(dict(report, environment=dict(host, refresh_hz=120))))
            (folder / "20250103T120000Z-abcdef.json").write_text("{")
            self.assertEqual(bench.find_baseline(None, folder, host), (good, report))
            with self.assertRaisesRegex(ValueError, "refresh_hz"):
                bench.find_baseline(other, folder, host)
        for change in (dict(suite="older"), dict(median={}), dict(median=dict(report["median"], peak_mib=-1))):
            with self.assertRaises(ValueError):
                bench.compare(dict(report, **change), host)
        with redirect_stderr(StringIO()) as out:
            self.assertEqual(bench.compare(report, dict(host, rust="new")), report["median"])
            self.assertIn("rust", out.getvalue())

    def test_reference_uses_the_current_metric_set_and_records_its_origin(self):
        report = json.loads(bench.REFERENCE.read_text())
        self.assertEqual(report["renderer"], "GPUI")
        self.assertEqual(len(report["revision"]), 40)
        self.assertEqual(len(report["fixture_revision"]), 40)
        self.assertEqual(bench.compare(report, report["environment"]).keys(), bench.metrics(sample()).keys())
        self.assertEqual(report["measurements"].keys(), report["median"].keys())
        for name, values in report["measurements"].items():
            self.assertEqual(len(values), report["sample_count"])
            self.assertEqual(round(statistics.median(values), 3), report["median"][name])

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
                with bench.workspace("server") as home:
                    self.assertEqual(home.name, ".tmp-fixture")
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
            patch.object(bench.sys, "platform", "darwin"),
            patch.object(bench.sys, "argv", ["benchmark", "--samples", "3"]),
            patch.object(bench, "target_directory", return_value=Path(tmp)),
            patch.object(bench, "environment", return_value=dict(scale=2)),
            patch.object(bench, "output", side_effect=["a" * 40, ""]),
            patch.object(bench, "build", return_value=("client", "server")),
            patch.object(bench, "application", return_value=nullcontext("signed")),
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


if __name__ == "__main__":
    unittest.main()
