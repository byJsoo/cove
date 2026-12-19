#!/usr/bin/env python3
"""Drive the native grid spike with OS-level input and merge process telemetry."""

from __future__ import annotations

import argparse
import ctypes
import json
import multiprocessing
import os
import platform as platform_module
import sys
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
WHEEL_DELTA = 120
# macOS mouse-wheel input is line-based. iced scrolls one line by 60 logical px,
# so two lines reproduce the same 120 px step as the Electron benchmark.
MAC_WHEEL_LINES_PER_STEP = 2
XK_ESCAPE = 0xFF1B
XK_RETURN = 0xFF0D
XK_LEFT = 0xFF51
XK_UP = 0xFF52
XK_RIGHT = 0xFF53
XK_DOWN = 0xFF54
XK_INSERT = 0xFF63
KEYSYMS = {
    "Escape": XK_ESCAPE,
    "Return": XK_RETURN,
    "Left": XK_LEFT,
    "Up": XK_UP,
    "Right": XK_RIGHT,
    "Down": XK_DOWN,
    "Insert": XK_INSERT,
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
# System Events reports the outer macOS window frame. A standard titled window
# leaves 32 logical px of that height to the titlebar; benchmark dimensions are
# content/viewport targets so Electron and native windows can be matched.
MAC_TITLEBAR_HEIGHT = 32


def interactive_resize_schedule(width: int, height: int) -> list[tuple[int, int, int]]:
    """Scale the resize stress to the configured content-size baseline."""
    return [
        (3_500, round(width * 5 / 6), round(height * 9 / 10)),
        (7_000, width, height),
        (10_500, round(width * 55 / 72), round(height * 17 / 20)),
        (13_500, width, height),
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


class InputDriver:
    """Shared high-level benchmark driving for OS-level input implementations."""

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

            # Preserve the X11 button-number convention across platform drivers.
            # Button 5 is the downward direction and button 4 is upward.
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
            "pattern": self.PATTERN,
            "steps": len(plan),
            "physicalClicks": len(plan) * CLICKS_PER_STEP,
            "macScrollSign": getattr(self, "scroll_sign", None),
            "macScrollMode": getattr(self, "scroll_mode", None),
            "macScrollWheelCount": getattr(self, "scroll_wheel_count", None),
            "macScrollSource": getattr(self, "scroll_source_mode", None),
            "macScrollLocation": getattr(self, "scroll_location", None),
            "macScrollTap": getattr(self, "scroll_tap", None),
            "macScrollUserData": getattr(self, "scroll_user_data", None),
            "logicalPixelsPerStep": WHEEL_DELTA,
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



class XTest(InputDriver):
    PATTERN = "realistic-xtest"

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




class CGPoint(ctypes.Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]


class MacInput(InputDriver):
    """CoreGraphics input injection with the same small interface as XTest."""

    PATTERN = "realistic-cgevent"

    KEYCODES = {
        "Escape": 53,
        "Return": 36,
        "Left": 123,
        "Right": 124,
        "Down": 125,
        "Up": 126,
        "Insert": 0x72,
    }

    def __init__(
        self,
        scroll_sign: int = -1,
        scroll_mode: str = "line",
        scroll_wheel_count: int = 2,
        scroll_source: str = "none",
        scroll_location: bool = True,
        scroll_tap: str = "hid",
        scroll_user_data: int = 0,
    ):
        self.scroll_sign = scroll_sign
        self.scroll_mode = scroll_mode
        self.scroll_wheel_count = scroll_wheel_count
        self.scroll_source_mode = scroll_source
        self.scroll_location = scroll_location
        self.scroll_tap = scroll_tap
        self.scroll_user_data = scroll_user_data
        self.coregraphics = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        self.corefoundation = ctypes.CDLL(
            "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation"
        )
        self.coregraphics.CGEventCreateMouseEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            CGPoint,
            ctypes.c_uint32,
        ]
        self.coregraphics.CGEventCreateMouseEvent.restype = ctypes.c_void_p
        self.coregraphics.CGEventCreateKeyboardEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint16,
            ctypes.c_bool,
        ]
        self.coregraphics.CGEventCreateKeyboardEvent.restype = ctypes.c_void_p
        self.coregraphics.CGEventCreateScrollWheelEvent2.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            ctypes.c_uint32,
            ctypes.c_int32,
            ctypes.c_int32,
            ctypes.c_int32,
        ]
        self.coregraphics.CGEventCreateScrollWheelEvent2.restype = ctypes.c_void_p
        self.coregraphics.CGEventSetIntegerValueField.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            ctypes.c_int64,
        ]
        self.coregraphics.CGEventSetIntegerValueField.restype = None
        self.coregraphics.CGEventSetLocation.argtypes = [ctypes.c_void_p, CGPoint]
        self.coregraphics.CGEventSetLocation.restype = None
        self.coregraphics.CGEventSetTimestamp.argtypes = [ctypes.c_void_p, ctypes.c_double]
        self.coregraphics.CGEventSetTimestamp.restype = None
        self.coregraphics.CGEventSourceCreate.argtypes = [ctypes.c_int32]
        self.coregraphics.CGEventSourceCreate.restype = ctypes.c_void_p
        self.coregraphics.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
        self.coregraphics.CGEventPost.restype = None
        self.corefoundation.CFRelease.argtypes = [ctypes.c_void_p]
        self.corefoundation.CFRelease.restype = None

        preflight = getattr(self.coregraphics, "CGPreflightPostEventAccess", None)
        request = getattr(self.coregraphics, "CGRequestPostEventAccess", None)
        if preflight is not None and request is not None:
            preflight.argtypes = []
            preflight.restype = ctypes.c_bool
            request.argtypes = []
            request.restype = ctypes.c_bool
            if not preflight():
                request()
                deadline = time.monotonic() + 15.0
                while time.monotonic() < deadline and not preflight():
                    time.sleep(0.25)
                if not preflight():
                    raise RuntimeError(
                        "macOS Input Monitoring/Accessibility permission is required for CGEvent input injection"
                    )

        source_states = {"none": None, "hid": 1, "private": -1}
        source_state = source_states[scroll_source]
        self.event_source = (
            self.coregraphics.CGEventSourceCreate(source_state) if source_state is not None else None
        )
        self.x = INPUT_X
        self.y = INPUT_Y
        self.last_left_click_mono = None

    def close(self) -> None:
        if self.event_source:
            self.corefoundation.CFRelease(self.event_source)
            self.event_source = None

    def _post(self, event, tap: int = 0) -> None:
        if not event:
            raise RuntimeError("CoreGraphics event creation failed")
        # kCGHIDEventTap is 0 and kCGSessionEventTap is 1.
        self.coregraphics.CGEventPost(tap, event)
        self.corefoundation.CFRelease(event)

    def move(self, x: int, y: int) -> None:
        self.x = x
        self.y = y
        # kCGEventMouseMoved is 5.
        event = self.coregraphics.CGEventCreateMouseEvent(None, 5, CGPoint(x, y), 0)
        self._post(event)

    def _left_click(self) -> None:
        point = CGPoint(self.x, self.y)
        now = time.monotonic()
        click_state = (
            2
            if self.last_left_click_mono is not None and now - self.last_left_click_mono <= 0.5
            else 1
        )
        self.last_left_click_mono = now
        # kCGEventLeftMouseDown/Up are 1/2 and kCGMouseButtonLeft is 0;
        # kCGMouseEventClickState is field 1.
        for event_type in (1, 2):
            event = self.coregraphics.CGEventCreateMouseEvent(None, event_type, point, 0)
            if event:
                self.coregraphics.CGEventSetIntegerValueField(event, 1, click_state)
            self._post(event)

    def _scroll(self, delta_lines: int) -> None:
        # kCGScrollEventUnitPixel is 0 and kCGScrollEventUnitLine is 1; wheel1 is
        # vertical. iced turns one line into 60 logical px of movement.
        units = 1 if self.scroll_mode == "line" else 0
        delta = delta_lines if units == 1 else delta_lines * 60
        event = self.coregraphics.CGEventCreateScrollWheelEvent2(
            self.event_source,
            units,
            self.scroll_wheel_count,
            delta,
            0,
            0,
        )
        if event:
            if self.scroll_location:
                self.coregraphics.CGEventSetLocation(event, CGPoint(self.x, self.y))
            if self.scroll_user_data:
                # kCGEventSourceUserData is field 42.
                self.coregraphics.CGEventSetIntegerValueField(event, 42, self.scroll_user_data)
            if self.scroll_mode == "continuous":
                # kCGScrollWheelEventIsContinuous is field 88 and
                # kCGScrollWheelEventScrollPhase is field 99. A nonzero
                # timestamp is required for continuous events to convert into NSEvent.
                self.coregraphics.CGEventSetIntegerValueField(event, 88, 1)
                self.coregraphics.CGEventSetIntegerValueField(event, 99, 4)
                self.coregraphics.CGEventSetTimestamp(event, 1.0)
        self._post(event, tap=1 if self.scroll_tap == "session" else 0)

    def wheel_click(self, button: int) -> None:
        """Map the Linux button convention used by the harness onto CoreGraphics."""
        if button == 1:
            self._left_click()
        elif button == 4:
            self._scroll(-MAC_WHEEL_LINES_PER_STEP * self.scroll_sign)
        elif button == 5:
            self._scroll(MAC_WHEEL_LINES_PER_STEP * self.scroll_sign)
        else:
            raise RuntimeError(f"unsupported macOS synthetic button {button}")

    def key(self, name: str) -> None:
        keycode = self.KEYCODES[name]
        for pressed in (True, False):
            event = self.coregraphics.CGEventCreateKeyboardEvent(None, keycode, pressed)
            self._post(event)



class ProcTaskInfo(ctypes.Structure):
    _fields_ = [
        ("pti_virtual_size", ctypes.c_uint64),
        ("pti_resident_size", ctypes.c_uint64),
        ("pti_total_user", ctypes.c_uint64),
        ("pti_total_system", ctypes.c_uint64),
        ("pti_threads_user", ctypes.c_uint64),
        ("pti_threads_system", ctypes.c_uint64),
        ("pti_policy", ctypes.c_int32),
        ("pti_faults", ctypes.c_int32),
        ("pti_pageins", ctypes.c_int32),
        ("pti_cow_faults", ctypes.c_int32),
        ("pti_messages_sent", ctypes.c_int32),
        ("pti_messages_received", ctypes.c_int32),
        ("pti_syscalls_mach", ctypes.c_int32),
        ("pti_syscalls_unix", ctypes.c_int32),
        ("pti_csw", ctypes.c_int32),
        ("pti_threadnum", ctypes.c_int32),
        ("pti_numrunning", ctypes.c_int32),
        ("pti_priority", ctypes.c_int32),
    ]


class MachTimebaseInfo(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


class RusageInfoV4(ctypes.Structure):
    _fields_ = [("ri_uuid", ctypes.c_uint8 * 16)] + [
        (name, ctypes.c_uint64)
        for name in [
            "ri_user_time",
            "ri_system_time",
            "ri_pkg_idle_wkups",
            "ri_interrupt_wkups",
            "ri_pageins",
            "ri_wired_size",
            "ri_resident_size",
            "ri_phys_footprint",
            "ri_proc_start_abstime",
            "ri_proc_exit_abstime",
            "ri_child_user_time",
            "ri_child_system_time",
            "ri_child_pkg_idle_wkups",
            "ri_child_interrupt_wkups",
            "ri_child_pageins",
            "ri_child_elapsed_abstime",
            "ri_diskio_bytesread",
            "ri_diskio_byteswritten",
            "ri_cpu_time_qos_default",
            "ri_cpu_time_qos_maintenance",
            "ri_cpu_time_qos_background",
            "ri_cpu_time_qos_utility",
            "ri_cpu_time_qos_legacy",
            "ri_cpu_time_qos_user_initiated",
            "ri_cpu_time_qos_user_interactive",
            "ri_billed_system_time",
            "ri_serviced_system_time",
            "ri_logical_writes",
            "ri_lifetime_max_phys_footprint",
            "ri_instructions",
            "ri_cycles",
            "ri_billed_energy",
            "ri_serviced_energy",
            "ri_interval_max_phys_footprint",
            "ri_runnable_time",
        ]
    ]


_MAC_PROC_INTERFACE = None


def mac_proc_interface():
    global _MAC_PROC_INTERFACE
    if _MAC_PROC_INTERFACE is not None:
        return _MAC_PROC_INTERFACE

    libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
    libsystem = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    libproc.proc_pidinfo.argtypes = [
        ctypes.c_int,
        ctypes.c_int,
        ctypes.c_uint64,
        ctypes.c_void_p,
        ctypes.c_int,
    ]
    libproc.proc_pidinfo.restype = ctypes.c_int
    libsystem.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
    libsystem.proc_pid_rusage.restype = ctypes.c_int
    libsystem.mach_timebase_info.argtypes = [ctypes.POINTER(MachTimebaseInfo)]
    libsystem.mach_timebase_info.restype = ctypes.c_int
    timebase = MachTimebaseInfo()
    if libsystem.mach_timebase_info(ctypes.byref(timebase)) != 0 or timebase.denom == 0:
        raise RuntimeError("mach_timebase_info failed")
    _MAC_PROC_INTERFACE = (libproc, libsystem, timebase.numer / timebase.denom)
    return _MAC_PROC_INTERFACE


def read_mac_process_sample(pid: int) -> dict | None:
    try:
        libproc, libsystem, timebase_scale = mac_proc_interface()
        info = ProcTaskInfo()
        written = libproc.proc_pidinfo(
            pid,
            4,  # PROC_PIDTASKINFO
            0,
            ctypes.byref(info),
            ctypes.sizeof(info),
        )
    except (OSError, AttributeError):
        return None
    if written != ctypes.sizeof(info):
        return None

    rusage = RusageInfoV4()
    if libsystem.proc_pid_rusage(pid, 4, ctypes.byref(rusage)) != 0:
        return None

    cpu_ns = (info.pti_total_user + info.pti_total_system) * timebase_scale
    return {
        "time": time.monotonic(),
        "epochMs": time.time() * 1000.0,
        # Keep the internal sample key stable, but on macOS this is physical footprint
        # so it is comparable with the Electron benchmark's macOS memory metric.
        "rssMB": rusage.ri_phys_footprint / (1024.0 * 1024.0),
        "residentMB": info.pti_resident_size / (1024.0 * 1024.0),
        "memoryKind": "physicalFootprint",
        "cpuSeconds": cpu_ns / 1_000_000_000.0,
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
        if sys.platform == "darwin":
            return read_mac_process_sample(self.pid)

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
            "cpuSeconds": (utime + stime) / self.clock_ticks,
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
        cpu = (last["cpuSeconds"] - first["cpuSeconds"]) / elapsed * 100.0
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
        "targetWidth": WINDOW_WIDTH,
        "targetHeight": WINDOW_HEIGHT,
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



def osascript(script: str) -> str:
    result = subprocess.run(
        ["osascript", "-e", script],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if result.returncode != 0:
        raise RuntimeError(result.stderr.strip() or "osascript failed")
    return result.stdout.strip()


def mac_window_frame(pid: int) -> dict | None:
    script = f'''
tell application "System Events"
    if not exists (first process whose unix id is {pid}) then
        error "process not found"
    end if
    tell (first process whose unix id is {pid})
        if (count of windows) is 0 then
            error "window not found"
        end if
        tell window 1
            set p to position
            set s to size
        end tell
        return (item 1 of p as text) & "," & (item 2 of p as text) & "," & (item 1 of s as text) & "," & (item 2 of s as text)
    end tell
end tell
'''
    try:
        output = osascript(script)
    except RuntimeError:
        return None
    try:
        values = [int(float(part.strip())) for part in output.split(",")]
    except ValueError:
        return None
    if len(values) != 4:
        return None
    return {"x": values[0], "y": values[1], "width": values[2], "height": values[3]}


def mac_configure_window(pid: int, width: int | None = None, height: int | None = None) -> None:
    size_lines = ""
    if width is not None and height is not None:
        size_lines = f"\n        set size of window 1 to {{{width}, {height + MAC_TITLEBAR_HEIGHT}}}"
    script = f'''
tell application "System Events"
    tell (first process whose unix id is {pid})
        set frontmost to true
        set position of window 1 to {{0, 0}}{size_lines}
    end tell
end tell
'''
    osascript(script)


def wait_for_window_mac(pid: int, timeout: float = 8.0) -> int:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if mac_window_frame(pid) is not None:
            return pid
        time.sleep(0.05)
    raise TimeoutError(f"macOS window for pid {pid} did not appear")


def prepare_window_mac(pid: int) -> dict:
    time.sleep(0.5)
    mac_configure_window(pid, WINDOW_WIDTH, WINDOW_HEIGHT)
    deadline = time.monotonic() + 2.0
    expected_frame = (WINDOW_WIDTH, WINDOW_HEIGHT + MAC_TITLEBAR_HEIGHT)
    frame = mac_window_frame(pid) or {"x": 0, "y": 0, "width": 0, "height": 0}
    while time.monotonic() < deadline and (frame["width"], frame["height"]) != expected_frame:
        time.sleep(0.06)
        frame = mac_window_frame(pid) or frame
    return {
        "windowId": pid,
        "initialState": "macos-system-events",
        "targetWidth": WINDOW_WIDTH,
        "targetHeight": WINDOW_HEIGHT,
        "x": frame["x"],
        "y": frame["y"],
        "width": frame["width"],
        "height": frame["height"],
        "sizeMatches": (frame["width"], frame["height"]) == expected_frame,
    }


def resize_window_and_wait_mac(pid: int, width: int, height: int, timeout: float = 1.2) -> dict:
    mac_configure_window(pid, width, height)
    deadline = time.monotonic() + timeout
    expected_frame = (width, height + MAC_TITLEBAR_HEIGHT)
    frame = mac_window_frame(pid) or {"width": 0, "height": 0}
    while time.monotonic() < deadline and (frame["width"], frame["height"]) != expected_frame:
        time.sleep(0.06)
        frame = mac_window_frame(pid) or frame
    return {
        "width": width,
        "height": height,
        "actualWidth": frame["width"],
        "actualHeight": frame["height"],
        "settled": (frame["width"], frame["height"]) == expected_frame,
    }


def wait_for_window_platform(pid: int, display: str) -> int:
    if sys.platform == "darwin":
        return wait_for_window_mac(pid)
    return wait_for_window(pid, display)


def prepare_window_platform(window_id: int, display: str) -> dict:
    if sys.platform == "darwin":
        return prepare_window_mac(window_id)
    return prepare_window(window_id, display)


def resize_window_and_wait_platform(window_id: int, display: str, width: int, height: int) -> dict:
    if sys.platform == "darwin":
        return resize_window_and_wait_mac(window_id, width, height)
    return resize_window_and_wait(window_id, display, width, height)


def resize_schedule_worker(window_id: int, display: str, schedule: list[tuple[int, int, int]], queue) -> None:
    events: list[dict] = []
    started = time.monotonic()

    try:
        for offset_ms, width, height in schedule:
            deadline = started + offset_ms / 1000.0
            remaining = deadline - time.monotonic()
            if remaining > 0:
                time.sleep(remaining)
            result = resize_window_and_wait_platform(window_id, display, width, height)
            result["scheduledOffsetMs"] = offset_ms
            result["timeMs"] = time.time() * 1000.0
            events.append(result)
        queue.put({"events": events})
    except Exception as error:
        queue.put({"events": events, "error": str(error)})


def drive_resize_schedule(window_id: int, display: str, schedule: list[tuple[int, int, int]]):
    context = multiprocessing.get_context("spawn")
    queue = context.Queue()
    process = context.Process(
        target=resize_schedule_worker,
        args=(window_id, display, schedule, queue),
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


def input_window_process_summary(samples: list[dict], input_report: dict) -> dict | None:
    started_epoch = input_report.get("startedEpochMs")
    elapsed_ms = input_report.get("elapsedMs")
    if started_epoch is None or elapsed_ms is None:
        return None
    end_epoch = started_epoch + elapsed_ms
    windowed = [
        sample
        for sample in samples
        if started_epoch <= sample.get("epochMs", 0.0) <= end_epoch
    ]
    if len(windowed) < 2:
        return None

    first = windowed[0]
    last = windowed[-1]
    elapsed = max(1e-9, last["time"] - first["time"])
    return {
        "samples": len(windowed),
        "memoryMB": max(sample["rssMB"] for sample in windowed),
        "endMemoryMB": last["rssMB"],
        "cpuPercent": (last["cpuSeconds"] - first["cpuSeconds"]) / elapsed * 100.0,
        "elapsedMs": elapsed * 1000.0,
        "measurementWindow": {
            "startEpochMs": started_epoch,
            "endEpochMs": end_epoch,
            "basis": "measured wheel-input window",
        },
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
        warnings.append(
            "benchmark window did not settle at "
            f"{window.get('targetWidth', WINDOW_WIDTH)}x{window.get('targetHeight', WINDOW_HEIGHT)}"
        )
    if "interactivePrelude" in input_report:
        # Resize stress intentionally perturbs the window server and process scheduler.
        # Judge interactive dose integrity by its distribution rather than one transient outlier.
        if input_report.get("meanLatenessMs", 0.0) > 5.0 or input_report.get("p95LatenessMs", 0.0) > 10.0:
            warnings.append("interactive input injection timing distribution was too loose")
    elif (
        input_report.get("meanLatenessMs", 0.0) > 5.0
        or input_report.get("p95LatenessMs", 0.0) > 10.0
        or input_report.get("maxLatenessMs", 0.0) > 30.0
    ):
        warnings.append("input injection timing distribution was too loose")
    if not raw.get("benchmarkArmed", True):
        warnings.append("benchmark arming key was not observed")
    if scroll.get("events", 0) == 0:
        warnings.append("application observed no scroll events")
    if scroll.get("movementPx", 0.0) < 1000.0:
        warnings.append("application scroll movement was implausibly small")
    prearm_threshold = 1000.0 if "interactivePrelude" in input_report else 50.0
    if scroll.get("prearmMovementPx", 0.0) > prearm_threshold:
        warnings.append("substantial scrolling activity was observed before benchmark arming")
    started_epoch = input_report.get("startedEpochMs")
    first_movement = next(
        (entry for entry in raw.get("scrollLog", []) if entry.get("top", 0.0) != 0.0),
        None,
    )
    if started_epoch is not None and first_movement is not None:
        first_movement_latency = first_movement["systemTimeMs"] - started_epoch
        if first_movement_latency > 2500.0:
            warnings.append("first scrolling movement started late; check input focus and macOS scroll direction")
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
        if input_report.get("resizeError"):
            warnings.append("resize stress worker failed")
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
    arm_path = output_dir / f"run{run_index}.arm"
    for path in (raw_path, log_path, input_path, samples_path, arm_path):
        path.unlink(missing_ok=True)

    binary = Path(args.binary).resolve()
    env = dict(os.environ)
    if sys.platform != "darwin":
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
                "--benchmark-arm-file",
                str(arm_path),
                "--window-width",
                str(args.window_width),
                "--window-height",
                str(args.window_height),
                *(["--frame-clock"] if args.frame_clock else []),
            ],
            stdout=log,
            stderr=log,
            env=env,
        )

    try:
        window_id = wait_for_window_platform(process.pid, args.display)
        window = prepare_window_platform(window_id, args.display)
        time.sleep(args.settle_ms / 1000.0)

        sampler = ProcessSampler(process.pid, args.sample_ms)
        sampler.start()
        input_driver = (
            MacInput(
                args.mac_scroll_sign,
                scroll_mode=args.mac_scroll_mode,
                scroll_wheel_count=args.mac_scroll_wheel_count,
                scroll_source=args.mac_scroll_source,
                scroll_location=not args.mac_scroll_no_location,
                scroll_tap=args.mac_scroll_tap,
                scroll_user_data=args.mac_scroll_user_data,
            )
            if sys.platform == "darwin"
            else XTest(args.display)
        )
        resize_process = None
        resize_queue = None
        try:
            if args.interactive:
                interactive_prelude = input_driver.drive_interactive_prelude()
                resize_process, resize_queue = drive_resize_schedule(
                    window_id,
                    args.display,
                    interactive_resize_schedule(args.window_width, args.window_height),
                )
                resize_process.start()
            benchmark_armed_at_ms = time.time() * 1000.0
            arm_path.touch()
            time.sleep(0.1)
            input_report = input_driver.drive_realistic(args.duration_ms, include_interactive_keys=args.interactive)
            input_report["benchmarkArm"] = {"file": str(arm_path), "timeMs": benchmark_armed_at_ms}
            if resize_process is not None:
                resize_process.join(timeout=3.0)
                if resize_process.is_alive():
                    resize_process.terminate()
                    resize_process.join(timeout=1.0)
                try:
                    resize_payload = resize_queue.get(timeout=0.2)
                except queue_module.Empty:
                    resize_payload = {"events": [], "error": "resize worker produced no result"}
                resize_events = resize_payload.get("events", [])
                input_report["interactivePrelude"] = interactive_prelude
                input_report["resizeEvents"] = resize_events
                if resize_payload.get("error"):
                    input_report["resizeError"] = resize_payload["error"]
        finally:
            input_driver.close()
        sampler.stop()
        input_path.write_text(json.dumps(input_report["events"], indent=2))
        samples_path.write_text(json.dumps(sampler.samples, indent=2))

        try:
            process.wait(timeout=10.0)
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

    process_summary = sampler.summary()
    input_window_summary = input_window_process_summary(sampler.samples, input_report)
    if input_window_summary is not None:
        process_summary["fullRunCpuPercent"] = process_summary["cpuPercent"]
        process_summary["fullRunMemoryMB"] = process_summary["memoryMB"]
        process_summary.update(input_window_summary)
        process_summary["cpuMeasurement"] = "inputWindow"
    process_summary["samplesPath"] = samples_path.name

    if not raw_path.exists():
        log_tail = log_path.read_text(errors="replace")[-4000:] if log_path.exists() else ""
        raise RuntimeError(f"spike did not write {raw_path}; log tail: {log_tail}")

    merged = merge_run(raw_path, process_summary, input_report, window, args.frame_clock)
    raw_path.write_text(json.dumps(merged, indent=2))
    return merged


def main() -> None:
    global WINDOW_WIDTH, WINDOW_HEIGHT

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
    parser.add_argument("--mac-scroll-sign", type=int, choices=(-1, 1), default=1)
    parser.add_argument("--mac-scroll-mode", choices=("line", "pixel", "continuous"), default="line")
    parser.add_argument("--mac-scroll-wheel-count", type=int, choices=(1, 2, 3), default=2)
    parser.add_argument("--mac-scroll-source", choices=("none", "hid", "private"), default="none")
    parser.add_argument("--mac-scroll-no-location", action="store_true")
    parser.add_argument("--mac-scroll-tap", choices=("hid", "session"), default="hid")
    parser.add_argument("--mac-scroll-user-data", type=lambda value: int(value, 0), default=0)
    parser.add_argument("--window-width", type=int, default=WINDOW_WIDTH)
    parser.add_argument("--window-height", type=int, default=WINDOW_HEIGHT)
    args = parser.parse_args()
    if args.window_width < 400 or args.window_height < 400:
        parser.error("benchmark window dimensions must be at least 400x400")
    WINDOW_WIDTH = args.window_width
    WINDOW_HEIGHT = args.window_height

    runs = []
    for index in range(1, args.runs + 1):
        print(f"native grid benchmark run {index}/{args.runs}", flush=True)
        runs.append(run_once(args, index))

    aggregate = median_aggregate(runs)
    is_macos = sys.platform == "darwin"
    output = {
        "schemaVersion": 3,
        "implementation": "iced-0.14 interactive native waterfall grid slice",
        "platform": sys.platform,
        "arch": platform_module.machine(),
        "host": {
            "system": platform_module.system(),
            "release": platform_module.release(),
            "machine": platform_module.machine(),
        },
        "method": {
            "window": {"width": runs[0].get("windowPreparation", {}).get("targetWidth", WINDOW_WIDTH), "height": runs[0].get("windowPreparation", {}).get("targetHeight", WINDOW_HEIGHT)},
            "input": (
                "120px logical wheel steps every 32ms in 1.2s bursts with 0.9s pauses; every third burst reverses upward; "
                "interactive mode adds click selection, keyboard navigation, details open/close, keyboard input during scrolling, "
                "and timed viewport resizes; keyboard ensure-visible behavior can add programmatic scroll movement beyond the wheel dose; "
                + ("input injection uses CoreGraphics CGEvents" if is_macos else "input injection uses X11 XTest")
            ),
            "frameClock": "16.666667ms application timer driving repaints, used as a conservative 60Hz rAF analogue; redraw intervals are additionally sampled from custom grid draw invocation timestamps without inducing repaints",
            "process": (
                "single Rust process physical footprint from proc_pid_rusage and CPU from proc_pidinfo"
                if is_macos
                else "single Rust process RSS and aggregate thread CPU from /proc"
            ),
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
