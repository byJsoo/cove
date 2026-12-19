#include <ApplicationServices/ApplicationServices.h>
#include <CoreFoundation/CoreFoundation.h>
#include <CoreGraphics/CoreGraphics.h>
#include <dlfcn.h>
#include <math.h>
#include <objc/message.h>
#include <objc/runtime.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef struct {
  uint32_t high;
  uint32_t low;
} BenchPSN;

typedef void (*BenchPostToPidFn)(pid_t, CGEventRef);
typedef void (*BenchSetAuthMessageFn)(CGEventRef, id);
typedef id (*BenchAuthFactoryFn)(Class, SEL, void *, int32_t, uint32_t);
typedef void (*BenchSetWindowLocationFn)(CGEventRef, CGPoint);
typedef void (*BenchSetIntegerFieldFn)(CGEventRef, uint32_t, int64_t);
typedef uint32_t (*BenchMainConnectionIDFn)(void);
typedef int32_t (*BenchGetWindowOwnerFn)(uint32_t, uint32_t, uint32_t *);
typedef int32_t (*BenchGetConnectionPSNFn)(uint32_t, BenchPSN *);
typedef int32_t (*BenchPostEventRecordToFn)(const BenchPSN *, const uint8_t *);
typedef int32_t (*BenchGetFrontProcessFn)(BenchPSN *);
typedef int32_t (*BenchGetProcessForPIDFn)(pid_t, BenchPSN *);
typedef int32_t (*BenchGetProcessPIDFn)(const BenchPSN *, pid_t *);

static BenchPostToPidFn ss_post_to_pid = NULL;
static BenchSetAuthMessageFn ss_set_auth_message = NULL;
static BenchSetWindowLocationFn ss_set_window_location = NULL;
static BenchSetIntegerFieldFn ss_set_integer_field = NULL;
static BenchMainConnectionIDFn ss_main_connection_id = NULL;
static BenchGetWindowOwnerFn ss_get_window_owner = NULL;
static BenchGetConnectionPSNFn ss_get_connection_psn = NULL;
static BenchPostEventRecordToFn ss_post_event_record_to = NULL;
static BenchGetFrontProcessFn ss_get_front_process = NULL;
static BenchGetProcessForPIDFn ss_get_process_for_pid = NULL;
static BenchGetProcessPIDFn ss_get_process_pid = NULL;

static const char *output_path = NULL;
static int duration_ms = 15000;
static int lines_per_step = 3;
static int pixels_per_line = 40;
static double scale_factor = 1.0;
static double input_x_logical = 500.0;
static double input_y_logical = 500.0;
static pid_t target_pid = 0;
static uint32_t target_window_id = 0;
static double window_x = 0.0;
static double window_y = 0.0;
static double window_width = 0.0;
static CGEventSourceRef event_source = NULL;
static const char *posting_route = "coregraphics";
static int routing_debug_written = 0;
static int64_t routing_field40 = 0;
static int64_t routing_field51 = 0;
static int64_t routing_field91 = 0;
static int64_t routing_field92 = 0;
static double routing_timestamp_delta_ms = 0.0;
static int auth_message_status = 0;

static double env_double(const char *name, double fallback) {
  const char *value = getenv(name);
  if (value == NULL || *value == '\0') return fallback;
  return strtod(value, NULL);
}

static int env_int(const char *name, int fallback) {
  const char *value = getenv(name);
  if (value == NULL || *value == '\0') return fallback;
  return (int)strtol(value, NULL, 10);
}

static uint64_t uptime_ns(void) {
  return clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
}

static double now_mono(void) {
  return (double)uptime_ns() / 1000000000.0;
}

static void sleep_seconds(double seconds) {
  if (seconds <= 0.0) return;
  struct timespec ts;
  ts.tv_sec = (time_t)seconds;
  ts.tv_nsec = (long)((seconds - (double)ts.tv_sec) * 1000000000.0);
  while (nanosleep(&ts, &ts) != 0) {
  }
}

static void sleep_until(double deadline) {
  for (;;) {
    double remaining = deadline - now_mono();
    if (remaining <= 0.0) return;
    if (remaining > 0.002) {
      sleep_seconds(remaining - 0.001);
    } else {
      sched_yield();
    }
  }
}

static void *find_symbol(void *skylight, const char *name) {
  void *symbol = dlsym(RTLD_DEFAULT, name);
  if (symbol == NULL && skylight != NULL) symbol = dlsym(skylight, name);
  return symbol;
}

static void resolve_symbols(void) {
  void *skylight = dlopen(
    "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight",
    RTLD_LAZY | RTLD_GLOBAL
  );
  ss_post_to_pid = (BenchPostToPidFn)find_symbol(skylight, "SLEventPostToPid");
  ss_set_auth_message = (BenchSetAuthMessageFn)find_symbol(skylight, "SLEventSetAuthenticationMessage");
  ss_set_window_location = (BenchSetWindowLocationFn)find_symbol(skylight, "CGEventSetWindowLocation");
  ss_set_integer_field = (BenchSetIntegerFieldFn)find_symbol(skylight, "SLEventSetIntegerValueField");
  ss_main_connection_id = (BenchMainConnectionIDFn)find_symbol(skylight, "CGSMainConnectionID");
  ss_get_window_owner = (BenchGetWindowOwnerFn)find_symbol(skylight, "SLSGetWindowOwner");
  ss_get_connection_psn = (BenchGetConnectionPSNFn)find_symbol(skylight, "SLSGetConnectionPSN");
  ss_post_event_record_to = (BenchPostEventRecordToFn)find_symbol(skylight, "SLPSPostEventRecordTo");
  ss_get_front_process = (BenchGetFrontProcessFn)find_symbol(skylight, "_SLPSGetFrontProcess");
  ss_get_process_for_pid = (BenchGetProcessForPIDFn)find_symbol(skylight, "GetProcessForPID");
  ss_get_process_pid = (BenchGetProcessPIDFn)find_symbol(skylight, "GetProcessPID");
  if (ss_post_to_pid != NULL) posting_route = "skylight";
}

static int psn_matches(const BenchPSN *left, const BenchPSN *right) {
  return memcmp(left, right, sizeof(BenchPSN)) == 0;
}

static pid_t pid_for_psn(const BenchPSN *psn) {
  if (ss_get_process_pid == NULL) return -1;
  pid_t pid = -1;
  if (ss_get_process_pid(psn, &pid) != 0) return -1;
  return pid;
}

static int target_psn(BenchPSN *out) {
  if (ss_main_connection_id != NULL && ss_get_window_owner != NULL && ss_get_connection_psn != NULL) {
    uint32_t owner = 0;
    if (ss_get_window_owner(ss_main_connection_id(), target_window_id, &owner) == 0 && owner != 0) {
      if (ss_get_connection_psn(owner, out) == 0) return 1;
    }
  }
  if (ss_get_process_for_pid == NULL) return 0;
  return ss_get_process_for_pid(target_pid, out) == 0;
}

typedef struct {
  int accepted;
  pid_t front_pid;
  pid_t target_pid;
  int32_t status;
  const char *reason;
  double elapsed_ms;
} FocusResult;

static FocusResult focus_without_raise(void) {
  double started = now_mono();
  FocusResult result = {
    .accepted = 0,
    .front_pid = -1,
    .target_pid = -1,
    .status = -1,
    .reason = "focus symbols unavailable",
    .elapsed_ms = 0.0,
  };
  if (ss_get_front_process == NULL || ss_post_event_record_to == NULL) {
    result.elapsed_ms = (now_mono() - started) * 1000.0;
    return result;
  }
  BenchPSN front = {0, 0};
  BenchPSN target = {0, 0};
  if (ss_get_front_process(&front) != 0) {
    result.reason = "front process unavailable";
    result.elapsed_ms = (now_mono() - started) * 1000.0;
    return result;
  }
  if (!target_psn(&target)) {
    result.reason = "target process serial number unavailable";
    result.elapsed_ms = (now_mono() - started) * 1000.0;
    return result;
  }
  result.front_pid = pid_for_psn(&front);
  result.target_pid = pid_for_psn(&target);
  if (psn_matches(&front, &target)) {
    result.reason = "target is already front";
    result.status = 0;
    result.elapsed_ms = (now_mono() - started) * 1000.0;
    return result;
  }
  uint8_t record[0xF8];
  memset(record, 0, sizeof(record));
  record[0x04] = 0xF8;
  record[0x08] = 0x0D;
  memcpy(&record[0x3C], &target_window_id, sizeof(target_window_id));
  record[0x8A] = 0x01;
  result.status = ss_post_event_record_to(&target, record);
  result.accepted = result.status == 0;
  result.reason = result.accepted ? "posted" : "focus record rejected";
  result.elapsed_ms = (now_mono() - started) * 1000.0;
  return result;
}

static void *event_record(CGEventRef event) {
  const size_t offsets[] = {24, 32, 16};
  for (size_t index = 0; index < sizeof(offsets) / sizeof(offsets[0]); index++) {
    void *record = NULL;
    memcpy(&record, (const uint8_t *)event + offsets[index], sizeof(record));
    if (record != NULL) return record;
  }
  return NULL;
}

static void attach_auth_message(CGEventRef event) {
  if (ss_set_auth_message == NULL) {
    auth_message_status = -1;
    return;
  }
  Class cls = objc_getClass("SLSEventAuthenticationMessage");
  SEL selector = sel_registerName("messageWithEventRecord:pid:version:");
  if (cls == Nil || !class_respondsToSelector(object_getClass(cls), selector)) {
    auth_message_status = -2;
    return;
  }
  void *record = event_record(event);
  if (record == NULL) {
    auth_message_status = -3;
    return;
  }
  id message = ((BenchAuthFactoryFn)objc_msgSend)(cls, selector, record, (int32_t)target_pid, 0);
  if (message == nil) {
    auth_message_status = -4;
    return;
  }
  ss_set_auth_message(event, message);
  auth_message_status = 1;
}

static void set_integer(CGEventRef event, uint32_t field, int64_t value) {
  if (ss_set_integer_field != NULL) {
    ss_set_integer_field(event, field, value);
  } else {
    CGEventSetIntegerValueField(event, (CGEventField)field, value);
  }
}

static void stamp_routing(CGEventRef event, double local_x, double local_y) {
  set_integer(event, 40, (int64_t)target_pid);
  set_integer(event, 51, (int64_t)target_window_id);
  set_integer(event, 91, (int64_t)target_window_id);
  set_integer(event, 92, (int64_t)target_window_id);
  if (ss_set_window_location != NULL) {
    ss_set_window_location(event, CGPointMake(local_x, local_y));
  }
  if (!routing_debug_written) {
    routing_debug_written = 1;
    routing_field40 = CGEventGetIntegerValueField(event, (CGEventField)40);
    routing_field51 = CGEventGetIntegerValueField(event, (CGEventField)51);
    routing_field91 = CGEventGetIntegerValueField(event, (CGEventField)91);
    routing_field92 = CGEventGetIntegerValueField(event, (CGEventField)92);
  }
}

static void post_created(CGEventRef event, double local_x, double local_y) {
  if (event == NULL) return;
  uint64_t before = uptime_ns();
  stamp_routing(event, local_x, local_y);
  CGEventSetTimestamp(event, before);
  if (!routing_timestamp_delta_ms) {
    routing_timestamp_delta_ms = ((double)(uptime_ns() - CGEventGetTimestamp(event))) / 1000000.0;
  }
  if (CGEventGetType(event) == kCGEventScrollWheel && env_int("POND_BENCH_AGENT_AUTHENTICATE", 0)) {
    attach_auth_message(event);
  }
  if (ss_post_to_pid != NULL) {
    ss_post_to_pid(target_pid, event);
  } else {
    CGEventPostToPid(target_pid, event);
  }
  CFRelease(event);
}

static void local_point(double x, double y, double *local_x, double *local_y) {
  *local_x = x - window_x;
  *local_y = y - window_y;
}

static void post_mouse(CGEventType type, double x, double y, int64_t clicks, int64_t group) {
  double local_x = 0.0;
  double local_y = 0.0;
  local_point(x, y, &local_x, &local_y);
  CGEventRef event = CGEventCreateMouseEvent(
    event_source,
    type,
    CGPointMake(x, y),
    kCGMouseButtonLeft
  );
  if (event == NULL) return;
  CGEventSetFlags(event, (CGEventFlags)0);
  set_integer(event, 1, clicks);
  set_integer(event, 3, 0);
  set_integer(event, 7, 3);
  if (group != 0) set_integer(event, 58, group);
  post_created(event, local_x, local_y);
}

static void move_pointer(double x, double y) {
  post_mouse(kCGEventMouseMoved, x, y, 0, 0);
}

static void post_scroll(int delta_lines, double x, double y) {
  double local_x = 0.0;
  double local_y = 0.0;
  local_point(x, y, &local_x, &local_y);
  CGEventRef event = CGEventCreateScrollWheelEvent2(
    event_source,
    kCGScrollEventUnitLine,
    2,
    delta_lines,
    0,
    0
  );
  if (event == NULL) return;
  CGEventSetFlags(event, (CGEventFlags)0);
  CGEventSetLocation(event, CGPointMake(x, y));
  CGEventSetIntegerValueField(event, kCGScrollWheelEventIsContinuous, 0);
  CGEventSetIntegerValueField(event, kCGScrollWheelEventScrollPhase, 0);
  CGEventSetIntegerValueField(event, kCGScrollWheelEventMomentumPhase, 0);
  post_created(event, local_x, local_y);
}

typedef struct {
  double x;
  double y;
} WakePoint;

static WakePoint wake_window(void) {
  double logical_window_x = window_x / scale_factor;
  double logical_window_y = window_y / scale_factor;
  double logical_width = (window_width != 0.0 ? window_width : 1200.0 * scale_factor) / scale_factor;
  double wake_x = (logical_window_x + logical_width * 0.5) * scale_factor;
  double wake_y = (logical_window_y + 6.0) * scale_factor;
  int64_t group = (int64_t)(uptime_ns() & 0x7fffffffU);
  if (group == 0) group = 1;
  move_pointer(wake_x, wake_y);
  post_mouse(kCGEventLeftMouseDown, wake_x, wake_y, 1, group);
  post_mouse(kCGEventLeftMouseUp, wake_x, wake_y, 1, group);
  sleep_seconds(0.05);
  WakePoint point = {
    .x = wake_x / scale_factor,
    .y = wake_y / scale_factor,
  };
  return point;
}

typedef struct {
  double offset_ms;
  int burst_index;
  int down;
} PlannedStep;

typedef struct {
  int index;
  int burst_index;
  int direction;
  double scheduled_offset_ms;
  double time_ms;
  double lateness_ms;
  double ack_lateness_ms;
} InputEvent;

static size_t plan_steps(PlannedStep **out) {
  size_t capacity = (size_t)(duration_ms / 32 + 16);
  PlannedStep *steps = (PlannedStep *)calloc(capacity, sizeof(PlannedStep));
  if (steps == NULL) {
    fprintf(stderr, "agent-screen-direct-input: allocation failed\n");
    exit(1);
  }
  size_t count = 0;
  const int burst_ms = 1200;
  const int pause_ms = 900;
  const int step_ms = 32;
  const int cycle_ms = burst_ms + pause_ms;
  for (int burst_start = 0; burst_start < duration_ms; burst_start += cycle_ms) {
    int burst_index = burst_start / cycle_ms;
    int active_ms = duration_ms - burst_start;
    if (active_ms > burst_ms) active_ms = burst_ms;
    if (active_ms <= 0) continue;
    int step_count = active_ms / step_ms + 1;
    int down = burst_index % 3 != 2;
    for (int step = 0; step < step_count; step++) {
      if (count == capacity) {
        capacity *= 2;
        PlannedStep *grown = (PlannedStep *)realloc(steps, capacity * sizeof(PlannedStep));
        if (grown == NULL) {
          free(steps);
          fprintf(stderr, "agent-screen-direct-input: allocation failed\n");
          exit(1);
        }
        steps = grown;
      }
      steps[count].offset_ms = (double)(burst_start + step * step_ms);
      steps[count].burst_index = burst_index;
      steps[count].down = down;
      count += 1;
    }
  }
  *out = steps;
  return count;
}

static int compare_doubles(const void *left, const void *right) {
  double a = *(const double *)left;
  double b = *(const double *)right;
  return (a > b) - (a < b);
}

static double percentile(double *values, size_t count, double percentile) {
  if (count == 0) return 0.0;
  double *copy = (double *)malloc(count * sizeof(double));
  if (copy == NULL) return 0.0;
  memcpy(copy, values, count * sizeof(double));
  qsort(copy, count, sizeof(double), compare_doubles);
  size_t index = (size_t)ceil((percentile / 100.0) * (double)count);
  if (index == 0) index = 1;
  if (index > count) index = count;
  double result = copy[index - 1];
  free(copy);
  return result;
}

static double mean(double *values, size_t count) {
  if (count == 0) return 0.0;
  double sum = 0.0;
  for (size_t index = 0; index < count; index++) sum += values[index];
  return sum / (double)count;
}

static double maximum(double *values, size_t count) {
  double result = 0.0;
  for (size_t index = 0; index < count; index++) {
    if (index == 0 || values[index] > result) result = values[index];
  }
  return result;
}

static void write_json(
  PlannedStep *steps,
  size_t step_count,
  InputEvent *events,
  FocusResult focus,
  WakePoint wake,
  double started_epoch_ms,
  double elapsed_ms
) {
  double *lateness = (double *)calloc(step_count, sizeof(double));
  double *post_lateness = (double *)calloc(step_count, sizeof(double));
  if (lateness == NULL || post_lateness == NULL) {
    fprintf(stderr, "agent-screen-direct-input: allocation failed\n");
    exit(1);
  }
  for (size_t index = 0; index < step_count; index++) {
    lateness[index] = events[index].lateness_ms;
    post_lateness[index] = events[index].ack_lateness_ms;
  }
  FILE *file = fopen(output_path, "w");
  if (file == NULL) {
    fprintf(stderr, "agent-screen-direct-input: could not open %s\n", output_path);
    exit(1);
  }
  fprintf(file, "{\n");
  fprintf(file, "  \"pattern\": \"realistic-agent-screen-direct\",\n");
  fprintf(file, "  \"postingRoute\": \"%s\",\n", posting_route);
  fprintf(file, "  \"process\": {\n");
  fprintf(file, "    \"pid\": %d,\n", (int)getpid());
  fprintf(file, "    \"parentPid\": %d,\n", (int)getppid());
  fprintf(file, "    \"accessibilityTrusted\": %s,\n", AXIsProcessTrusted() ? "true" : "false");
  fprintf(file, "    \"postEventAccess\": %s\n", CGPreflightPostEventAccess() ? "true" : "false");
  fprintf(file, "  },\n");
  fprintf(file, "  \"steps\": %zu,\n", step_count);
  fprintf(file, "  \"events\": %zu,\n", step_count);
  fprintf(file, "  \"expectedSteps\": %zu,\n", step_count);
  fprintf(file, "  \"focus\": {\n");
  fprintf(file, "    \"accepted\": %s,\n", focus.accepted ? "true" : "false");
  fprintf(file, "    \"detail\": \"%s: frontPid=%d targetPid=%d postStatus=%d\",\n",
    focus.reason, (int)focus.front_pid, (int)focus.target_pid, (int)focus.status);
  fprintf(file, "    \"elapsedMs\": %.3f,\n", focus.elapsed_ms);
  fprintf(file, "    \"wake\": {\"x\": %.3f, \"y\": %.3f}\n", wake.x, wake.y);
  fprintf(file, "  },\n");
  fprintf(file, "  \"routing\": {\n");
  fprintf(file, "    \"field40\": %lld,\n", (long long)routing_field40);
  fprintf(file, "    \"field51\": %lld,\n", (long long)routing_field51);
  fprintf(file, "    \"field91\": %lld,\n", (long long)routing_field91);
  fprintf(file, "    \"field92\": %lld,\n", (long long)routing_field92);
  fprintf(file, "    \"timestampDeltaMs\": %.6f,\n", routing_timestamp_delta_ms);
  fprintf(file, "    \"windowLocationWriter\": %s,\n", ss_set_window_location != NULL ? "true" : "false");
  fprintf(file, "    \"integerFieldWriter\": true,\n");
  fprintf(file, "    \"authenticationWriter\": %s,\n", ss_set_auth_message != NULL ? "true" : "false");
  fprintf(file, "    \"authenticationStatus\": %d\n", auth_message_status);
  fprintf(file, "  },\n");
  fprintf(file, "  \"inputEvents\": [\n");
  for (size_t index = 0; index < step_count; index++) {
    InputEvent *event = &events[index];
    fprintf(file,
      "    {\"index\": %d, \"burstIndex\": %d, \"direction\": %d, \"scheduledOffsetMs\": %.3f, \"timeMs\": %.3f, \"latenessMs\": %.3f, \"ackLatenessMs\": %.3f, \"error\": null}%s\n",
      event->index,
      event->burst_index,
      event->direction,
      event->scheduled_offset_ms,
      event->time_ms,
      event->lateness_ms,
      event->ack_lateness_ms,
      index + 1 == step_count ? "" : ","
    );
  }
  fprintf(file, "  ],\n");
  fprintf(file, "  \"logicalLinesPerStep\": %d,\n", lines_per_step);
  fprintf(file, "  \"logicalPixelsPerStep\": %d,\n", lines_per_step * pixels_per_line);
  fprintf(file, "  \"startedEpochMs\": %.3f,\n", started_epoch_ms);
  fprintf(file, "  \"elapsedMs\": %.3f,\n", elapsed_ms);
  fprintf(file, "  \"maxLatenessMs\": %.3f,\n", maximum(lateness, step_count));
  fprintf(file, "  \"p95LatenessMs\": %.3f,\n", percentile(lateness, step_count, 95.0));
  fprintf(file, "  \"meanLatenessMs\": %.3f,\n", mean(lateness, step_count));
  fprintf(file, "  \"maxAckLatenessMs\": %.3f,\n", maximum(post_lateness, step_count));
  fprintf(file, "  \"p95AckLatenessMs\": %.3f,\n", percentile(post_lateness, step_count, 95.0));
  fprintf(file, "  \"meanAckLatenessMs\": %.3f\n", mean(post_lateness, step_count));
  fprintf(file, "}\n");
  fclose(file);
  free(lateness);
  free(post_lateness);
  (void)steps;
}

int main(void) {
  output_path = getenv("POND_BENCH_AGENT_INPUT_OUTPUT");
  duration_ms = env_int("POND_BENCH_WINDOW_MS", 15000);
  lines_per_step = env_int("POND_BENCH_AGENT_LINES_PER_STEP", 3);
  pixels_per_line = env_int("POND_BENCH_AGENT_PIXELS_PER_LINE", 40);
  scale_factor = env_double("POND_BENCH_AGENT_SCALE", 1.0);
  input_x_logical = env_double("POND_BENCH_AGENT_INPUT_X", 500.0);
  input_y_logical = env_double("POND_BENCH_AGENT_INPUT_Y", 500.0);
  target_pid = (pid_t)env_int("POND_BENCH_AGENT_PID", 0);
  target_window_id = (uint32_t)env_int("POND_BENCH_AGENT_WINDOW_ID", 0);
  window_x = env_double("POND_BENCH_AGENT_WINDOW_X", 0.0);
  window_y = env_double("POND_BENCH_AGENT_WINDOW_Y", 0.0);
  window_width = env_double("POND_BENCH_AGENT_WINDOW_WIDTH", 0.0);
  if (output_path == NULL || *output_path == '\0' || target_pid <= 0 || target_window_id == 0) {
    fprintf(stderr, "agent-screen-direct-input: output, pid, and window id are required\n");
    return 2;
  }

  resolve_symbols();
  event_source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);

  PlannedStep *steps = NULL;
  size_t step_count = plan_steps(&steps);
  InputEvent *events = (InputEvent *)calloc(step_count, sizeof(InputEvent));
  if (events == NULL) {
    fprintf(stderr, "agent-screen-direct-input: allocation failed\n");
    free(steps);
    return 1;
  }

  FocusResult focus = focus_without_raise();
  if (focus.accepted) sleep_seconds(0.05);
  WakePoint wake = wake_window();

  double input_x = input_x_logical * scale_factor;
  double input_y = input_y_logical * scale_factor;
  move_pointer(input_x, input_y);
  double started = now_mono();
  struct timespec realtime;
  clock_gettime(CLOCK_REALTIME, &realtime);
  double started_epoch_ms = (double)realtime.tv_sec * 1000.0 + (double)realtime.tv_nsec / 1000000.0;
  for (size_t index = 0; index < step_count; index++) {
    PlannedStep *step = &steps[index];
    double deadline = started + step->offset_ms / 1000.0;
    sleep_until(deadline);
    double event_started = now_mono();
    int delta = step->down ? -lines_per_step : lines_per_step;
    post_scroll(delta, input_x, input_y);
    double finished = now_mono();
    events[index].index = (int)index;
    events[index].burst_index = step->burst_index;
    events[index].direction = step->down ? -1 : 1;
    events[index].scheduled_offset_ms = step->offset_ms;
    events[index].time_ms = started_epoch_ms + (event_started - started) * 1000.0;
    events[index].lateness_ms = (event_started - started) * 1000.0 - step->offset_ms;
    events[index].ack_lateness_ms = (finished - event_started) * 1000.0;
  }
  double elapsed_ms = (now_mono() - started) * 1000.0;
  write_json(steps, step_count, events, focus, wake, started_epoch_ms, elapsed_ms);
  free(events);
  free(steps);
  if (event_source != NULL) CFRelease(event_source);
  return 0;
}
