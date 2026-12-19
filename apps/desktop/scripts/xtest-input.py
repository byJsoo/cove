#!/usr/bin/env python3
"""Drive the Electron Library benchmark with precise Linux XTest input."""

from __future__ import annotations

import ctypes
import json
import os
import statistics
import subprocess
import threading
import time

XK_ESCAPE = 0xFF1B
XK_RETURN = 0xFF0D
XK_LEFT = 0xFF51
XK_UP = 0xFF52
XK_RIGHT = 0xFF53
XK_DOWN = 0xFF54
KEYSYMS = {
    "Escape": XK_ESCAPE,
    "Enter": XK_RETURN,
    "Return": XK_RETURN,
    "ArrowLeft": XK_LEFT,
    "ArrowUp": XK_UP,
    "ArrowRight": XK_RIGHT,
    "ArrowDown": XK_DOWN,
    "Left": XK_LEFT,
    "Up": XK_UP,
    "Right": XK_RIGHT,
    "Down": XK_DOWN,
}


def percentile(values, percent):
    if not values:
        return 0.0
    ordered = sorted(values)
    rank = round((percent / 100.0) * (len(ordered) - 1))
    return ordered[min(rank, len(ordered) - 1)]


def sleep_until(deadline):
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return
        if remaining > 0.004:
            time.sleep(remaining - 0.003)
        else:
            time.sleep(0)


def epoch_ms():
    return time.time() * 1000.0


def realistic_step_plan(duration_ms, burst_ms, pause_ms, step_ms):
    plan = []
    cycle_ms = burst_ms + pause_ms
    for burst_start in range(0, duration_ms, cycle_ms):
        burst_index = burst_start // cycle_ms
        active_ms = min(burst_ms, duration_ms - burst_start)
        if active_ms <= 0:
            continue
        count = active_ms // step_ms + 1
        direction = 1 if burst_index % 3 == 2 else -1
        for step in range(count):
            plan.append((burst_start + step * step_ms, burst_index, direction))
    return plan


class XTest:
    def __init__(self):
        self.x11 = ctypes.CDLL("libX11.so.6")
        self.xtst = ctypes.CDLL("libXtst.so.6")
        self.x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.x11.XOpenDisplay.restype = ctypes.c_void_p
        self.x11.XFlush.argtypes = [ctypes.c_void_p]
        self.x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        self.x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        self.x11.XKeysymToKeycode.restype = ctypes.c_ubyte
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
        display_name = os.environ.get("DISPLAY", ":1")
        self.display = self.x11.XOpenDisplay(display_name.encode())
        if not self.display:
            raise RuntimeError(f"could not open X display {display_name}")

    def close(self):
        if self.display:
            self.x11.XCloseDisplay(self.display)
            self.display = None

    def flush(self):
        self.x11.XFlush(self.display)

    def move(self, x, y):
        if not self.xtst.XTestFakeMotionEvent(self.display, 0, x, y, 0):
            raise RuntimeError("XTestFakeMotionEvent failed")
        self.flush()

    def button(self, button):
        for pressed in (1, 0):
            if not self.xtst.XTestFakeButtonEvent(self.display, button, pressed, 0):
                raise RuntimeError("XTestFakeButtonEvent failed")
        self.flush()

    def key(self, name):
        keysym = KEYSYMS.get(name)
        if keysym is None:
            raise RuntimeError(f"no keysym for {name}")
        keycode = self.x11.XKeysymToKeycode(self.display, keysym)
        if not keycode:
            raise RuntimeError(f"no keycode for {name}")
        for pressed in (1, 0):
            if not self.xtst.XTestFakeKeyEvent(self.display, keycode, pressed, 0):
                raise RuntimeError("XTestFakeKeyEvent failed")
        self.flush()


def drive_prelude(driver, x, y):
    events = []

    def record(action, injected_at, **extra):
        events.append(
            {"action": action, "timeMs": injected_at, "epochMs": injected_at, **extra}
        )

    driver.move(x, y)
    injected_at = epoch_ms()
    driver.button(1)
    record("click", injected_at, x=x, y=y)
    time.sleep(0.12)
    injected_at = epoch_ms()
    driver.button(1)
    record("doubleClick", injected_at, x=x, y=y)
    time.sleep(0.75)
    injected_at = epoch_ms()
    driver.key("ArrowRight")
    record("key", injected_at, key="ArrowRight")
    time.sleep(0.12)
    injected_at = epoch_ms()
    driver.key("ArrowRight")
    record("key", injected_at, key="ArrowRight")
    time.sleep(0.35)
    injected_at = epoch_ms()
    driver.key("Escape")
    record("key", injected_at, key="Escape")
    time.sleep(0.2)
    return {
        "implementation": "ctypes XTestFakeButtonEvent/XTestFakeKeyEvent",
        "inputX": x,
        "inputY": y,
        "selectionClicks": 2,
        "keyboardNavigationEvents": 2,
        "detailsOpenCloseCycles": 1,
        "events": events,
    }


def xwindow_size(window_id):
    output = subprocess.check_output(
        ["xwininfo", "-id", str(window_id)],
        text=True,
        stderr=subprocess.DEVNULL,
    )
    width = height = 0
    for line in output.splitlines():
        stripped = line.strip()
        if stripped.startswith("Width:"):
            width = int(stripped.split(":", 1)[1])
        elif stripped.startswith("Height:"):
            height = int(stripped.split(":", 1)[1])
    return width, height


def resize_worker(window_id, schedule, started_mono, events):
    for step in schedule:
        offset_ms = step["atMs"]
        width = step["width"]
        height = step["height"]
        sleep_until(started_mono + offset_ms / 1000.0)
        time_ms = epoch_ms()
        error = None
        try:
            result = subprocess.run(
                ["xdotool", "windowsize", str(window_id), str(width), str(height)],
                text=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                check=False,
            )
            if result.returncode != 0:
                error = result.stderr.strip() or f"xdotool exited with {result.returncode}"
        except Exception as exc:
            error = str(exc)
        deadline = time.monotonic() + 1.5
        actual = (0, 0)
        while time.monotonic() < deadline:
            try:
                actual = xwindow_size(window_id)
            except Exception:
                actual = (0, 0)
            if actual == (width, height):
                break
            time.sleep(0.04)
        events.append(
            {
                "scheduledOffsetMs": offset_ms,
                "timeMs": time_ms,
                "epochMs": time_ms,
                "width": width,
                "height": height,
                "actualWidth": actual[0],
                "actualHeight": actual[1],
                "settled": actual == (width, height),
                **({"error": error} if error else {}),
            }
        )


def drive_realistic(
    driver,
    duration_ms,
    burst_ms,
    pause_ms,
    step_ms,
    x,
    y,
    key_schedule,
    resize_schedule,
    window_id,
):
    wheel_plan = realistic_step_plan(duration_ms, burst_ms, pause_ms, step_ms)
    actions = [
        {"offsetMs": offset, "type": "wheel", "burstIndex": burst, "direction": direction}
        for offset, burst, direction in wheel_plan
    ]
    actions.extend(
        {"offsetMs": step["atMs"], "type": "key", "key": step["key"]}
        for step in key_schedule
    )
    actions.sort(key=lambda action: (action["offsetMs"], 0 if action["type"] == "wheel" else 1))

    started_mono = time.monotonic()
    started_epoch_ms = epoch_ms()
    resize_events = []
    resize_thread = None
    if resize_schedule and window_id:
        resize_thread = threading.Thread(
            target=resize_worker,
            args=(window_id, resize_schedule, started_mono, resize_events),
            daemon=True,
        )
        resize_thread.start()

    driver.move(x, y)
    wheel_events = []
    key_events = []
    for action in actions:
        offset_ms = action["offsetMs"]
        sleep_until(started_mono + offset_ms / 1000.0)
        injected_at = epoch_ms()
        lateness = (time.monotonic() - started_mono) * 1000.0 - offset_ms
        if action["type"] == "wheel":
            button = 5 if action["direction"] < 0 else 4
            driver.button(button)
            wheel_events.append(
                {
                    "index": len(wheel_events),
                    "burstIndex": action["burstIndex"],
                    "direction": action["direction"],
                    "scheduledOffsetMs": offset_ms,
                    "timeMs": injected_at,
                    "epochMs": injected_at,
                    "latenessMs": lateness,
                }
            )
        else:
            driver.key(action["key"])
            key_events.append(
                {
                    "action": "key",
                    "key": action["key"],
                    "timeMs": injected_at,
                    "epochMs": injected_at,
                    "scheduledOffsetMs": offset_ms,
                    "latenessMs": lateness,
                }
            )

    if resize_thread is not None:
        resize_thread.join(timeout=3.0)
    finished_mono = time.monotonic()
    latencies = [event["latenessMs"] for event in wheel_events]
    directions = [event["direction"] for event in wheel_events]
    reversals = sum(
        1 for previous, current in zip(directions, directions[1:]) if current != previous
    )
    return {
        "pattern": "realistic-xtest",
        "implementation": "ctypes XTestFakeMotionEvent/XTestFakeButtonEvent/XTestFakeKeyEvent",
        "inputX": x,
        "inputY": y,
        "steps": len(wheel_events),
        "physicalClicks": len(wheel_events),
        "logicalPixelsPerStep": 120,
        "startedEpochMs": started_epoch_ms,
        "elapsedMs": (finished_mono - started_mono) * 1000.0,
        "events": wheel_events,
        "interactiveKeyEvents": key_events,
        "resizeEvents": resize_events,
        "reversals": reversals,
        "maxLatenessMs": max(latencies, default=0.0),
        "p95LatenessMs": percentile(latencies, 95.0),
        "meanLatenessMs": statistics.mean(latencies) if latencies else 0.0,
    }


def env_int(name, default):
    return int(os.environ.get(name, str(default)))


def env_json(name, default):
    value = os.environ.get(name)
    return json.loads(value) if value else default


def main():
    mode = os.environ.get("POND_BENCH_XTEST_MODE", "measure")
    x = env_int("POND_BENCH_XTEST_INPUT_X", 500)
    y = env_int("POND_BENCH_XTEST_INPUT_Y", 500)
    driver = XTest()
    try:
        if mode == "prelude":
            report = drive_prelude(driver, x, y)
        elif mode == "measure":
            report = drive_realistic(
                driver,
                env_int("POND_BENCH_WINDOW_MS", 15_000),
                env_int("POND_BENCH_XTEST_BURST_MS", 1_200),
                env_int("POND_BENCH_XTEST_PAUSE_MS", 900),
                env_int("POND_BENCH_XTEST_STEP_MS", 32),
                x,
                y,
                env_json("POND_BENCH_XTEST_KEY_SCHEDULE", []),
                env_json("POND_BENCH_XTEST_RESIZE_SCHEDULE", []),
                env_int("POND_BENCH_XTEST_WINDOW_ID", 0),
            )
        else:
            raise RuntimeError(f"unknown XTest input mode {mode}")
    finally:
        driver.close()
    output = os.environ.get("POND_BENCH_XTEST_OUTPUT")
    payload = f"{json.dumps(report)}\n"
    if output:
        with open(output, "w", encoding="utf-8") as file:
            file.write(payload)
    else:
        print(payload, end="")


if __name__ == "__main__":
    main()
