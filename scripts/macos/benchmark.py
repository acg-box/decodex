#!/usr/bin/env python3
"""Run the macOS workspace benchmark in fresh profiles and compare compatible reports."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import fcntl
import json
import math
import os
from pathlib import Path
import platform
import plistlib
import select
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
# Change the suite when workloads, phase boundaries or measurement units change.
SUITE = "macos-workspace-v1"
CLIENT = "decodex-client"
PROFILE = "DECODEX_CLIENT_PROFILE"
CLEAN_ENV = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "en_US.UTF-8", "TMPDIR": "/private/tmp"}
MIB = 1 << 20
PHASES = ("idle", "history", "reading", "scroll", "draft", "sidebar", "dock", "live", "graph")
STATIONARY = ("idle", "reading", "live", "graph")
INTERACTIONS = ("scroll", "draft", "sidebar", "dock")
REFRESH = ("graph", "working", "scroll_600", "scroll_1800")
METRICS = {
    "workspace_ms", "history_layout_ms", "scroll_ack_p95_ms", "scroll_late_pct",
    "pre_dock_peak_mib", "peak_mib",
    *(f"{phase}_{unit}" for phase in STATIONARY for unit in ("mib", "cpu_pct")),
    *(f"{phase}_cpu_ms" for phase in INTERACTIONS),
}


def output(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, text=True).strip()


def environment(*, history=False):
    display = json.loads(output("swift", "-e", """
        import Cocoa
        guard let screen = NSScreen.main else { fatalError("A macOS display is required.") }
        let session = CGSessionCopyCurrentDictionary() as? [String: Any]
        let state: [String: Any] = [
            "active": session?[kCGSessionOnConsoleKey as String] as? Bool == true
                && session?["CGSSessionScreenIsLocked"] as? Bool != true
                && CGDisplayIsAsleep(CGMainDisplayID()) == 0,
            "refresh_hz": screen.maximumFramesPerSecond,
            "scale": screen.backingScaleFactor,
            "reduce_motion": NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
            "voice_over": NSWorkspace.shared.isVoiceOverEnabled,
            "low_power": ProcessInfo.processInfo.isLowPowerModeEnabled,
        ]
        FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: state))
    """))
    if not display.pop("active") and not history:
        raise RuntimeError("The Mac desktop is locked, inactive or asleep. Unlock the Mac and run the benchmark again.")
    return {
        **display,
        "chip": output("sysctl", "-n", "machdep.cpu.brand_string"),
        "memory_bytes": int(output("sysctl", "-n", "hw.memsize")),
        "macos": output("sw_vers", "-buildVersion"),
        "arch": platform.machine(),
        "rust": output("rustc", "+stable", "--version"),
    }


@contextmanager
def active_display(host):
    """Prevent idle display sleep during sampling. Leave manual locking and settings alone."""
    def check():
        if environment() != host:
            raise RuntimeError("The display or system settings changed during the run.")

    check()
    with subprocess.Popen(["/usr/bin/caffeinate", "-d", "-w", str(os.getpid())]) as assertion:
        try:
            yield check
        except subprocess.TimeoutExpired:
            check()
            raise
        finally:
            assertion.terminate()


def target_directory():
    metadata = output("cargo", "+stable", "metadata", "--locked", "--no-deps", "--format-version", "1")
    return Path(json.loads(metadata)["target_directory"])


def build(target):
    subprocess.run([
        "cargo", "+stable", "build", "--profile", "desktop-benchmark", "--locked", "-p", CLIENT,
        "--bin", CLIENT, "--features", "desktop-benchmark", "--example", "workspace",
    ], cwd=ROOT, check=True)
    return target / "desktop-benchmark" / CLIENT, target / "desktop-benchmark/examples/workspace"


@contextmanager
def application(client):
    """Use a private bundle identifier. A signed bundle is needed for native material and fonts."""
    domain = f"box.acg.decodex-benchmark-{uuid.uuid4().hex}"
    defaults = Path.home() / "Library/Preferences" / (domain + ".plist")
    with tempfile.TemporaryDirectory(prefix="decodex-bench-", dir="/private/tmp") as tmp:
        app = Path(tmp) / "Decodex Benchmark.app"
        contents = app / "Contents"
        binary = contents / "MacOS" / CLIENT
        binary.parent.mkdir(parents=True)
        shutil.copy2(client, binary)
        info = dict(CFBundleName="Decodex Benchmark", CFBundleIdentifier=domain,
                    CFBundleExecutable=CLIENT, CFBundleVersion="1", CFBundlePackageType="APPL",
                    NSHighResolutionCapable=True, LSUIElement=True, NSAppSleepDisabled=True)
        (contents / "Info.plist").write_bytes(plistlib.dumps(info))
        subprocess.run(["codesign", "--sign", "-", "--force", app], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        try:
            yield binary
        finally:
            # AppKit may write an empty preferences file outside CFFIXED_USER_HOME.
            subprocess.run(["defaults", "delete", domain], capture_output=True)
            if not defaults.is_symlink() and defaults.is_file() and not plistlib.loads(defaults.read_bytes()):
                defaults.unlink(missing_ok=True)


@contextmanager
def workspace(server, workers=0):
    env = dict(CLEAN_ENV)
    if workers:
        env["DECODEX_BENCHMARK_WORKERS"] = str(workers)
    with subprocess.Popen(
        [server, "--long", "--team", "--fleet", "--benchmark"],
        env=env, stdout=subprocess.PIPE, text=True,
    ) as service:
        try:
            if not select.select([service.stdout], [], [], 15)[0]:
                raise RuntimeError("The benchmark fixture did not start.")
            name, _, value = service.stdout.readline().strip().partition("=")
            root = Path(value)
            home = root.parent
            if (name != PROFILE or root.name != ".decodex" or home.parent != Path("/private/tmp")
                    or not home.name.startswith(".tmp") or root.resolve() != root or not root.is_dir()
                    or home.stat().st_uid != os.getuid()):
                raise RuntimeError("The fixture did not supply an isolated profile.")
            (home / ".desktop-benchmark").touch(exist_ok=False)
            yield home
        finally:
            if service.poll() is None:
                service.send_signal(signal.SIGINT)
                try:
                    service.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    service.kill()
                    raise
        # A missing background reply may trigger reconnects even when the
        # transcript loads. Never record the resulting delay as rendering work.
        problems = service.stdout.read().strip()
        if problems or service.returncode:
            raise RuntimeError(problems or f"Fixture exited with code {service.returncode}.")


def run_once(binary, server, monitor=False, refresh_hz=None, *, workers=0):
    if monitor and refresh_hz is not None:
        raise ValueError("Use the hidden NSH monitor only during warm-up.")
    with workspace(server, workers) as home:
        env = {**CLEAN_ENV, "HOME": str(home), "CFFIXED_USER_HOME": str(home),
               "CODEX_HOME": str(home / ".codex"), PROFILE: str(home / ".decodex")}
        if monitor:
            env["NSH_FPS"] = "hidden"
        load = os.getloadavg()[0]
        start = time.time_ns() // 1000
        options = ["--benchmark-refresh"] if refresh_hz is not None else []
        result = subprocess.run(
            [binary, "--headless", "--desktop-benchmark", *options, "-DecodexMenuBarVisible", "hidden"],
            cwd=home, env=env, text=True, capture_output=True, timeout=90, check=True,
        )

    def records(prefix):
        return [json.loads(s[len(prefix):]) for s in result.stdout.splitlines() if s.startswith(prefix)]

    runs, windows = records("BENCHMARK "), records("WINDOW ")
    if len(runs) != 1 or len(windows) != 1:
        raise ValueError(f"Expected one run and one window. Got {len(runs)} runs and {len(windows)} windows. "
                         + result.stderr)
    run = runs[0]
    if refresh_hz is not None:
        traces = records("REFRESH ")
        if ([trace["name"] for trace in traces] != list(REFRESH)
                or any("frames_us" not in trace or trace.get("monitor") is not False for trace in traces)):
            raise ValueError("The display-paced workload did not complete.")
        run["refresh"] = {trace.pop("name"): trace for trace in traces}
        for name, trace in run["refresh"].items():
            trace["refresh_hz"] = refresh_hz
            refresh_metrics(name, trace)
    if monitor:
        run["scroll_bounds_us"] = records("SCROLL ")
    run["window"] = windows[0]
    run["load_1m"] = load
    run["workspace_us"] = run.pop("ready_unix_us") - start
    metrics(run)
    return run, records("FRAME ")


def p95_ms(durations_us):
    values = sorted(durations_us)
    return values[math.ceil(len(values) * 0.95) - 1] / 1000


def long_gaps(trace):
    times = trace["updates_us"]
    hz = trace["refresh_hz"]
    return sum((b - a) * hz > 1_500_000 for a, b in zip(times, times[1:]))


def gap_totals(samples, name):
    """A median percentage can hide every pause if most passes are smooth."""
    traces = [sample["refresh"][name] for sample in samples]
    count = sum(long_gaps(trace) for trace in traces)
    total = sum(len(trace["updates_us"]) - 1 for trace in traces)
    return f"{count}/{total}"


def refresh_metrics(name, trace, *, minimum_us=3_900_000):
    """Count pose evaluations and changed offsets independently of whole-window FPS."""
    elapsed = trace["wall_us"]
    times = trace["updates_us"]
    hz = trace["refresh_hz"]
    if (type(hz) not in (int, float) or not math.isfinite(hz) or hz <= 0
            or type(elapsed) is not int or elapsed < minimum_us
            or len(times) < 2 or any(type(t) is not int for t in times)
            or times[0] < 0 or times[-1] > elapsed or any(a > b for a, b in zip(times, times[1:]))):
        raise ValueError(f"Invalid {name} timing. Check the display, visible content and motion settings.")
    if "frames_us" in trace:
        frames = trace["frames_us"]
        if (not isinstance(frames, list) or len(frames) < 2
                or any(type(a) is not int or type(b) is not int or not 0 <= a <= b <= elapsed for a, b in frames)
                or any(a > c or b > d for (a, b), (c, d) in zip(frames, frames[1:]))):
            raise ValueError(f"Invalid {name} display callback timing.")
    gaps = [b - a for a, b in zip(times, times[1:])]
    stats = dict(updates_s=len(times) * 1_000_000 / elapsed, refresh_hz=hz,
                 p95_ms=p95_ms(gaps), max_gap_ms=max(gaps) / 1000,
                 long_pct=100 * long_gaps(trace) / len(gaps))
    if "nsh_fps" in trace:
        # Older reports used an always-running display link. Keep them identifiable in history.
        if not math.isfinite(trace["nsh_fps"]) or trace["nsh_fps"] < 0 or not 0 <= trace["over_budget"] <= 1:
            raise ValueError(f"Invalid {name} monitor snapshot.")
        return dict(stats, nsh_fps=trace["nsh_fps"], over_pct=100 * trace["over_budget"])
    if trace.get("monitor") is not False or "frames_us" not in trace:
        raise ValueError(f"Missing unmonitored {name} display callbacks.")
    # Older traces end their process measurements before the 100% graph pass.
    if {"footprint_bytes", "peak_bytes", "cpu_us"}.intersection(trace):
        footprint, peak, cpu = (trace.get(k) for k in ("footprint_bytes", "peak_bytes", "cpu_us"))
        if (any(type(v) is not int for v in (footprint, peak, cpu))
                or not 0 < footprint <= peak or cpu < 0):
            raise ValueError(f"Invalid {name} process usage.")
        stats.update(end_mib=footprint / MIB, peak_through_mib=peak / MIB, cpu_pct=100 * cpu / elapsed)
    return dict(stats, callbacks_s=len(trace["frames_us"]) * 1_000_000 / elapsed)


def refresh_summary(samples):
    result = {}
    keys = None
    for name in REFRESH:
        rows = [refresh_metrics(name, sample["refresh"][name]) for sample in samples]
        keys = keys or rows[0].keys()
        if any(("nsh_fps" in row) != ("nsh_fps" in keys) for row in rows):
            raise ValueError("The NSH monitor setting changed between launches.")
        if any(row.keys() != keys for row in rows):
            raise ValueError("Missing process measurements in a display pass.")
        result[name] = {}
        for key in keys:
            aggregate = max if key == "max_gap_ms" else statistics.median
            result[name][key] = round(aggregate(r[key] for r in rows), 3)
    if any("zoom" in run["refresh"]["graph"] for run in samples):
        first, gaps = [], []
        for run in samples:
            graph = run["refresh"]["graph"]
            zoom = graph.get("zoom")
            if not isinstance(zoom, dict) or zoom.get("monitor") is not False:
                raise ValueError("Missing unmonitored graph zoom measurements.")
            row = refresh_metrics("graph zoom", dict(zoom, refresh_hz=graph["refresh_hz"]), minimum_us=900_000)
            if ("peak_through_mib" not in row or "peak_bytes" not in graph
                    or not run["graph"]["peak_bytes"] <= zoom["peak_bytes"] <= graph["peak_bytes"]):
                raise ValueError("Invalid lifetime peak during graph zoom.")
            first.append(zoom["updates_us"][0] / 1000)
            gaps.append(row["max_gap_ms"])
        result["graph"].update(zoom_first_ms=round(statistics.median(first), 3),
                               zoom_worst_first_ms=max(first), zoom_max_gap_ms=max(gaps))
    if "peak_through_mib" in result["graph"]:
        for run in samples:
            peak = run["graph"]["peak_bytes"]
            for name in REFRESH:
                current = run["refresh"][name]["peak_bytes"]
                if current < peak:
                    raise ValueError(f"The lifetime peak decreased in {name}.")
                peak = current
    return result


def lowest_rate(samples, name):
    """Minimum mean update rate across complete passes, not the slowest individual frame."""
    return min(refresh_metrics(name, run["refresh"][name])["updates_s"] for run in samples)


def callback_timing(samples, name):
    """Median P95 per launch. The platform timestamp and task resumption use the same clock."""
    intervals, delays = [], []
    for run in samples:
        frames = run["refresh"][name]["frames_us"]
        intervals.append(p95_ms(c - a for (a, _), (c, _) in zip(frames, frames[1:])))
        delays.append(p95_ms(b - a for a, b in frames))
    return statistics.median(intervals), statistics.median(delays)


def longest_gap(samples):
    """Match the slowest update to existing NSH callbacks. Old reports have no callback trace."""
    gap, index, name, start = max(
        (b - a, i, key, a)
        for i, run in enumerate(samples) for key, trace in run["refresh"].items()
        for a, b in zip(trace["updates_us"], trace["updates_us"][1:])
    )
    frames = samples[index]["refresh"][name].get("frames_us")
    if not frames:
        return None
    # A callback can start before the gap or resume after it. Keep both counts.
    sent = sum(start < a <= start + gap for a, _ in frames)
    waits = [b - a for a, b in frames if start < b <= start + gap]
    intervals = [c - a for (a, _), (c, _) in zip(frames, frames[1:]) if start < c <= start + gap]
    delay = f"{max(waits) / 1000:.2f} ms" if waits else "n/a"
    interval = f"{max(intervals) / 1000:.2f} ms" if intervals else "n/a"
    return (f"Longest update gap {gap / 1000:.2f} ms in {name}, sample {index+1} at {start / 1e6:.3f} s.\n"
            f"NSH callbacks issued {sent}, resumed {len(waits)}, maximum delivery delay {delay}, "
            f"longest callback interval {interval}.")


def motion_summary(bounds, frames):
    """Use presentation timestamps from complete samples. A recorded change can span several inputs."""
    if len(bounds) != 4 or any(a >= b for a, b in zip(bounds, bounds[1:])):
        raise ValueError("Missing scroll event timestamps.")
    result = {}
    for name, start, end in (("forward", *bounds[:2]), ("reverse", *bounds[2:])):
        # Include the final presentation, but exclude the next pass and the stationary delay.
        samples = [(t, changed) for t, changed in frames if start <= t < end + 70_000]
        changes = [t for t, changed in samples if changed]
        gaps = [b - a for a, b in zip(changes, changes[1:])]
        if not gaps or min(gaps) <= 0:
            raise ValueError(f"No reliable screen samples for the {name} pass.")
        result[name] = dict(samples=len(samples), changes=len(changes),
                            gap_p95_ms=p95_ms(gaps))
    return result


def observe_warmup(binary, server):
    app = binary.parents[2]
    observer = app.parent / "motion"
    source = Path(__file__).with_name("benchmark_motion.swift")
    subprocess.run(["swiftc", "-O", "-parse-as-library", source, "-o", observer], check=True)
    with subprocess.Popen([observer, app], stdout=subprocess.PIPE) as process:
        try:
            warmup, frames = run_once(binary, server, monitor=True)
            data, _ = process.communicate(timeout=10)
        finally:
            if process.poll() is None:
                process.kill()
        if process.returncode:
            raise RuntimeError("Cannot measure the test window. Check the motion probe error above.")
    return frames, motion_summary(warmup["scroll_bounds_us"], json.loads(data))


def metrics(run):
    """Keep per-process CPU separate from elapsed time and the UI queue separate from display FPS."""
    lag = run["scroll_lag_us"]
    window = run["window"]
    if (window["width"], window["height"]) != (1280, 850) or window["scale"] <= 0:
        raise ValueError(f"Expected a 1280 by 850 point window. Got {window}.")
    if ((run["tasks"], run["entries"], len(lag)) != (35, 303, 480)
            or any(type(t) is not int or t < 0 for t in lag)
            or not 0 < run["workspace_us"] < 90_000_000):
        raise ValueError("The workload did not reach the required state.")
    values = {
        "workspace_ms": run["workspace_us"] / 1000,
        "history_layout_ms": run["history"]["wall_us"] / 1000,
        "scroll_ack_p95_ms": p95_ms(lag),
        "scroll_late_pct": 100 * sum(t > 1_000_000 / 60 for t in lag) / len(lag),
        "pre_dock_peak_mib": run["sidebar"]["peak_bytes"] / MIB,
        "peak_mib": run["graph"]["peak_bytes"] / MIB,
    }
    peak = 0
    for key in PHASES:
        phase = run[key]
        if (phase["wall_us"] <= 0 or phase["footprint_bytes"] <= 0 or phase["cpu_us"] < 0
                or phase["peak_bytes"] < max(peak, phase["footprint_bytes"])):
            raise ValueError(f"Invalid {key} sample.")
        peak = phase["peak_bytes"]
        if key in STATIONARY:
            values[key + "_mib"] = phase["footprint_bytes"] / MIB
            values[key + "_cpu_pct"] = 100 * phase["cpu_us"] / phase["wall_us"]
        elif key in INTERACTIONS:
            values[key + "_cpu_ms"] = phase["cpu_us"] / 1000
    return values


def medians(runs):
    if not runs:
        raise ValueError("No measured launches.")
    data = [metrics(run) for run in runs]
    return {key: round(statistics.median(d[key] for d in data), 3) for key in data[0]}


def compare(reference, host):
    if not isinstance(reference, dict) or reference.get("suite") != SUITE:
        raise ValueError("The workload version differs from the baseline.")
    environment = reference.get("environment")
    baseline = reference.get("median")
    if (not isinstance(environment, dict) or not isinstance(baseline, dict) or baseline.keys() != METRICS
            or any(type(v) not in (int, float) or not math.isfinite(v) or v < 0 for v in baseline.values())):
        raise ValueError("Missing or invalid baseline measurements.")
    if reference.get("renderer") != "NSH":
        raise ValueError("An NSH report with measured launches is required.")
    try:
        samples = reference["samples"]
        recorded = medians(samples)
        if "refresh" in reference or any("refresh" in sample for sample in samples):
            if (reference.get("refresh") != refresh_summary(samples)
                    or any("callbacks_s" in row and row["refresh_hz"] != environment.get("refresh_hz")
                           for row in reference["refresh"].values())):
                raise ValueError("The saved display measurements do not match the samples.")
    except (KeyError, TypeError, ValueError) as error:
        raise ValueError("Incomplete baseline samples.") from error
    if recorded != baseline:
        raise ValueError("The saved medians do not match the baseline samples.")
    changed = {k for k in host.keys() | environment.keys() if environment.get(k) != host.get(k)}
    if changed:
        message = "Baseline environment differs in " + ", ".join(sorted(changed)) + "."
        if changed - {"rust", "macos"}:
            raise ValueError(message)
        print("Warning. " + message, file=sys.stderr)
    return baseline


def local_reports(directory, host):
    """Read the newest compatible results first. Skip incomplete or damaged files."""
    for path in sorted(directory.glob("????????T??????Z-*.json"), reverse=True):
        try:
            report = json.loads(path.read_text())
            if not isinstance(report, dict) or report.get("renderer") != "NSH" or report.get("environment") != host:
                continue
            compare(report, host)
            yield path, report
        except (KeyError, OSError, TypeError, ValueError):
            continue


def comparable_refresh(report):
    return "refresh" in report and "nsh_fps" not in report["refresh"]["graph"]


def find_baseline(option, directory, host, refresh=False):
    if option:
        path = Path(option)
        report = json.loads(path.read_text())
        compare(report, host)
        return path, report
    matches = local_reports(directory, host)
    latest = next(matches, (None, None))
    if refresh and latest[1] and not comparable_refresh(latest[1]):
        return next((item for item in matches if comparable_refresh(item[1])), latest)
    return latest


def history(directory, host):
    print(f"Matching NSH runs in {directory} (UTC, P95 in ms, * for local changes)")
    print("Run                          N  History ms   Ack P95  Worst P95  Scroll CPU ms  Reading MiB  Peak MiB  Gap P95")
    for path, report in local_reports(directory, host):
        name = path.stem + ("*" if report.get("dirty") else "")
        values = report["median"]
        samples = report["samples"]
        worst = max(metrics(run)["scroll_ack_p95_ms"] for run in samples)
        try:
            motion = report["warmup_motion"]
            gap = f"{max(motion[k]['gap_p95_ms'] for k in ('forward', 'reverse')):.2f}"
        except (KeyError, TypeError, ValueError):
            gap = "-"
        print(f"{name:<28}{len(samples):>2}{values['history_layout_ms']:>12.2f}"
              f"{values['scroll_ack_p95_ms']:>9.2f}{worst:>11.2f}{values['scroll_cpu_ms']:>15.1f}"
              f"{values['reading_mib']:>13.1f}{values['peak_mib']:>10.1f}{gap:>9}")
        if "refresh" in report:
            if not comparable_refresh(report):
                print("  NSH monitor on during display passes. Excluded from display baselines.")
            print("  Updates/s   " + "   ".join(f"{k} {report['refresh'][k]['updates_s']:.1f}" for k in REFRESH))
            print("  Lowest/s    " + "   ".join(f"{k} {lowest_rate(samples, k):.1f}" for k in REFRESH))
            print("  Max gap ms  " + "   ".join(f"{k} {report['refresh'][k]['max_gap_ms']:.2f}" for k in REFRESH))
            print("  Long/total  " + "   ".join(f"{k} {gap_totals(samples, k)}" for k in REFRESH))
            show_display_details(report)


def show_display_details(report):
    if comparable_refresh(report):
        timings = []
        for name in REFRESH:
            gap, delivery = callback_timing(report["samples"], name)
            timings.append(f"{name} {gap:.2f}/{delivery:.2f}")
        print("  NSH P95 ms (callback interval / delivery)  " + "   ".join(timings))
    row = report["refresh"]["graph"]
    if "zoom_first_ms" in row:
        print(f"  Zoom to 100%   First pose {row['zoom_first_ms']:.2f} ms "
              f"(max {row['zoom_worst_first_ms']:.2f} ms)   Max gap in first second {row['zoom_max_gap_ms']:.2f} ms")
    if "peak_through_mib" not in row:
        return
    # macOS reports a lifetime high-water mark. An earlier peak can carry into a later pass.
    peaks = [run["refresh"]["graph"]["peak_bytes"] / MIB for run in report["samples"]]
    print(f"  Graph at 100%   CPU {row['cpu_pct']:.1f}%   End {row['end_mib']:.1f} MiB   "
          f"Peak through pass {row['peak_through_mib']:.1f} MiB (max {max(peaks):.1f} MiB)")


def show(current, baseline, runs=()):
    samples = [metrics(run) for run in runs]
    header = f"{'Metric':<24}{'Median':>12}"
    if len(samples) > 1:
        header += f"{'Min':>11}{'Max':>11}"
    if baseline is not None:
        header += f"{'Baseline':>14}{'Change':>11}"
    print(header)
    for name, value in current.items():
        item = f"{name:<24}{value:>12.2f}"
        if len(samples) > 1:
            column = [s[name] for s in samples]
            item += f"{min(column):>11.2f}{max(column):>11.2f}"
        if baseline is not None:
            before = baseline[name]
            if name.endswith("_pct"):
                change = f"{value - before:+.2f} pp"
            else:
                change = f"{value / before - 1:+.1%}" if before else "n/a"
            item += f"{before:>14.2f}{change:>11}"
        print(item)


def show_refresh(report):
    baseline = report.get("baseline", {})
    rates = baseline.get("refresh")
    hz = report["environment"]["refresh_hz"]
    print(f"Display passes at a target of {hz} Hz with the NSH monitor off. Rates and P95 are medians.")
    print("Lowest/s is the slowest complete pass. Max gap and Long/total cover all passes.")
    print("Target % compares component updates per second with the display refresh rate.")
    print("Long gaps exceed 1.5 target periods. Counts do not measure display FPS.")
    if rates:
        print("Base/s shows the prior NSH component update rate.")
    column = "    Base/s" if rates else ""
    print(f"Component      Updates/s{column}   Lowest/s   Target %    Gap P95 ms   Max gap ms    Long/total   Callbacks/s")
    for name, row in report["refresh"].items():
        low = lowest_rate(report["samples"], name)
        previous = f"{rates[name]['updates_s']:>10.1f}" if rates else ""
        print(f"{name:<14}{row['updates_s']:>10.1f}{previous}{low:>11.1f}{100 * row['updates_s'] / hz:>11.1f}"
              f"{row['p95_ms']:>14.2f}{row['max_gap_ms']:>13.2f}{gap_totals(report['samples'], name):>14}"
              f"{row['callbacks_s']:>14.1f}")
    if detail := longest_gap(report["samples"]):
        print(detail)
    show_display_details(report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--history", action="store_true", help="List compatible local reports without running the app")
    parser.add_argument("--motion", action="store_true", help="Sample visible scroll changes in the warm-up window")
    parser.add_argument("--refresh", action="store_true",
                        help="Measure component updates at the native display cadence after scoring")
    parser.add_argument("--pressure", type=int, metavar="WORKERS",
                        help="Run CPU workers in the fixture during measured launches or filter history by worker count")
    parser.add_argument("--samples", type=int, help="Measured launches after one warm-up (default 5)")
    parser.add_argument("--baseline", type=Path, help="Prior NSH report (JSON). Defaults to the last matching local report")
    parser.add_argument("--output", type=Path, help="Write a new JSON file instead of the timestamped default")
    args = parser.parse_args()
    if args.history and (args.motion or args.refresh or args.samples is not None
                         or args.baseline is not None or args.output is not None):
        parser.error("Use --history alone or with --pressure.")
    if args.samples is not None and args.samples < 1:
        parser.error("Use at least one measured launch.")
    if args.pressure is not None and not 1 <= args.pressure <= (os.cpu_count() or 1):
        parser.error("Use one or more workers, up to the logical CPU count.")
    count = args.samples or 5
    if sys.platform != "darwin":
        parser.error("Run on macOS with a desktop session.")
    display = environment(history=args.history)
    host = dict(display)
    if args.pressure:
        host["pressure_workers"] = args.pressure
        print(f"Each measured launch uses {args.pressure} CPU workers in the fixture.", flush=True)
    if args.refresh and (host["reduce_motion"] or host["voice_over"]):
        parser.error("Reduce Motion or VoiceOver disables the animations. Run without --refresh.")
    directory = target_directory()
    reports = Path(os.environ.get("DECODEX_BENCHMARK_DIR", directory / "benchmarks"))
    if args.history:
        return history(reports, host)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    commit = output("git", "rev-parse", "HEAD")
    path, baseline = find_baseline(args.baseline, reports, host, args.refresh)
    dest = args.output or reports / f"{stamp}-{commit[:10]}.json"
    if dest.exists():
        parser.error(f"{dest} already exists.")
    report = dict(suite=SUITE, renderer="NSH", revision=commit, started=stamp,
                  dirty=bool(output("git", "status", "--porcelain")), environment=host, samples=[])
    if baseline:
        print("Baseline", path, flush=True)
        # Keep the comparison interpretable even if the original report moves.
        report["baseline"] = {k: baseline[k] for k in ("renderer", "revision", "dirty", "started", "median")
                              if k in baseline}
        if args.refresh and comparable_refresh(baseline):
            report["baseline"]["refresh"] = baseline["refresh"]
        elif args.refresh:
            print("No comparable display passes in the baseline. Comparing standard metrics only.")
    directory.mkdir(parents=True, exist_ok=True)
    with (directory / ".desktop-benchmark.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("A desktop benchmark is already running in this target directory.") from None
        client, server = build(directory)
        with application(client) as binary, active_display(display) as check:
            print("Warm-up with the hidden NSH monitor", flush=True)
            if args.motion:
                report["warmup_frames"], report["warmup_motion"] = observe_warmup(binary, server)
                for name, probe in report["warmup_motion"].items():
                    print(f"Warm-up {name}: {probe['changes']} observed changes in {probe['samples']} samples, "
                          f"P95 gap {probe['gap_p95_ms']:.2f} ms", flush=True)
            else:
                _, report["warmup_frames"] = run_once(binary, server, monitor=True)
            if not report["warmup_frames"]:
                print("Warning. The NSH monitor did not report any frames.", file=sys.stderr)
            check()
            for index in range(count):
                print(f"Sample {index+1} of {count}", flush=True)
                result, _ = run_once(binary, server, refresh_hz=host["refresh_hz"] if args.refresh else None,
                                     workers=args.pressure or 0)
                check()
                report["samples"].append(result)
    if any(run["window"]["scale"] != host["scale"] for run in report["samples"]):
        raise ValueError("The display or system settings changed during the run.")
    report["median"] = medians(report["samples"])
    if args.refresh:
        report["refresh"] = refresh_summary(report["samples"])
    dest.parent.mkdir(exist_ok=True, parents=True)
    data = json.dumps(report, separators=(",", ":"), allow_nan=False)
    with dest.open("x") as stream:
        stream.write(data + "\n")
    show(report["median"], baseline["median"] if baseline else None, report["samples"])
    if args.refresh:
        show_refresh(report)
    print(dest)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as exc:
        if getattr(exc, "stderr", None):
            print(exc.stderr, file=sys.stderr)
        sys.exit(str(exc))
