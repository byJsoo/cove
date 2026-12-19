#!/usr/bin/env python3
import ctypes
import json
import os
import sys
import time
from pathlib import Path

output = os.environ.get("POND_BENCH_AGENT_INPUT_OUTPUT")
duration_ms = int(os.environ.get("POND_BENCH_WINDOW_MS", "15000"))
lines_per_step = int(os.environ.get("POND_BENCH_AGENT_LINES_PER_STEP", "3"))
pixels_per_line = int(os.environ.get("POND_BENCH_AGENT_PIXELS_PER_LINE", "40"))
scale = float(os.environ.get("POND_BENCH_AGENT_SCALE", "1"))
input_x = float(os.environ.get("POND_BENCH_AGENT_INPUT_X", "500")) * scale
input_y = float(os.environ.get("POND_BENCH_AGENT_INPUT_Y", "500")) * scale
pid = int(os.environ.get("POND_BENCH_AGENT_PID", "0"))
window_id = int(os.environ.get("POND_BENCH_AGENT_WINDOW_ID", "0"))
window_x = float(os.environ.get("POND_BENCH_AGENT_WINDOW_X", "0"))
window_y = float(os.environ.get("POND_BENCH_AGENT_WINDOW_Y", "0"))
burst_ms = 1200
pause_ms = 900
step_ms = 32

if not output or pid <= 0 or window_id <= 0:
    print(
        "agent-screen-direct-input: output, pid, and window id are required",
        file=sys.stderr,
    )
    sys.exit(2)


class CGPoint(ctypes.Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]


coregraphics = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
corefoundation = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
coregraphics.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, CGPoint, ctypes.c_uint32]
coregraphics.CGEventCreateMouseEvent.restype = ctypes.c_void_p
coregraphics.CGEventCreateScrollWheelEvent2.argtypes = [
    ctypes.c_void_p,
    ctypes.c_uint32,
    ctypes.c_uint32,
    ctypes.c_int32,
    ctypes.c_int32,
    ctypes.c_int32,
]
coregraphics.CGEventCreateScrollWheelEvent2.restype = ctypes.c_void_p
coregraphics.CGEventSetLocation.argtypes = [ctypes.c_void_p, CGPoint]
coregraphics.CGEventSetLocation.restype = None
coregraphics.CGEventSetTimestamp.argtypes = [ctypes.c_void_p, ctypes.c_uint64]
coregraphics.CGEventSetTimestamp.restype = None
coregraphics.CGEventPostToPid.argtypes = [ctypes.c_int32, ctypes.c_void_p]
coregraphics.CGEventPostToPid.restype = None
corefoundation.CFRelease.argtypes = [ctypes.c_void_p]
corefoundation.CFRelease.restype = None

try:
    skylight = ctypes.CDLL("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight")
    ss_post_to_pid = skylight.SLEventPostToPid
    ss_post_to_pid.argtypes = [ctypes.c_int32, ctypes.c_void_p]
    ss_post_to_pid.restype = None
    ss_set_integer = skylight.SLEventSetIntegerValueField
    ss_set_integer.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int64]
    ss_set_integer.restype = None
    ss_set_window_location = skylight.CGEventSetWindowLocation
    ss_set_window_location.argtypes = [ctypes.c_void_p, CGPoint]
    ss_set_window_location.restype = None
except (OSError, AttributeError):
    ss_post_to_pid = None
    ss_set_integer = None
    ss_set_window_location = None

posting_route = "skylight" if ss_post_to_pid is not None else "coregraphics"


def post(event, x, y):
    if not event:
        raise RuntimeError("CoreGraphics event creation failed")
    coregraphics.CGEventSetTimestamp(event, time.monotonic_ns())
    if ss_set_integer is not None:
        ss_set_integer(event, 40, pid)
        ss_set_integer(event, 51, window_id)
        ss_set_integer(event, 91, window_id)
        ss_set_integer(event, 92, window_id)
        if ss_set_window_location is not None:
            ss_set_window_location(event, CGPoint(x - window_x, y - window_y))
    if ss_post_to_pid is not None:
        ss_post_to_pid(pid, event)
    else:
        coregraphics.CGEventPostToPid(pid, event)
    corefoundation.CFRelease(event)


def move(x, y):
    event = coregraphics.CGEventCreateMouseEvent(None, 5, CGPoint(x, y), 0)
    post(event, x, y)


def scroll(delta_lines, x, y):
    event = coregraphics.CGEventCreateScrollWheelEvent2(None, 1, 2, delta_lines, 0, 0)
    if event:
        coregraphics.CGEventSetLocation(event, CGPoint(x, y))
    post(event, x, y)


def plan(duration):
    steps = []
    cycle_ms = burst_ms + pause_ms
    for burst_start in range(0, duration, cycle_ms):
        burst_index = burst_start // cycle_ms
        active_ms = min(burst_ms, duration - burst_start)
        if active_ms <= 0:
            continue
        count = active_ms // step_ms + 1
        down = burst_index % 3 != 2
        for step in range(count):
            steps.append((burst_start + step * step_ms, burst_index, down))
    return steps


def percentile(values, p):
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, int((p / 100.0) * len(ordered) + 0.999999) - 1))
    return ordered[index]


def sleep_until(deadline):
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return
        if remaining > 0.016:
            time.sleep(remaining - 0.015)
        else:
            time.sleep(0)


def main():
    steps = plan(duration_ms)
    events = []
    post_latencies = []
    move(input_x, input_y)
    started = time.monotonic()
    started_epoch_ms = time.time() * 1000.0
    for index, (offset_ms, burst_index, down) in enumerate(steps):
        sleep_until(started + offset_ms / 1000.0)
        event_started = time.monotonic()
        delta = -lines_per_step if down else lines_per_step
        scroll(delta, input_x, input_y)
        finished = time.monotonic()
        post_latencies.append((finished - event_started) * 1000.0)
        events.append(
            {
                "index": index,
                "burstIndex": burst_index,
                "direction": -1 if down else 1,
                "scheduledOffsetMs": offset_ms,
                "timeMs": started_epoch_ms + (event_started - started) * 1000.0,
                "latenessMs": (event_started - started) * 1000.0 - offset_ms,
                "ackLatenessMs": post_latencies[-1],
                "error": None,
            }
        )
    elapsed_ms = (time.monotonic() - started) * 1000.0
    lateness = [event["latenessMs"] for event in events]
    payload = {
        "pattern": "realistic-agent-screen-direct",
        "postingRoute": posting_route,
        "steps": len(events),
        "events": len(events),
        "expectedSteps": len(steps),
        "inputEvents": events,
        "logicalLinesPerStep": lines_per_step,
        "logicalPixelsPerStep": lines_per_step * pixels_per_line,
        "startedEpochMs": started_epoch_ms,
        "elapsedMs": elapsed_ms,
        "maxLatenessMs": max(lateness, default=0.0),
        "p95LatenessMs": percentile(lateness, 95.0),
        "meanLatenessMs": sum(lateness) / len(lateness) if lateness else 0.0,
        "maxAckLatenessMs": max(post_latencies, default=0.0),
        "p95AckLatenessMs": percentile(post_latencies, 95.0),
        "meanAckLatenessMs": sum(post_latencies) / len(post_latencies) if post_latencies else 0.0,
    }
    Path(output).write_text(json.dumps(payload, indent=2) + "\n")


try:
    main()
except Exception as error:
    print(error, file=sys.stderr)
    sys.exit(1)
