#!/usr/bin/env python3
"""Drive the native grid spike with OS-level input and merge process telemetry."""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import multiprocessing
import os
import platform as platform_module
import sys
import queue as queue_module
import shutil
import signal
import socket
import statistics
import subprocess
import threading
import time
import uuid
from pathlib import Path

WINDOW_WIDTH = 1440
WINDOW_HEIGHT = 1000
# The instabox X screen is smaller than the benchmark window. This point is in
# the visible intersection, inside the grid rather than the sidebar chrome, and
# near the center of the first card so window-decoration offsets cannot place it
# in a masonry gap.
INPUT_X = 325
INPUT_Y = 170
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


def sleep_until(deadline: float) -> None:
    early_wake_s = 0.015 if sys.platform == "darwin" else 0.003
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return
        if remaining > early_wake_s + 0.001:
            time.sleep(remaining - early_wake_s)
        else:
            time.sleep(0)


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

    def finish_input(self) -> list[float]:
        return []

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
            sleep_until(deadline)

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
        ack_latencies = self.finish_input()
        if len(ack_latencies) == len(events):
            for event, ack_latency in zip(events, ack_latencies):
                event["ackLatenessMs"] = ack_latency
        return {
            "pattern": self.PATTERN,
            "postingRoute": getattr(self, "posting_route", None),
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
            "maxAckLatenessMs": max(ack_latencies, default=0.0),
            "p95AckLatenessMs": percentile(ack_latencies, 95.0),
            "meanAckLatenessMs": statistics.mean(ack_latencies) if ack_latencies else 0.0,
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
        self.coregraphics.CGEventSetTimestamp.argtypes = [ctypes.c_void_p, ctypes.c_uint64]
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
                self.coregraphics.CGEventSetTimestamp(event, uptime_ns())
        self._post(event, tap=1 if self.scroll_tap == "session" else 0)

    def wheel_click(self, button: int) -> None:
        """Map the Linux button convention used by the harness onto CoreGraphics."""
        if button == 1:
            self._left_click()
        elif button == 4:
            self._scroll(MAC_WHEEL_LINES_PER_STEP * self.scroll_sign)
        elif button == 5:
            self._scroll(-MAC_WHEEL_LINES_PER_STEP * self.scroll_sign)
        else:
            raise RuntimeError(f"unsupported macOS synthetic button {button}")

    def key(self, name: str) -> None:
        keycode = self.KEYCODES[name]
        for pressed in (True, False):
            event = self.coregraphics.CGEventCreateKeyboardEvent(None, keycode, pressed)
            self._post(event)



def uptime_ns() -> int:
    uptime_clock = getattr(time, "CLOCK_UPTIME_RAW", None)
    if uptime_clock is not None:
        return time.clock_gettime_ns(uptime_clock)
    return time.monotonic_ns()


def agent_window_point(window: dict, x: float, y: float, scale: float) -> tuple[float, float]:
    return (
        float(window.get("x") or 0.0) + x * scale,
        float(window.get("y") or 0.0) + y * scale,
    )


class DirectPidInput(MacInput):
    """CoreGraphics input posted directly to the benchmark process on an Agent Display."""

    PATTERN = "realistic-agent-screen-direct"

    def __init__(self, pid: int, window: dict, scale: float, scroll_sign: int = 1):
        super().__init__(
            scroll_sign=scroll_sign,
            scroll_mode="line",
            scroll_wheel_count=MAC_WHEEL_LINES_PER_STEP,
            scroll_source="hid",
            scroll_location=True,
        )
        self.pid = pid
        self.window_id = int(window.get("windowId") or 0)
        self.window_x = float(window.get("x") or 0.0)
        self.window_y = float(window.get("y") or 0.0)
        self.scale = scale
        self.x, self.y = agent_window_point(window, INPUT_X, INPUT_Y, scale)
        self.post_latencies = []
        self.posting_route = "pending"
        self.coregraphics.CGEventPostToPid.argtypes = [ctypes.c_int32, ctypes.c_void_p]
        self.coregraphics.CGEventPostToPid.restype = None
        try:
            self.skylight = ctypes.CDLL(
                "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight"
            )
            self.ss_post_to_pid = self.skylight.SLEventPostToPid
            self.ss_post_to_pid.argtypes = [ctypes.c_int32, ctypes.c_void_p]
            self.ss_post_to_pid.restype = None
            self.ss_set_integer = self.skylight.SLEventSetIntegerValueField
            self.ss_set_integer.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int64]
            self.ss_set_integer.restype = None
            self.ss_set_window_location = self.skylight.CGEventSetWindowLocation
            self.ss_set_window_location.argtypes = [ctypes.c_void_p, CGPoint]
            self.ss_set_window_location.restype = None
        except (OSError, AttributeError):
            self.skylight = None
            self.ss_post_to_pid = None
            self.ss_set_integer = None
            self.ss_set_window_location = None
        self.posting_route = "skylight" if self.ss_post_to_pid is not None else "coregraphics"

    def finish_input(self) -> list[float]:
        latencies = self.post_latencies
        self.post_latencies = []
        return latencies

    def move(self, x: int, y: int) -> None:
        scaled_x, scaled_y = agent_window_point(
            {"x": self.window_x, "y": self.window_y}, x, y, self.scale
        )
        self.x = scaled_x
        self.y = scaled_y
        super().move(scaled_x, scaled_y)

    def _post(self, event, tap: int = 0) -> None:
        if not event:
            raise RuntimeError("CoreGraphics event creation failed")
        self.coregraphics.CGEventSetTimestamp(event, uptime_ns())
        if self.ss_set_integer is not None and self.window_id:
            window = int(self.window_id)
            self.ss_set_integer(event, 40, int(self.pid))
            self.ss_set_integer(event, 51, window)
            self.ss_set_integer(event, 91, window)
            self.ss_set_integer(event, 92, window)
            if self.ss_set_window_location is not None:
                self.ss_set_window_location(
                    event,
                    CGPoint(self.x - self.window_x, self.y - self.window_y),
                )
        if self.ss_post_to_pid is not None:
            self.ss_post_to_pid(int(self.pid), event)
        else:
            self.coregraphics.CGEventPostToPid(int(self.pid), event)
        self.corefoundation.CFRelease(event)

    def wheel_click(self, button: int) -> None:
        if button not in (4, 5):
            super().wheel_click(button)
            return
        started = time.monotonic()
        super().wheel_click(button)
        self.post_latencies.append((time.monotonic() - started) * 1000.0)


class AgentScreenError(RuntimeError):
    pass


class AgentScreenControl:
    """Minimal newline-JSON client for the local Agent Screen control socket."""

    def __init__(self, title: str, width: int, height: int):
        self.socket = None
        self.reader = None
        self.reader_thread = None
        self.reader_error = None
        self.closing = False
        self.replies = {}
        self.replies_ready = threading.Condition()
        self.next_id = 1
        self.display_id = None
        self.scale = 1.0
        self.width = width
        self.height = height
        self.preview_url = None
        self.session_key = f"cove-grid-benchmark:{os.getpid()}:{uuid.uuid4().hex[:12]}"
        self._connect()
        reply = self.call(
            "createDisplay",
            {
                "sessionKey": self.session_key,
                "client": "Devin",
                "title": title,
                "width": width,
                "height": height,
                "new": False,
            },
        )
        display_id = reply.get("displayId")
        if not isinstance(display_id, int):
            raise AgentScreenError(f"Agent Screen did not create a display: {reply}")
        self.display_id = display_id
        self.scale = float(reply.get("scale") or 1.0)
        self.width = int(reply.get("width") or width)
        self.height = int(reply.get("height") or height)
        self.preview_url = reply.get("preview_url") or reply.get("previewUrl")

    def _connect(self) -> None:
        socket_path = (
            Path.home()
            / "Library"
            / "Application Support"
            / "Agent Screen"
            / "control.sock"
        )
        first_error = None
        for attempt in range(40):
            try:
                control_socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                control_socket.settimeout(10.0)
                control_socket.connect(str(socket_path))
                control_socket.settimeout(None)
                self.socket = control_socket
                self.reader = control_socket.makefile("rb")
                break
            except OSError as error:
                first_error = error
                try:
                    control_socket.close()
                except (UnboundLocalError, OSError):
                    pass
                if attempt == 0:
                    started = subprocess.run(
                        ["open", "-a", "Agent Screen"],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.PIPE,
                        text=True,
                    )
                    if started.returncode != 0:
                        raise AgentScreenError(
                            "Agent Screen is not running and could not be opened: "
                            + (started.stderr.strip() or str(error))
                        ) from error
                time.sleep(0.25)
        if self.socket is None or self.reader is None:
            raise AgentScreenError(f"could not connect to Agent Screen control socket: {first_error}")
        self.reader_thread = threading.Thread(
            target=self._read_replies,
            name="agent-screen-control-replies",
            daemon=True,
        )
        self.reader_thread.start()

    def _read_replies(self) -> None:
        reader = self.reader
        if reader is None:
            return
        try:
            while True:
                line = reader.readline()
                if not line:
                    raise AgentScreenError("Agent Screen control connection closed")
                reply = json.loads(line)
                received_mono = time.monotonic()
                if not isinstance(reply, dict) or not isinstance(reply.get("id"), int):
                    continue
                with self.replies_ready:
                    self.replies[reply["id"]] = (reply, received_mono)
                    self.replies_ready.notify_all()
        except (OSError, ValueError, AgentScreenError) as error:
            with self.replies_ready:
                if not self.closing:
                    self.reader_error = error
                self.replies_ready.notify_all()

    def send(self, method: str, params: dict) -> int:
        assert self.socket is not None
        request_id = self.next_id
        self.next_id += 1
        payload = {"id": request_id, "method": method, "params": params}
        self.socket.sendall(json.dumps(payload, separators=(",", ":")).encode() + b"\n")
        return request_id

    def wait(self, request_id: int, method: str, timeout: float = 10.0) -> tuple[dict, float]:
        deadline = time.monotonic() + timeout
        with self.replies_ready:
            while request_id not in self.replies:
                if self.reader_error is not None:
                    raise AgentScreenError(
                        f"Agent Screen control connection failed during {method}: {self.reader_error}"
                    ) from self.reader_error
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise AgentScreenError(f"Agent Screen {method} timed out after {timeout:.1f}s")
                self.replies_ready.wait(remaining)
            reply, received_mono = self.replies.pop(request_id)
        if reply.get("error"):
            error = reply["error"]
            raise AgentScreenError(
                f"Agent Screen {method} failed: {error.get('code')}: {error.get('message')}"
            )
        result = reply.get("result")
        return (result if isinstance(result, dict) else {}), received_mono

    def call(self, method: str, params: dict, timeout: float = 10.0) -> dict:
        request_id = self.send(method, params)
        reply, _ = self.wait(request_id, method, timeout)
        return reply

    def launch_app(self, app_path: Path, arguments: list[str], environment: dict[str, str]) -> dict:
        assert self.display_id is not None
        return self.call(
            "launchApp",
            {
                "displayId": self.display_id,
                "app": str(app_path),
                "arguments": arguments,
                "environment": environment,
            },
            timeout=20.0,
        )

    def list_windows(self) -> list[dict]:
        assert self.display_id is not None
        reply = self.call("listWindows", {"displayId": self.display_id, "strays": False})
        return reply.get("windows", []) if isinstance(reply.get("windows"), list) else []

    def place_window(
        self,
        window_id: int,
        x: float,
        y: float,
        width: float,
        height: float,
    ) -> dict:
        assert self.display_id is not None
        return self.call(
            "placeWindow",
            {
                "displayId": self.display_id,
                "windowId": window_id,
                "x": x,
                "y": y,
                "width": width,
                "height": height,
                "timeoutSeconds": 5.0,
            },
            timeout=8.0,
        )

    def close(self) -> None:
        try:
            if self.display_id is not None:
                self.call("endDisplay", {"displayId": self.display_id}, timeout=5.0)
        except Exception:
            pass
        self.display_id = None
        self.closing = True
        with self.replies_ready:
            self.replies_ready.notify_all()
        if self.socket is not None:
            try:
                self.socket.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
        try:
            if self.reader is not None:
                self.reader.close()
        finally:
            self.reader = None
            if self.socket is not None:
                self.socket.close()
                self.socket = None
        if self.reader_thread is not None:
            self.reader_thread.join(timeout=0.5)
            self.reader_thread = None


class AgentScreenInput(InputDriver):
    """Precisely scheduled input delivered through Agent Screen's isolated display."""

    PATTERN = "realistic-agent-screen"

    def __init__(self, control: AgentScreenControl, scroll_sign: int = 1):
        self.control = control
        self.scroll_sign = scroll_sign
        self.scroll_mode = "agent-screen-line"
        self.scroll_wheel_count = MAC_WHEEL_LINES_PER_STEP
        self.x = INPUT_X * control.scale
        self.y = INPUT_Y * control.scale
        self.last_left_click_mono = None
        self.pending_scrolls = []

    def close(self) -> None:
        pass

    def finish_input(self) -> list[float]:
        latencies = []
        pending = self.pending_scrolls
        self.pending_scrolls = []
        for request_id, sent_mono in pending:
            _, received_mono = self.control.wait(request_id, "scroll", timeout=5.0)
            latencies.append((received_mono - sent_mono) * 1000.0)
        return latencies

    def move(self, x: int, y: int) -> None:
        self.x = x * self.control.scale
        self.y = y * self.control.scale
        self.control.call(
            "move",
            {
                "displayId": self.control.display_id,
                "x": self.x,
                "y": self.y,
                "modifiers": [],
            },
            timeout=3.0,
        )

    def _left_click(self) -> None:
        now = time.monotonic()
        click_state = (
            2
            if self.last_left_click_mono is not None and now - self.last_left_click_mono <= 0.5
            else 1
        )
        self.last_left_click_mono = now
        self.control.call(
            "click",
            {
                "displayId": self.control.display_id,
                "x": self.x,
                "y": self.y,
                "button": "left",
                "count": click_state,
                "modifiers": [],
                "realInput": False,
            },
            timeout=3.0,
        )

    def wheel_click(self, button: int) -> None:
        if button == 1:
            self._left_click()
            return
        if button not in (4, 5):
            raise RuntimeError(f"unsupported Agent Screen synthetic button {button}")
        direction = 1 if button == 5 else -1
        delta_y = -direction * MAC_WHEEL_LINES_PER_STEP * self.scroll_sign
        sent_mono = time.monotonic()
        request_id = self.control.send(
            "scroll",
            {
                "displayId": self.control.display_id,
                "x": self.x,
                "y": self.y,
                "deltaX": 0.0,
                "deltaY": float(delta_y),
                "modifiers": [],
            },
        )
        self.pending_scrolls.append((request_id, sent_mono))

    def key(self, name: str) -> None:
        self.control.call(
            "key",
            {
                "displayId": self.control.display_id,
                "keys": name,
                "viaInputMethod": False,
            },
            timeout=3.0,
        )


class ExternalPidProcess:
    """Process-like wrapper for a benchmark app launched by Agent Screen."""

    def __init__(self, pid: int):
        self.pid = pid

    def poll(self):
        try:
            os.kill(self.pid, 0)
        except ProcessLookupError:
            return 0
        except PermissionError:
            return None
        return None

    def wait(self, timeout: float | None = None):
        deadline = None if timeout is None else time.monotonic() + timeout
        while True:
            result = self.poll()
            if result is not None:
                return result
            if deadline is not None and time.monotonic() >= deadline:
                raise subprocess.TimeoutExpired(f"pid {self.pid}", timeout or 0)
            time.sleep(0.05)

    def terminate(self) -> None:
        if self.poll() is None:
            os.kill(self.pid, signal.SIGTERM)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def ensure_agent_screen_benchmark_app(binary: Path) -> Path:
    """Package the raw spike executable as the tiny .app launch_app expects."""
    app_path = (
        Path.home()
        / ".cache"
        / "cove-grid-spike-agent-screen"
        / "Cove Grid Spike Benchmark.app"
    )
    contents = app_path / "Contents"
    macos = contents / "MacOS"
    macos.mkdir(parents=True, exist_ok=True)
    target = macos / "cove-grid-spike"
    if not target.exists() or sha256_file(target) != sha256_file(binary):
        shutil.copy2(binary, target)
    target.chmod(0o755)

    plist = """<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleDisplayName</key><string>Cove Grid Spike Benchmark</string>
    <key>CFBundleExecutable</key><string>cove-grid-spike</string>
    <key>CFBundleIdentifier</key><string>dev.cove.grid-spike-benchmark</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>Cove Grid Spike Benchmark</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"""
    plist_path = contents / "Info.plist"
    if not plist_path.exists() or plist_path.read_text() != plist:
        plist_path.write_text(plist)
    return app_path


def wait_for_agent_screen_window(control: AgentScreenControl, launch_reply: dict, timeout: float = 10.0) -> int:
    window = launch_reply.get("window")
    if isinstance(window, dict) and isinstance(window.get("windowId"), int):
        return window["windowId"]

    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        windows = control.list_windows()
        if windows:
            named = next(
                (
                    candidate
                    for candidate in windows
                    if "cove" in str(candidate.get("app", "")).lower()
                    or "cove" in str(candidate.get("title", "")).lower()
                ),
                None,
            )
            candidate = named or windows[0]
            if isinstance(candidate.get("windowId"), int):
                return candidate["windowId"]
        time.sleep(0.1)
    reason = launch_reply.get("reason", "unknown")
    note = launch_reply.get("note", "")
    raise TimeoutError(f"benchmark window did not appear on the Agent Display ({reason}); {note}")


def prepare_window_agent_screen(control: AgentScreenControl, window_id: int) -> dict:
    time.sleep(0.5)
    scale = control.scale
    expected_width = WINDOW_WIDTH * scale
    expected_height = (WINDOW_HEIGHT + MAC_TITLEBAR_HEIGHT) * scale
    reply = control.place_window(window_id, 0.0, 0.0, expected_width, expected_height)
    frame = reply.get("window", {}) if isinstance(reply.get("window"), dict) else {}
    width = float(frame.get("width", 0.0))
    height = float(frame.get("height", 0.0))
    tolerance = max(2.0, scale)
    return {
        "windowId": window_id,
        "initialState": "agent-screen-display",
        "targetWidth": WINDOW_WIDTH,
        "targetHeight": WINDOW_HEIGHT,
        "x": frame.get("x"),
        "y": frame.get("y"),
        "width": width / scale,
        "height": height / scale,
        "screenshotWidth": width,
        "screenshotHeight": height,
        "screenScale": scale,
        "displayId": control.display_id,
        "displayWidth": control.width,
        "displayHeight": control.height,
        "sizeMatches": abs(width - expected_width) <= tolerance
        and abs(height - expected_height) <= tolerance,
    }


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
    xdotool(["windowmove", window_id, 0, 0], display)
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
            input_epoch_ms = time.time() * 1000.0
            result = resize_window_and_wait_platform(window_id, display, width, height)
            result["scheduledOffsetMs"] = offset_ms
            result["timeMs"] = input_epoch_ms
            result["settledTimeMs"] = time.time() * 1000.0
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


def finite_ms(value) -> float | None:
    return float(value) if isinstance(value, (int, float)) else None


def native_input_epoch_ms(event: dict) -> float | None:
    for key in ("inputEpochMs", "epochMs", "timeMs"):
        value = finite_ms(event.get(key))
        if value is not None:
            return value
    return None


def native_latency_distribution(values: list[float]) -> dict:
    finite = [value for value in values if value is not None]
    if not finite:
        return {"count": 0, "meanMs": None, "p95Ms": None, "maxMs": None, "minMs": None}
    return {
        "count": len(finite),
        "meanMs": statistics.mean(finite),
        "p95Ms": percentile(finite, 95.0),
        "maxMs": max(finite),
        "minMs": min(finite),
    }


def native_rendered_effect(input_event: dict) -> tuple[str | None, bool | None]:
    action = input_event.get("action")
    if action == "click":
        return "selection", None
    if action == "doubleClick":
        return "details", True
    if action == "resize":
        return "resize", None
    if action != "key":
        return None, None
    key = input_event.get("key")
    if key in {"Return", "Enter"}:
        return "details", True
    if key == "Escape":
        return "details", False
    if key in {"Left", "Right", "Up", "Down", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"}:
        return "selection", None
    return None, None


def native_message_matches(candidate: dict, input_event: dict) -> bool:
    action = input_event.get("action")
    if action in {"click", "doubleClick"}:
        return candidate.get("action") == "click"
    if action == "resize":
        return candidate.get("action") == "resize"
    return candidate.get("action") == "key" and candidate.get("key") == input_event.get("key")


def find_native_message(messages: list[dict], used: set[int], input_event: dict, input_epoch: float) -> dict | None:
    for index, candidate in enumerate(messages):
        if index in used:
            continue
        system_time = finite_ms(candidate.get("systemTimeMs"))
        if system_time is None or system_time < input_epoch - 30.0 or system_time > input_epoch + 1500.0:
            continue
        if not native_message_matches(candidate, input_event):
            continue
        used.add(index)
        return candidate
    return None


def find_native_rendered_effect(
    rendered: list[dict], used: set[int], input_event: dict, input_epoch: float
) -> dict | None:
    kind, details_open = native_rendered_effect(input_event)
    if kind is None:
        return None
    for index, candidate in enumerate(rendered):
        if index in used:
            continue
        system_time = finite_ms(candidate.get("systemTimeMs"))
        if system_time is None or system_time < input_epoch - 30.0 or system_time > input_epoch + 1500.0:
            continue
        if candidate.get("kind") != kind:
            continue
        if details_open is not None and candidate.get("detailsOpen") is not details_open:
            continue
        used.add(index)
        return candidate
    return None


def native_scroll_latency_report(raw: dict, input_report: dict) -> dict:
    first_input = next(
        (event for event in input_report.get("events", []) if native_input_epoch_ms(event) is not None),
        None,
    )
    first_input_epoch = native_input_epoch_ms(first_input or {})
    rendered = raw.get("interaction", {}).get("renderedLog", [])
    scroll_log = raw.get("scrollLog", [])
    first_message = None
    first_redraw = None
    if first_input_epoch is not None:
        first_message = next(
            (
                entry
                for entry in scroll_log
                if finite_ms(entry.get("systemTimeMs")) is not None
                and entry.get("systemTimeMs") >= first_input_epoch - 30.0
                and entry.get("top", 0.0) != 0.0
            ),
            None,
        )
        first_redraw = next(
            (
                entry
                for entry in rendered
                if entry.get("kind") == "scroll"
                and finite_ms(entry.get("systemTimeMs")) is not None
                and entry.get("systemTimeMs") >= first_input_epoch - 30.0
            ),
            None,
        )
    message_epoch = finite_ms((first_message or {}).get("systemTimeMs"))
    redraw_epoch = finite_ms((first_redraw or {}).get("systemTimeMs"))
    report = {
        "firstInputEpochMs": first_input_epoch,
        "scrollMessageEpochMs": message_epoch,
        "scrollRedrawEpochMs": redraw_epoch,
        "inputToScrollMessageMs": message_epoch - first_input_epoch
        if first_input_epoch is not None and message_epoch is not None
        else None,
        "inputToScrollRedrawMs": redraw_epoch - first_input_epoch
        if first_input_epoch is not None and redraw_epoch is not None
        else None,
        "scrollMessageToRedrawMs": redraw_epoch - message_epoch
        if message_epoch is not None and redraw_epoch is not None
        else None,
    }
    report["complete"] = report["inputToScrollRedrawMs"] is not None
    return report


def interaction_rendered_latency_report(raw: dict, input_report: dict) -> dict:
    prelude = input_report.get("interactivePrelude", {})
    resize_inputs = [
        {**event, "action": "resize"} for event in input_report.get("resizeEvents", [])
    ]
    inputs = [
        *prelude.get("events", []),
        *input_report.get("interactiveKeyEvents", []),
        *resize_inputs,
    ]
    inputs = [
        {**event, "inputEpochMs": native_input_epoch_ms(event)}
        for event in inputs
        if native_input_epoch_ms(event) is not None
    ]
    inputs.sort(key=lambda event: event["inputEpochMs"])
    interaction = raw.get("interaction", {})
    messages = sorted(
        (
            entry
            for entry in interaction.get("log", [])
            if finite_ms(entry.get("systemTimeMs")) is not None
        ),
        key=lambda entry: entry["systemTimeMs"],
    )
    rendered = sorted(
        (
            entry
            for entry in interaction.get("renderedLog", [])
            if finite_ms(entry.get("systemTimeMs")) is not None
        ),
        key=lambda entry: entry["systemTimeMs"],
    )
    used_messages: set[int] = set()
    used_rendered: set[int] = set()
    events = []
    for input_event in inputs:
        input_epoch = input_event["inputEpochMs"]
        message = find_native_message(messages, used_messages, input_event, input_epoch)
        effect = find_native_rendered_effect(rendered, used_rendered, input_event, input_epoch)
        message_epoch = finite_ms((message or {}).get("systemTimeMs"))
        effect_epoch = finite_ms((effect or {}).get("systemTimeMs"))
        effect_kind, details_open = native_rendered_effect(input_event)
        events.append(
            {
                "action": input_event.get("action"),
                "key": input_event.get("key"),
                "inputEpochMs": input_epoch,
                "effectKind": effect_kind,
                "effectDetailsOpen": details_open,
                "messageEpochMs": message_epoch,
                "redrawEpochMs": effect_epoch,
                "inputToMessageMs": message_epoch - input_epoch if message_epoch is not None else None,
                "inputToRedrawMs": effect_epoch - input_epoch if effect_epoch is not None else None,
                "messageToRedrawMs": effect_epoch - message_epoch
                if message_epoch is not None and effect_epoch is not None
                else None,
            }
        )

    unmatched = []
    for event in events:
        missing = []
        if event["messageEpochMs"] is None:
            missing.append("application input message")
        if event["redrawEpochMs"] is None:
            missing.append("rendered state")
        if missing:
            unmatched.append({"action": event["action"], "key": event["key"], "missing": missing})

    grouped = {}
    for event in events:
        if event["effectKind"] is None:
            continue
        key = f"{event['action']}:{event['key']}->{event['effectKind']}" if event.get("key") else f"{event['action']}->{event['effectKind']}"
        grouped.setdefault(key, []).append(event["inputToRedrawMs"])

    return {
        "implementation": "application input messages plus state-specific custom grid redraw observation; redraw timing is a pre-present native rendering proxy, not compositor input-to-photon latency",
        "totalInputs": len(inputs),
        "count": sum(1 for event in events if event["inputToRedrawMs"] is not None),
        "messageCount": sum(1 for event in events if event["inputToMessageMs"] is not None),
        "unmatchedInputs": unmatched,
        "inputToMessageMs": native_latency_distribution([event["inputToMessageMs"] for event in events]),
        "inputToRedrawMs": native_latency_distribution([event["inputToRedrawMs"] for event in events]),
        "messageToRedrawMs": native_latency_distribution([event["messageToRedrawMs"] for event in events]),
        "byEffect": {
            key: native_latency_distribution(values) for key, values in grouped.items()
        },
        "scroll": native_scroll_latency_report(raw, input_report),
        "events": events,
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
    input_summary["interactionRenderedLatency"] = interaction_rendered_latency_report(raw, input_report)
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
        if (
            input_report.get("meanLatenessMs", 0.0) > 5.0
            or input_report.get("p95LatenessMs", 0.0) > 10.0
            or input_report.get("meanAckLatenessMs", 0.0) > 5.0
            or input_report.get("p95AckLatenessMs", 0.0) > 10.0
        ):
            warnings.append("interactive input injection timing distribution was too loose")
    elif (
        input_report.get("meanLatenessMs", 0.0) > 5.0
        or input_report.get("p95LatenessMs", 0.0) > 10.0
        or input_report.get("maxLatenessMs", 0.0) > 30.0
        or input_report.get("meanAckLatenessMs", 0.0) > 5.0
        or input_report.get("p95AckLatenessMs", 0.0) > 10.0
        or input_report.get("maxAckLatenessMs", 0.0) > 30.0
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
        rendered_latency = raw.get("input", {}).get("interactionRenderedLatency", {})
        expected_rendered_samples = expected_latency_samples + len(resize_events)
        if (
            rendered_latency.get("count") != expected_rendered_samples
            or rendered_latency.get("messageCount") != expected_rendered_samples
        ):
            warnings.append("interaction rendered latency instrumentation was incomplete")
        if not rendered_latency.get("scroll", {}).get("complete", False):
            warnings.append("scrolling rendered latency instrumentation was incomplete")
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
        "thumbnailCacheEvictions": ("images", "thumbnailCacheEvictions"),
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
        "inputMaxAckLatenessMs": ("input", "maxAckLatenessMs"),
        "inputP95AckLatenessMs": ("input", "p95AckLatenessMs"),
        "inputMeanAckLatenessMs": ("input", "meanAckLatenessMs"),
        "interactionMessageLatencyCount": ("input", "interactionMessageLatency", "count"),
        "interactionMessageLatencyMeanMs": ("input", "interactionMessageLatency", "meanMs"),
        "interactionMessageLatencyP95Ms": ("input", "interactionMessageLatency", "p95Ms"),
        "interactionMessageLatencyMaxMs": ("input", "interactionMessageLatency", "maxMs"),
        "interactionRenderedLatencyCount": ("input", "interactionRenderedLatency", "count"),
        "interactionRenderedLatencyMeanMs": ("input", "interactionRenderedLatency", "inputToRedrawMs", "meanMs"),
        "interactionRenderedLatencyP95Ms": ("input", "interactionRenderedLatency", "inputToRedrawMs", "p95Ms"),
        "interactionRenderedLatencyMaxMs": ("input", "interactionRenderedLatency", "inputToRedrawMs", "maxMs"),
        "scrollRenderedLatencyMs": ("input", "interactionRenderedLatency", "scroll", "inputToScrollRedrawMs"),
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
        "scrollAnchorAdjustments": ("resize", "scrollAnchorAdjustments"),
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
    use_agent_screen = sys.platform == "darwin" and getattr(args, "mac_agent_screen", False)
    benchmark_arguments = [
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
    ]
    launch_window_id = None
    if use_agent_screen:
        control = args.agent_screen_control
        app_path = ensure_agent_screen_benchmark_app(binary)
        launch_reply = control.launch_app(
            app_path,
            benchmark_arguments,
            {
                "ICED_PRESENT_MODE": os.environ.get("ICED_PRESENT_MODE", "fifo"),
                "RUST_BACKTRACE": os.environ.get("RUST_BACKTRACE", "1"),
            },
        )
        log_path.write_text(json.dumps(launch_reply, indent=2))
        pid = launch_reply.get("pid")
        if not isinstance(pid, int):
            raise RuntimeError(f"Agent Screen launch returned no benchmark pid: {launch_reply}")
        process = ExternalPidProcess(pid)
        try:
            launch_window_id = wait_for_agent_screen_window(control, launch_reply)
        except Exception:
            process.terminate()
            raise
    else:
        env = dict(os.environ)
        if sys.platform != "darwin":
            env["DISPLAY"] = args.display
        env.setdefault("ICED_PRESENT_MODE", "fifo")
        with log_path.open("wb") as log:
            process = subprocess.Popen(
                [str(binary), *benchmark_arguments],
                stdout=log,
                stderr=log,
                env=env,
            )

    try:
        if use_agent_screen:
            window_id = launch_window_id
            window = prepare_window_agent_screen(args.agent_screen_control, window_id)
        else:
            window_id = wait_for_window_platform(process.pid, args.display)
            window = prepare_window_platform(window_id, args.display)
        time.sleep(args.settle_ms / 1000.0)

        sampler = ProcessSampler(process.pid, args.sample_ms)
        sampler.start()
        if use_agent_screen:
            if args.mac_agent_input == "direct":
                input_driver = DirectPidInput(
                    process.pid,
                    window,
                    args.agent_screen_control.scale,
                    args.mac_scroll_sign,
                )
            else:
                input_driver = AgentScreenInput(args.agent_screen_control, args.mac_scroll_sign)
        elif sys.platform == "darwin":
            input_driver = MacInput(
                args.mac_scroll_sign,
                scroll_mode=args.mac_scroll_mode,
                scroll_wheel_count=args.mac_scroll_wheel_count,
                scroll_source=args.mac_scroll_source,
                scroll_location=not args.mac_scroll_no_location,
                scroll_tap=args.mac_scroll_tap,
                scroll_user_data=args.mac_scroll_user_data,
            )
        else:
            input_driver = XTest(args.display)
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
            if use_agent_screen:
                input_driver.move(60, INPUT_Y)
                input_driver.wheel_click(5)
                time.sleep(0.05)
                input_driver.wheel_click(4)
                time.sleep(0.05)
                input_driver.finish_input()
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
    parser.add_argument("--mac-agent-screen", action="store_true")
    parser.add_argument("--mac-agent-input", choices=("direct", "control"), default="direct")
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
    if args.mac_agent_screen and sys.platform != "darwin":
        parser.error("--mac-agent-screen is only available on macOS")
    if args.mac_agent_screen and args.interactive:
        parser.error("--mac-agent-screen currently supports the primary noninteractive benchmark only")
    WINDOW_WIDTH = args.window_width
    WINDOW_HEIGHT = args.window_height

    agent_screen_control = None
    if args.mac_agent_screen:
        display_width = min(2560, args.window_width + 40)
        display_height = min(1600, args.window_height + MAC_TITLEBAR_HEIGHT + 40)
        agent_screen_control = AgentScreenControl(
            "Cove grid benchmark",
            display_width,
            display_height,
        )
        args.agent_screen_control = agent_screen_control
        if agent_screen_control.preview_url:
            print(f"Agent Display preview: {agent_screen_control.preview_url}", flush=True)

    runs = []
    try:
        for index in range(1, args.runs + 1):
            print(f"native grid benchmark run {index}/{args.runs}", flush=True)
            runs.append(run_once(args, index))
    finally:
        if agent_screen_control is not None:
            agent_screen_control.close()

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
                "and timed viewport resizes; keyboard ensure-visible behavior can add programmatic scroll movement beyond the wheel dose; resize-anchor restoration jumps are recorded but excluded from movement totals; "
                + (
                    "input injection uses Agent Screen process-targeted input on an isolated virtual display"
                    if args.mac_agent_screen
                    else "input injection uses CoreGraphics CGEvents"
                    if is_macos
                    else "input injection uses X11 XTest"
                )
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
    if agent_screen_control is not None:
        output["agentScreen"] = {
            "displayWidth": agent_screen_control.width,
            "displayHeight": agent_screen_control.height,
            "scale": agent_screen_control.scale,
        }
    aggregate_path = Path(args.output_dir) / "aggregate.json"
    aggregate_path.write_text(json.dumps(output, indent=2))
    print(json.dumps(aggregate, indent=2))
    print(f"wrote {aggregate_path}")


if __name__ == "__main__":
    main()
