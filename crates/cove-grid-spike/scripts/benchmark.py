#!/usr/bin/env python3
"""Drive the native grid spike with OS-level input and merge process telemetry."""

from __future__ import annotations

import argparse
import ctypes
import json
import multiprocessing
import os
import queue as queue_module
import statistics
import subprocess
import threading
import time
from pathlib import Path

WINDOW_WIDTH = 1440
WINDOW_HEIGHT = 1000
# The instabox X screen is smaller than the benchmark window. This point is in
# the visible intersection and inside the grid rather than the sidebar chrome.
INPUT_X = 500
INPUT_Y = 500
BENCHMARK_MS = 15_000
BURST_MS = 1_200
PAUSE_MS = 900
STEP_MS = 32
# One X11 wheel click currently reaches iced as two 60 px scroll notifications
# (press and release), reproducing the 120 px logical steps in the Electron baseline.
CLICKS_PER_STEP = 1
CLICK_GAP_MS = 1
XK_ESCAPE = 0xFF1B
XK_RETURN = 0xFF0D
XK_LEFT = 0xFF51
XK_UP = 0xFF52
XK_RIGHT = 0xFF53
XK_DOWN = 0xFF54
KEYSYMS = {
    "Escape": XK_ESCAPE,
    "Return": XK_RETURN,
    "Left": XK_LEFT,
    "Up": XK_UP,
    "Right": XK_RIGHT,
    "Down": XK_DOWN,
}
INTERACTIVE_KEY_SCHEDULE = [
    (2_200, "Return"),
    (5_000, "Right"),
    (8_500, "Down"),
    (13_000, "Escape"),
]
INTERACTIVE_RESIZE_SCHEDULE = [
    (3_500, 1200, 900),
    (7_000, 1440, 1000),
    (10_500, 1100, 850),
    (13_500, 1440, 1000),
]


def realistic_step_plan(duration_ms: int) -> list[tuple[int, int, int]]:
    """Return (offset_ms, burst_index, direction) for each logical 120px step."""
    plan: list[tuple[int, int, int]] = []
    cycle_ms = BURST_MS + PAUSE_MS
    for burst_start in range(0, duration_ms, cycle_ms):
        burst_index = burst_start // cycle_ms
        active_ms = min(BURST_MS, duration_ms - burst_start)
        if active_ms <= 0:
            continue
        count = active_ms // STEP_MS + 1
        direction = 1 if burst_index % 3 == 2 else -1
        for step in range(count):
            plan.append((burst_start + step * STEP_MS, burst_index, direction))
    return plan


class XTest:
    def __init__(self, display: str):
        self.x11 = ctypes.CDLL("libX11.so.6")
        self.xtst = ctypes.CDLL("libXtst.so.6")
        self.x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.x11.XOpenDisplay.restype = ctypes.c_void_p
        self.x11.XFlush.argtypes = [ctypes.c_void_p]
        self.x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        self.xtst.XTestFakeMotionEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        self.xtst.XTestFakeMotionEvent.restype = ctypes.c_int
        self.xtst.XTestFakeButtonEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        self.xtst.XTestFakeButtonEvent.restype = ctypes.c_int
        self.xtst.XTestFakeKeyEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        self.xtst.XTestFakeKeyEvent.restype = ctypes.c_int
        self.x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        self.x11.XKeysymToKeycode.restype = ctypes.c_ubyte
        self.display = self.x11.XOpenDisplay(display.encode())
        if not self.display:
            raise RuntimeError(f"could not open X display {display}")

    def close(self) -> None:
        if self.display:
            self.x11.XCloseDisplay(self.display)
            self.display = None

    def flush(self) -> None:
        self.x11.XFlush(self.display)

    def move(self, x: int, y: int) -> None:
        if not self.xtst.XTestFakeMotionEvent(self.display, 0, x, y, 0):
            raise RuntimeError("XTestFakeMotionEvent failed")
        self.flush()

    def wheel_click(self, button: int) -> None:
        for pressed in (1, 0):
            if not self.xtst.XTestFakeButtonEvent(self.display, button, pressed, 0):
                raise RuntimeError("XTestFakeButtonEvent failed")
        self.flush()

    def key(self, name: str) -> None:
        keysym = KEYSYMS[name]
        keycode = self.x11.XKeysymToKeycode(self.display, keysym)
        if not keycode:
            raise RuntimeError(f"no keycode for {name}")
        for pressed in (1, 0):
            if not self.xtst.XTestFakeKeyEvent(self.display, keycode, pressed, 0):
                raise RuntimeError("XTestFakeKeyEvent failed")
        self.flush()

    def drive_interactive_prelude(self) -> dict:
        """Select a card, open details, navigate, and close details before scrolling."""
        events = []

        def record(action: str, time_ms: float, **extra):
            events.append({"action": action, "timeMs": time_ms, **extra})

        self.move(INPUT_X, INPUT_Y)
        at_ms = time.time() * 1000.0
        self.wheel_click(1)
        record("click", at_ms, x=INPUT_X, y=INPUT_Y)
        time.sleep(0.12)
        at_ms = time.time() * 1000.0
        self.wheel_click(1)
        record("doubleClick", at_ms, x=INPUT_X, y=INPUT_Y)
        time.sleep(0.35)
        at_ms = time.time() * 1000.0
        self.key("Right")
        record("key", at_ms, key="Right")
        time.sleep(0.12)
        at_ms = time.time() * 1000.0
        self.key("Down")
        record("key", at_ms, key="Down")
        time.sleep(0.35)
        at_ms = time.time() * 1000.0
        self.key("Escape")
        record("key", at_ms, key="Escape")
        time.sleep(0.2)

        return {
            "selectionClicks": 2,
            "keyboardNavigationEvents": 2,
            "detailsOpenCloseCycles": 1,
            "events": events,
        }

    def drive_realistic(self, duration_ms: int, include_interactive_keys: bool = False) -> dict:
        plan = realistic_step_plan(duration_ms)
        started_mono = time.monotonic()
        started_epoch_ms = time.time() * 1000.0
        events = []
        interactive_key_events = []
        pending_keys = list(INTERACTIVE_KEY_SCHEDULE) if include_interactive_keys else []
        self.move(INPUT_X, INPUT_Y)

        for index, (offset_ms, burst_index, direction) in enumerate(plan):
            deadline = started_mono + offset_ms / 1000.0
            while True:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    break
                if remaining > 0.003:
                    time.sleep(remaining - 0.002)
                else:
                    time.sleep(0)

            # X11 button 5 scrolls down and button 4 scrolls up.
            button = 5 if direction < 0 else 4
            first_at_ms = time.time() * 1000.0
            for click in range(CLICKS_PER_STEP):
                self.wheel_click(button)
                if click + 1 < CLICKS_PER_STEP:
                    time.sleep(CLICK_GAP_MS / 1000.0)
            events.append(
                {
                    "index": index,
                    "burstIndex": burst_index,
                    "direction": direction,
                    "scheduledOffsetMs": offset_ms,
                    "timeMs": first_at_ms,
                    "latenessMs": (time.monotonic() - started_mono) * 1000.0 - offset_ms,
                }
            )

            while pending_keys and offset_ms >= pending_keys[0][0]:
                _, key_name = pending_keys.pop(0)
                key_injected_at_ms = time.time() * 1000.0
                self.key(key_name)
                interactive_key_events.append(
                    {
                        "action": "key",
                        "key": key_name,
                        "timeMs": key_injected_at_ms,
                        "scheduledOffsetMs": offset_ms,
                    }
                )

        finished_mono = time.monotonic()
        return {
            "pattern": "realistic-xtest",
            "steps": len(plan),
            "physicalClicks": len(plan) * CLICKS_PER_STEP,
            "logicalPixelsPerStep": 120,
            "startedEpochMs": started_epoch_ms,
            "elapsedMs": (finished_mono - started_mono) * 1000.0,
            "events": events,
            "interactiveKeyEvents": interactive_key_events,
            "maxLatenessMs": max((event["latenessMs"] for event in events), default=0.0),
            "p95LatenessMs": percentile([event["latenessMs"] for event in events], 95.0),
            "meanLatenessMs": statistics.mean(event["latenessMs"] for event in events)
            if events
            else 0.0,
        }


def read_threads(pid: int) -> dict[int, dict]:
    threads = {}
    try:
        tasks = list(Path(f"/proc/{pid}/task").iterdir())
    except (FileNotFoundError, ProcessLookupError, PermissionError):
        return threads
    for task in tasks:
        try:
            stat = (task / "stat").read_text()
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
        close = stat.rfind(")")
        if close < 0:
            continue
        name = stat[stat.find("(") + 1 : close]
        parts = stat[close + 2 :].split()
        if len(parts) < 13:
            continue
        try:
            tid = int(task.name)
            threads[tid] = {
                "tid": tid,
                "name": name,
                "cpuJiffies": int(parts[11]) + int(parts[12]),
            }
        except (ValueError, IndexError):
            continue
    return threads


class ProcessSampler:
    def __init__(self, pid: int, interval_ms: int):
        self.pid = pid
        self.interval = interval_ms / 1000.0
        self.samples = []
        self.clock_ticks = os.sysconf("SC_CLK_TCK")
        self._stop = threading.Event()
        self.thread = threading.Thread(target=self._run, daemon=True)

    def read(self) -> dict | None:
        try:
            stat = Path(f"/proc/{self.pid}/stat").read_text()
            status = Path(f"/proc/{self.pid}/status").read_text()
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            return None

        close = stat.rfind(")")
        parts = stat[close + 2 :].split()
        # proc(5): parts[0] is field 3 (state); utime/stime are fields 14/15.
        utime = int(parts[11])
        stime = int(parts[12])
        rss_kib = 0
        for line in status.splitlines():
            if line.startswith("VmRSS:"):
                rss_kib = int(line.split()[1])
                break
        return {
            "time": time.monotonic(),
            "epochMs": time.time() * 1000.0,
            "rssMB": rss_kib / 1024.0,
            "cpuJiffies": utime + stime,
        }

    def sample_now(self, label: str) -> None:
        sample = self.read()
        if sample is not None:
            sample["label"] = label
            self.samples.append(sample)

    def _run(self) -> None:
        while not self._stop.is_set():
            self.sample_now("interval")
            self._stop.wait(self.interval)

    def start(self) -> None:
        self.sample_now("start")
        self.thread_start = read_threads(self.pid)
        self.thread.start()

    def stop(self) -> None:
        if self._stop.is_set():
            return
        self._stop.set()
        self.thread.join(timeout=1.0)
        self.sample_now("end")
        self.thread_end = read_threads(self.pid)

    def summary(self) -> dict:
        if len(self.samples) < 2:
            return {"samples": len(self.samples), "memoryMB": 0.0, "cpuPercent": 0.0}
        first = self.samples[0]
        last = self.samples[-1]
        elapsed = max(1e-9, last["time"] - first["time"])
        cpu = (last["cpuJiffies"] - first["cpuJiffies"]) / self.clock_ticks / elapsed * 100.0
        threads = []
        for tid, end_thread in getattr(self, "thread_end", {}).items():
            start_thread = getattr(self, "thread_start", {}).get(tid)
            if start_thread is None:
                continue
            thread_cpu = (
                (end_thread["cpuJiffies"] - start_thread["cpuJiffies"])
                / self.clock_ticks
                / elapsed
                * 100.0
            )
            if thread_cpu >= 0.1:
                threads.append(
                    {
                        "tid": tid,
                        "name": end_thread["name"],
                        "cpuPercent": thread_cpu,
                    }
                )
        threads.sort(key=lambda thread: thread["cpuPercent"], reverse=True)

        return {
            "samples": len(self.samples),
            "memoryMB": max(sample["rssMB"] for sample in self.samples),
            "endMemoryMB": last["rssMB"],
            "cpuPercent": cpu,
            "elapsedMs": elapsed * 1000.0,
            "threads": threads,
        }


def xdotool(args: list[str], display: str, check: bool = False) -> subprocess.CompletedProcess:
    env = dict(os.environ)
    env["DISPLAY"] = display
    return subprocess.run(
        ["xdotool", *map(str, args)],
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=check,
    )


def command_output(args: list[str], env: dict[str, str]) -> str:
    result = subprocess.run(args, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return result.stdout.strip()


def wait_for_window(pid: int, display: str, timeout: float = 8.0) -> int:
    env = dict(os.environ, DISPLAY=display)
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        output = command_output(["xdotool", "search", "--pid", str(pid)], env)
        ids = [int(part) for part in output.split() if part.isdigit()]
        if ids:
            return ids[-1]
        time.sleep(0.05)
    raise TimeoutError(f"window for pid {pid} did not appear")


def window_size(window_id: int, display: str) -> tuple[int, int]:
    env = dict(os.environ, DISPLAY=display)
    output = command_output(["xwininfo", "-id", str(window_id)], env)
    width = height = 0
    for line in output.splitlines():
        stripped = line.strip()
        if stripped.startswith("Width:"):
            width = int(stripped.split(":", 1)[1])
        elif stripped.startswith("Height:"):
            height = int(stripped.split(":", 1)[1])
    return width, height


def prepare_window(window_id: int, display: str) -> dict:
    env = dict(os.environ, DISPLAY=display)
    # The window manager applies its initial maximize state shortly after map.
    time.sleep(0.5)
    state = command_output(["xprop", "-id", str(window_id), "_NET_WM_STATE"], env)
    xdotool(["windowactivate", window_id], display)
    if "MAXIMIZED" in state:
        xdotool(["key", "alt+F10"], display)
        time.sleep(0.15)
    xdotool(["windowsize", window_id, WINDOW_WIDTH, WINDOW_HEIGHT], display)
    deadline = time.monotonic() + 2.0
    size = window_size(window_id, display)
    while time.monotonic() < deadline and size != (WINDOW_WIDTH, WINDOW_HEIGHT):
        time.sleep(0.05)
        size = window_size(window_id, display)
    return {
        "windowId": window_id,
        "initialState": state,
        "width": size[0],
        "height": size[1],
        "sizeMatches": size == (WINDOW_WIDTH, WINDOW_HEIGHT),
    }


def resize_window_and_wait(
    window_id: int, display: str, width: int, height: int, timeout: float = 1.2
) -> dict:
    xdotool(["windowsize", window_id, width, height], display)
    deadline = time.monotonic() + timeout
    actual = window_size(window_id, display)
    while time.monotonic() < deadline and actual != (width, height):
        time.sleep(0.04)
        actual = window_size(window_id, display)
    return {
        "width": width,
        "height": height,
        "actualWidth": actual[0],
        "actualHeight": actual[1],
        "settled": actual == (width, height),
    }


def resize_schedule_worker(window_id: int, display: str, queue) -> None:
    events: list[dict] = []
    started = time.monotonic()

    for offset_ms, width, height in INTERACTIVE_RESIZE_SCHEDULE:
        deadline = started + offset_ms / 1000.0
        remaining = deadline - time.monotonic()
        if remaining > 0:
            time.sleep(remaining)
        result = resize_window_and_wait(window_id, display, width, height)
        result["scheduledOffsetMs"] = offset_ms
        result["timeMs"] = time.time() * 1000.0
        events.append(result)

    queue.put(events)


def drive_resize_schedule(window_id: int, display: str):
    context = multiprocessing.get_context("spawn")
    queue = context.Queue()
    process = context.Process(
        target=resize_schedule_worker,
        args=(window_id, display, queue),
        daemon=True,
    )
    return process, queue


def percentile(values: list[float], percent: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    rank = round((percent / 100.0) * (len(ordered) - 1))
    return ordered[min(rank, len(ordered) - 1)]


def interaction_message_latency_report(raw: dict, input_report: dict) -> dict:
    prelude = input_report.get("interactivePrelude", {})
    injected = prelude.get("events", []) + input_report.get("interactiveKeyEvents", [])
    observed = raw.get("interaction", {}).get("log", [])
    latencies = []
    observed_index = 0

    for event in injected:
        expected_action = "click" if event.get("action") in {"click", "doubleClick"} else "key"
        expected_key = event.get("key")
        match_index = None
        for index in range(observed_index, len(observed)):
            candidate = observed[index]
            if candidate.get("action") != expected_action:
                continue
            if expected_action == "key" and candidate.get("key") != expected_key:
                continue
            match_index = index
            break

        if match_index is None:
            continue

        observed_event = observed[match_index]
        observed_index = match_index + 1
        latencies.append(
            {
                "action": event.get("action"),
                "key": expected_key,
                "ms": observed_event.get("systemTimeMs", 0) - event.get("timeMs", 0),
            }
        )

    values = [entry["ms"] for entry in latencies]
    return {
        "count": len(values),
        "meanMs": statistics.mean(values) if values else None,
        "maxMs": max(values) if values else None,
        "p95Ms": percentile(values, 95.0) if values else None,
        "events": latencies,
    }


def merge_run(raw_path: Path, process: dict, input_report: dict, window: dict, frame_clock: bool) -> dict:
    raw = json.loads(raw_path.read_text())
    raw["frameClockEnabled"] = frame_clock
    raw["process"] = process
    input_summary = {key: value for key, value in input_report.items() if key != "events"}
    input_summary["interactionMessageLatency"] = interaction_message_latency_report(raw, input_report)
    raw["input"] = input_summary
    raw["windowPreparation"] = window
    raw["validity"] = validity_report(raw, process, input_report, window)
    return raw


def interaction_latency_report_count(raw: dict) -> int:
    return len(raw.get("input", {}).get("interactionMessageLatency", {}).get("events", []))


def validity_report(raw: dict, process: dict, input_report: dict, window: dict) -> dict:
    warnings = []
    expected = input_report["steps"]
    scroll = raw.get("scroll", {})
    frames = raw.get("frames", {})
    if not window.get("sizeMatches"):
        warnings.append("benchmark window did not settle at 1440x1000")
    if "interactivePrelude" in input_report:
        # Resize stress intentionally perturbs the X server and process scheduler. Judge
        # interactive dose integrity by its distribution rather than one transient outlier.
        if input_report.get("meanLatenessMs", 0.0) > 5.0 or input_report.get("p95LatenessMs", 0.0) > 10.0:
            warnings.append("interactive input injection timing distribution was too loose")
    elif input_report.get("maxLatenessMs", 0.0) > 10.0:
        warnings.append("input injection was more than 10 ms late")
    if scroll.get("events", 0) == 0:
        warnings.append("application observed no scroll events")
    if scroll.get("movementPx", 0.0) < 1000.0:
        warnings.append("application scroll movement was implausibly small")
    if raw.get("frameClockEnabled") and frames.get("count", 0) < expected:
        warnings.append("frame clock sample count is implausibly low")
    if process.get("samples", 0) < 100:
        warnings.append("process sample count is low")

    if "interactivePrelude" in input_report:
        interaction = raw.get("interaction", {})
        resize = raw.get("resize", {})
        preview = raw.get("preview", {})
        resize_events = input_report.get("resizeEvents", [])
        if interaction.get("selectionEvents", 0) < 2:
            warnings.append("interactive click selection was not observed")
        if interaction.get("keyboardSelectionEvents", 0) < 4:
            warnings.append("interactive keyboard navigation was not observed")
        if interaction.get("detailsOpened", 0) < 2 or interaction.get("detailsClosed", 0) < 2:
            warnings.append("details open/close cycle was not observed")
        if preview.get("decodeCompleted", 0) < 1 or preview.get("decodeErrors", 0) != 0:
            warnings.append("details preview decode was incomplete or failed")
        expected_latency_samples = len(input_report.get("interactivePrelude", {}).get("events", [])) + len(
            input_report.get("interactiveKeyEvents", [])
        )
        if interaction_latency_report_count(raw) != expected_latency_samples:
            warnings.append("interaction message latency instrumentation was incomplete")
        if resize.get("thumbnailDecodeInvalidations", 0) < 1:
            warnings.append("resize stress did not invalidate thumbnail sizing")
        if len(resize_events) != len(INTERACTIVE_RESIZE_SCHEDULE):
            warnings.append("resize stress schedule did not complete")
        elif not all(event.get("settled") for event in resize_events):
            warnings.append("one or more resize stress steps did not settle")
    return {"warnings": warnings, "valid": not warnings}


def median_aggregate(runs: list[dict]) -> dict:
    def values(path):
        result = []
        for run in runs:
            current = run
            for part in path:
                current = current.get(part, {})
            if isinstance(current, (int, float)) and not isinstance(current, bool):
                result.append(float(current))
        return result

    def med(path):
        found = values(path)
        return statistics.median(found) if found else None

    keys = {
        "memoryMB": ("process", "memoryMB"),
        "cpuPercent": ("process", "cpuPercent"),
        "scanMs": ("corpus", "scanMs"),
        "firstImageMs": ("images", "firstImageMs"),
        "decodeStarted": ("images", "decodeStarted"),
        "decodeCompleted": ("images", "decodeCompleted"),
        "thumbnailCacheHighWater": ("images", "thumbnailCacheHighWater"),
        "scrollEvents": ("scroll", "events"),
        "scrollMovementPx": ("scroll", "movementPx"),
        "scrollEndTopPx": ("scroll", "endTop"),
        "scrollMaxTopPx": ("scroll", "maxTop"),
        "frameCount": ("frames", "count"),
        "frameMeanMs": ("frames", "meanMs"),
        "frameP50Ms": ("frames", "p50Ms"),
        "frameP95Ms": ("frames", "p95Ms"),
        "frameP99Ms": ("frames", "p99Ms"),
        "frameMaxMs": ("frames", "maxMs"),
        "framesOver32Ms": ("frames", "gapsOver32Ms"),
        "framesOver50Ms": ("frames", "gapsOver50Ms"),
        "redrawCount": ("redraws", "count"),
        "redrawMeanMs": ("redraws", "meanMs"),
        "redrawP50Ms": ("redraws", "p50Ms"),
        "redrawP95Ms": ("redraws", "p95Ms"),
        "redrawP99Ms": ("redraws", "p99Ms"),
        "redrawMaxMs": ("redraws", "maxMs"),
        "inputSteps": ("input", "steps"),
        "inputMaxLatenessMs": ("input", "maxLatenessMs"),
        "inputP95LatenessMs": ("input", "p95LatenessMs"),
        "inputMeanLatenessMs": ("input", "meanLatenessMs"),
        "interactionMessageLatencyCount": ("input", "interactionMessageLatency", "count"),
        "interactionMessageLatencyMeanMs": ("input", "interactionMessageLatency", "meanMs"),
        "interactionMessageLatencyP95Ms": ("input", "interactionMessageLatency", "p95Ms"),
        "interactionMessageLatencyMaxMs": ("input", "interactionMessageLatency", "maxMs"),
        "decodeErrors": ("images", "decodeErrors"),
        "decodeCancelled": ("images", "decodeCancelled"),
        "visibleMissingSamples": ("images", "visibleMissingSamples"),
        "visibleFramesWithMissing": ("images", "visibleFramesWithMissing"),
        "meanVisibleMissing": ("images", "meanVisibleMissing"),
        "maxVisibleMissing": ("images", "maxVisibleMissing"),
        "selectionEvents": ("interaction", "selectionEvents"),
        "keyboardSelectionEvents": ("interaction", "keyboardSelectionEvents"),
        "detailsOpened": ("interaction", "detailsOpened"),
        "detailsClosed": ("interaction", "detailsClosed"),
        "resizeEventsObserved": ("resize", "events"),
        "relayouts": ("resize", "relayouts"),
        "thumbnailDecodeInvalidations": ("resize", "thumbnailDecodeInvalidations"),
        "previewDecodeStarted": ("preview", "decodeStarted"),
        "previewDecodeCompleted": ("preview", "decodeCompleted"),
        "previewDecodeErrors": ("preview", "decodeErrors"),
        "previewDecodeCancelled": ("preview", "decodeCancelled"),
    }
    aggregate = {name: med(path) for name, path in keys.items()}
    aggregate["runs"] = len(runs)
    aggregate["validRuns"] = sum(1 for run in runs if run.get("validity", {}).get("valid"))
    aggregate["warnings"] = sorted({
        warning for run in runs for warning in run.get("validity", {}).get("warnings", [])
    })
    return aggregate


def run_once(args, run_index: int) -> dict:
    output_dir = Path(args.output_dir)
    output_dir.mkdir(parents=True, exist_ok=True)
    raw_path = output_dir / f"run{run_index}.json"
    log_path = output_dir / f"run{run_index}.log"
    input_path = output_dir / f"run{run_index}-input-events.json"
    samples_path = output_dir / f"run{run_index}-process-samples.json"
    for path in (raw_path, log_path, input_path, samples_path):
        path.unlink(missing_ok=True)

    binary = Path(args.binary).resolve()
    env = dict(os.environ)
    env["DISPLAY"] = args.display
    env.setdefault("ICED_PRESENT_MODE", "fifo")
    with log_path.open("wb") as log:
        process = subprocess.Popen(
            [
                str(binary),
                "--library",
                str(Path(args.library).resolve()),
                "--benchmark-output",
                str(raw_path),
                "--benchmark-duration-ms",
                str(args.duration_ms + 1_000),
                *(["--frame-clock"] if args.frame_clock else []),
            ],
            stdout=log,
            stderr=log,
            env=env,
        )

    try:
        window_id = wait_for_window(process.pid, args.display)
        window = prepare_window(window_id, args.display)
        time.sleep(args.settle_ms / 1000.0)

        sampler = ProcessSampler(process.pid, args.sample_ms)
        sampler.start()
        xtest = XTest(args.display)
        resize_process = None
        resize_queue = None
        try:
            if args.interactive:
                interactive_prelude = xtest.drive_interactive_prelude()
                resize_process, resize_queue = drive_resize_schedule(window_id, args.display)
                resize_process.start()
            input_report = xtest.drive_realistic(args.duration_ms, include_interactive_keys=args.interactive)
            if resize_process is not None:
                resize_process.join(timeout=3.0)
                if resize_process.is_alive():
                    resize_process.terminate()
                    resize_process.join(timeout=1.0)
                try:
                    resize_events = resize_queue.get(timeout=0.2)
                except queue_module.Empty:
                    resize_events = []
                input_report["interactivePrelude"] = interactive_prelude
                input_report["resizeEvents"] = resize_events
        finally:
            xtest.close()
        sampler.stop()

        try:
            process.wait(timeout=5.0)
        except subprocess.TimeoutExpired:
            process.terminate()
            process.wait(timeout=2.0)
            raise RuntimeError("spike did not close after the benchmark window")
        finally:
            sampler.stop()
    except Exception:
        if process.poll() is None:
            process.terminate()
        raise

    input_path.write_text(json.dumps(input_report["events"], indent=2))
    samples_path.write_text(json.dumps(sampler.samples, indent=2))
    process_summary = sampler.summary()
    process_summary["samplesPath"] = samples_path.name

    if not raw_path.exists():
        log_tail = log_path.read_text(errors="replace")[-4000:] if log_path.exists() else ""
        raise RuntimeError(f"spike did not write {raw_path}; log tail: {log_tail}")

    merged = merge_run(raw_path, process_summary, input_report, window, args.frame_clock)
    raw_path.write_text(json.dumps(merged, indent=2))
    return merged


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--library", required=True)
    parser.add_argument("--binary", default="target/release/cove-grid-spike")
    parser.add_argument("--output-dir", required=True)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--duration-ms", type=int, default=BENCHMARK_MS)
    parser.add_argument("--settle-ms", type=int, default=2_000)
    parser.add_argument("--sample-ms", type=int, default=50)
    parser.add_argument("--display", default=":1")
    parser.add_argument("--frame-clock", action="store_true")
    parser.add_argument("--interactive", action="store_true")
    args = parser.parse_args()

    runs = []
    for index in range(1, args.runs + 1):
        print(f"native grid benchmark run {index}/{args.runs}", flush=True)
        runs.append(run_once(args, index))

    aggregate = median_aggregate(runs)
    output = {
        "schemaVersion": 2,
        "implementation": "iced-0.14 interactive native waterfall grid slice",
        "method": {
            "window": {"width": WINDOW_WIDTH, "height": WINDOW_HEIGHT},
            "input": "120px logical wheel steps every 32ms in 1.2s bursts with 0.9s pauses; every third burst reverses upward; interactive mode adds click selection, keyboard navigation, details open/close, keyboard input during scrolling, and timed viewport resizes; keyboard ensure-visible behavior can add programmatic scroll movement beyond the wheel dose",
            "frameClock": "16.666667ms application timer driving repaints, used as a conservative 60Hz rAF analogue on Xvnc; redraw intervals are additionally sampled from custom grid draw invocation timestamps without inducing repaints",
            "process": "single Rust process RSS and aggregate thread CPU from /proc",
        },
        "aggregate": aggregate,
        "runPaths": [f"run{index}.json" for index in range(1, args.runs + 1)],
    }
    aggregate_path = Path(args.output_dir) / "aggregate.json"
    aggregate_path.write_text(json.dumps(output, indent=2))
    print(json.dumps(aggregate, indent=2))
    print(f"wrote {aggregate_path}")


if __name__ == "__main__":
    main()
