#!/usr/bin/env python3
import ctypes
import json
import os
import struct
import sys
import time
from pathlib import Path

output = os.environ.get("POND_BENCH_AGENT_INPUT_OUTPUT")
duration_ms = int(os.environ.get("POND_BENCH_WINDOW_MS", "15000"))
lines_per_step = int(os.environ.get("POND_BENCH_AGENT_LINES_PER_STEP", "3"))
pixels_per_line = int(os.environ.get("POND_BENCH_AGENT_PIXELS_PER_LINE", "40"))
scale = float(os.environ.get("POND_BENCH_AGENT_SCALE", "1"))
input_x_logical = float(os.environ.get("POND_BENCH_AGENT_INPUT_X", "500"))
input_y_logical = float(os.environ.get("POND_BENCH_AGENT_INPUT_Y", "500"))
pid = int(os.environ.get("POND_BENCH_AGENT_PID", "0"))
window_id = int(os.environ.get("POND_BENCH_AGENT_WINDOW_ID", "0"))
window_x = float(os.environ.get("POND_BENCH_AGENT_WINDOW_X", "0"))
window_y = float(os.environ.get("POND_BENCH_AGENT_WINDOW_Y", "0"))
window_width = float(os.environ.get("POND_BENCH_AGENT_WINDOW_WIDTH", "0"))
burst_ms = 1200
pause_ms = 900
step_ms = 32

if not output or pid <= 0 or window_id <= 0:
    print(
        "agent-screen-direct-input: output, pid, and window id are required",
        file=sys.stderr,
    )
    sys.exit(2)


try:
    libsystem = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    clock_gettime_nsec_np = libsystem.clock_gettime_nsec_np
    clock_gettime_nsec_np.argtypes = [ctypes.c_uint32]
    clock_gettime_nsec_np.restype = ctypes.c_uint64
except (OSError, AttributeError):
    clock_gettime_nsec_np = None


def uptime_ns():
    if clock_gettime_nsec_np is not None:
        return clock_gettime_nsec_np(8)  # CLOCK_UPTIME_RAW
    clock = getattr(time, "CLOCK_UPTIME_RAW", None)
    if clock is not None:
        return time.clock_gettime_ns(clock)
    return time.monotonic_ns()


class CGPoint(ctypes.Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]


class ProcessSerialNumber(ctypes.Structure):
    _fields_ = [("high", ctypes.c_uint32), ("low", ctypes.c_uint32)]


coregraphics = ctypes.CDLL(
    "/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics"
)
corefoundation = ctypes.CDLL(
    "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation"
)
coregraphics.CGEventCreateMouseEvent.argtypes = [
    ctypes.c_void_p,
    ctypes.c_uint32,
    CGPoint,
    ctypes.c_uint32,
]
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
coregraphics.CGEventGetTimestamp.argtypes = [ctypes.c_void_p]
coregraphics.CGEventGetTimestamp.restype = ctypes.c_uint64
coregraphics.CGEventGetIntegerValueField.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
coregraphics.CGEventGetIntegerValueField.restype = ctypes.c_int64
coregraphics.CGEventSetIntegerValueField.argtypes = [
    ctypes.c_void_p,
    ctypes.c_uint32,
    ctypes.c_int64,
]
coregraphics.CGEventSetIntegerValueField.restype = None
coregraphics.CGEventPostToPid.argtypes = [ctypes.c_int32, ctypes.c_void_p]
coregraphics.CGEventPostToPid.restype = None
corefoundation.CFRelease.argtypes = [ctypes.c_void_p]
corefoundation.CFRelease.restype = None

try:
    skylight = ctypes.CDLL(
        "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight"
    )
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
    skylight = None
    ss_post_to_pid = None
    ss_set_integer = None
    ss_set_window_location = None

posting_route = "skylight" if ss_post_to_pid is not None else "coregraphics"


def process_symbols():
    libraries = [ctypes.CDLL(None)]
    if skylight is not None:
        libraries.insert(0, skylight)
    try:
        libraries.append(
            ctypes.CDLL(
                "/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices"
            )
        )
    except OSError:
        pass

    def find(*names):
        for name in names:
            for library in libraries:
                try:
                    return getattr(library, name)
                except AttributeError:
                    pass
        return None

    return find


find_process_symbol = process_symbols()
main_connection_id = find_process_symbol("CGSMainConnectionID", "SLSMainConnectionID")
get_window_owner = find_process_symbol("SLSGetWindowOwner")
get_connection_psn = find_process_symbol("SLSGetConnectionPSN")
get_front_process = find_process_symbol("_SLPSGetFrontProcess")
get_process_for_pid = find_process_symbol("GetProcessForPID")
get_process_pid = find_process_symbol("GetProcessPID")
post_event_record_to = find_process_symbol("SLPSPostEventRecordTo")

if main_connection_id is not None:
    main_connection_id.restype = ctypes.c_uint32
    main_connection_id.argtypes = []
if get_window_owner is not None:
    get_window_owner.restype = ctypes.c_int32
    get_window_owner.argtypes = [
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32),
    ]
if get_connection_psn is not None:
    get_connection_psn.restype = ctypes.c_int32
    get_connection_psn.argtypes = [
        ctypes.c_uint32,
        ctypes.POINTER(ProcessSerialNumber),
    ]
if get_front_process is not None:
    get_front_process.restype = ctypes.c_int32
    get_front_process.argtypes = [ctypes.POINTER(ProcessSerialNumber)]
if get_process_for_pid is not None:
    get_process_for_pid.restype = ctypes.c_int32
    get_process_for_pid.argtypes = [
        ctypes.c_int32,
        ctypes.POINTER(ProcessSerialNumber),
    ]
if get_process_pid is not None:
    get_process_pid.restype = ctypes.c_int32
    get_process_pid.argtypes = [
        ctypes.POINTER(ProcessSerialNumber),
        ctypes.POINTER(ctypes.c_int32),
    ]
if post_event_record_to is not None:
    post_event_record_to.restype = ctypes.c_int32
    post_event_record_to.argtypes = [
        ctypes.POINTER(ProcessSerialNumber),
        ctypes.POINTER(ctypes.c_uint8),
    ]


def target_psn():
    if (
        main_connection_id is not None
        and get_window_owner is not None
        and get_connection_psn is not None
    ):
        owner = ctypes.c_uint32()
        if (
            get_window_owner(main_connection_id(), window_id, ctypes.byref(owner))
            == 0
            and owner.value != 0
        ):
            psn = ProcessSerialNumber()
            if get_connection_psn(owner.value, ctypes.byref(psn)) == 0:
                return psn
    if get_process_for_pid is None:
        return None
    psn = ProcessSerialNumber()
    if get_process_for_pid(pid, ctypes.byref(psn)) != 0:
        return None
    return psn


def focus_without_raise():
    if get_front_process is None or post_event_record_to is None:
        return False, "focus symbols unavailable"
    front = ProcessSerialNumber()
    if get_front_process(ctypes.byref(front)) != 0:
        return False, "front process unavailable"
    target = target_psn()
    if target is None:
        return False, "target process serial number unavailable"
    if ctypes.string_at(ctypes.byref(front), ctypes.sizeof(front)) == ctypes.string_at(
        ctypes.byref(target), ctypes.sizeof(target)
    ):
        return False, "target is already front"
    record = (ctypes.c_uint8 * 0xF8)()
    record[0x04] = 0xF8
    record[0x08] = 0x0D
    struct.pack_into("<I", record, 0x3C, window_id)
    record[0x8A] = 0x01
    status = post_event_record_to(
        ctypes.byref(target),
        ctypes.cast(record, ctypes.POINTER(ctypes.c_uint8)),
    )

    def psn_pid(psn):
        if get_process_pid is None:
            return None
        out = ctypes.c_int32(-1)
        if get_process_pid(ctypes.byref(psn), ctypes.byref(out)) != 0:
            return None
        return out.value

    detail = (
        f"frontPid={psn_pid(front)} targetPid={psn_pid(target)} "
        f"postStatus={status}"
    )
    return status == 0, f"posted: {detail}" if status == 0 else f"focus record rejected: {detail}"


def stamp_routing(event, local_x, local_y):
    for field, value in ((40, pid), (51, window_id), (91, window_id), (92, window_id)):
        coregraphics.CGEventSetIntegerValueField(event, field, value)
        if ss_set_integer is not None:
            ss_set_integer(event, field, value)
    if ss_set_window_location is not None:
        ss_set_window_location(event, CGPoint(local_x, local_y))


routing_debug = {}


def post_created(event, local_x, local_y):
    if not event:
        raise RuntimeError("CoreGraphics event creation failed")
    stamp_routing(event, local_x, local_y)
    coregraphics.CGEventSetTimestamp(event, uptime_ns())
    if not routing_debug:
        routing_debug.update(
            {
                "field40": coregraphics.CGEventGetIntegerValueField(event, 40),
                "field51": coregraphics.CGEventGetIntegerValueField(event, 51),
                "field91": coregraphics.CGEventGetIntegerValueField(event, 91),
                "field92": coregraphics.CGEventGetIntegerValueField(event, 92),
                "timestampDeltaMs": (
                    uptime_ns() - coregraphics.CGEventGetTimestamp(event)
                )
                / 1_000_000.0,
                "windowLocationWriter": ss_set_window_location is not None,
                "integerFieldWriter": ss_set_integer is not None,
            }
        )
    if ss_post_to_pid is not None:
        ss_post_to_pid(pid, event)
    else:
        coregraphics.CGEventPostToPid(pid, event)
    corefoundation.CFRelease(ctypes.c_void_p(event))


def local_point(x, y):
    return x - window_x, y - window_y


def post_mouse(kind, x, y, clicks, group):
    local_x, local_y = local_point(x, y)
    event = coregraphics.CGEventCreateMouseEvent(None, kind, CGPoint(x, y), 0)
    if event:
        if ss_set_integer is not None:
            ss_set_integer(event, 1, clicks)  # kCGMouseEventClickState
            ss_set_integer(event, 3, 0)  # kCGMouseEventButtonNumber: left
            ss_set_integer(event, 7, 3)  # kCGMouseEventSubtype: touch
            ss_set_integer(event, 58, group)  # click group
    post_created(event, local_x, local_y)


def move(x, y):
    post_mouse(5, x, y, 0, 0)


def scroll(delta_lines, x, y):
    local_x, local_y = local_point(x, y)
    event = coregraphics.CGEventCreateScrollWheelEvent2(
        None, 1, 2, delta_lines, 0, 0
    )
    if event:
        coregraphics.CGEventSetLocation(event, CGPoint(x, y))
    post_created(event, local_x, local_y)


def wake_window():
    logical_window_x = window_x / scale
    logical_window_y = window_y / scale
    logical_width = (window_width or 1200 * scale) / scale
    wake_x = (logical_window_x + logical_width * 0.5) * scale
    wake_y = (logical_window_y + 6.0) * scale
    group = (uptime_ns() & 0x7FFFFFFF) or 1
    move(wake_x, wake_y)
    post_mouse(1, wake_x, wake_y, 1, group)
    post_mouse(2, wake_x, wake_y, 1, group)
    time.sleep(0.05)
    return {"x": wake_x / scale, "y": wake_y / scale}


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
    index = min(
        len(ordered) - 1,
        max(0, int((p / 100.0) * len(ordered) + 0.999999) - 1),
    )
    return ordered[index]


def sleep_until(deadline):
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return
        if remaining > 0.03:
            time.sleep(remaining - 0.025)
        elif remaining > 0.002:
            time.sleep(remaining / 2)
        else:
            time.sleep(0)


def main():
    steps = plan(duration_ms)
    events = []
    post_latencies = []
    focus_started = time.monotonic()
    focus_accepted, focus_detail = focus_without_raise()
    focus = {
        "accepted": focus_accepted,
        "detail": focus_detail,
        "elapsedMs": (time.monotonic() - focus_started) * 1000.0,
    }
    if focus_accepted:
        time.sleep(0.05)
    try:
        focus["wake"] = wake_window()
    except Exception as error:
        focus["wakeError"] = str(error)

    input_x = input_x_logical * scale
    input_y = input_y_logical * scale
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
        "focus": focus,
        "routing": routing_debug,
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
        "meanAckLatenessMs": (
            sum(post_latencies) / len(post_latencies) if post_latencies else 0.0
        ),
    }
    Path(output).write_text(json.dumps(payload, indent=2) + "\n")


try:
    main()
except Exception as error:
    print(error, file=sys.stderr)
    sys.exit(1)
