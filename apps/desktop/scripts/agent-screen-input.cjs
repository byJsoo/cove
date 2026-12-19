const { writeFileSync } = require("node:fs");
const { performance } = require("node:perf_hooks");
const { setTimeout: sleep } = require("node:timers/promises");
const { AgentScreenControl } = require("./agent-screen-control.cjs");

const output = process.env.POND_BENCH_AGENT_INPUT_OUTPUT;
const displayId = Number(process.env.POND_BENCH_AGENT_DISPLAY_ID);
const scale = Number(process.env.POND_BENCH_AGENT_SCALE ?? 1);
const durationMs = Number(process.env.POND_BENCH_WINDOW_MS ?? 15_000);
const linesPerStep = Number(process.env.POND_BENCH_AGENT_LINES_PER_STEP ?? 2);
const inputX = Number(process.env.POND_BENCH_AGENT_INPUT_X ?? 500) * scale;
const inputY = Number(process.env.POND_BENCH_AGENT_INPUT_Y ?? 500) * scale;
const burstMs = 1200;
const pauseMs = 900;
const stepMs = 32;

if (!output || !Number.isInteger(displayId) || displayId <= 0) {
  console.error(
    "agent-screen-input: POND_BENCH_AGENT_INPUT_OUTPUT and POND_BENCH_AGENT_DISPLAY_ID are required",
  );
  process.exit(2);
}

function plan(duration) {
  const steps = [];
  const cycleMs = burstMs + pauseMs;
  for (let burstStart = 0; burstStart < duration; burstStart += cycleMs) {
    const burstIndex = Math.floor(burstStart / cycleMs);
    const activeMs = Math.min(burstMs, duration - burstStart);
    if (activeMs <= 0) continue;
    const count = Math.floor(activeMs / stepMs) + 1;
    const down = burstIndex % 3 !== 2;
    for (let step = 0; step < count; step++) {
      steps.push({ offsetMs: burstStart + step * stepMs, burstIndex, down });
    }
  }
  return steps;
}

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const index = Math.min(
    sorted.length - 1,
    Math.ceil((p / 100) * sorted.length) - 1,
  );
  return sorted[index];
}

async function sleepUntil(deadline) {
  for (;;) {
    const remaining = deadline - performance.now();
    if (remaining <= 0) return;
    if (remaining > 3) await sleep(remaining - 2);
    else {
      await new Promise((resolve) => {
        setImmediate(resolve);
      });
    }
  }
}

async function main() {
  const control = new AgentScreenControl(process.env.POND_BENCH_AGENT_SOCKET);
  await control.connect();
  const steps = plan(durationMs);
  const events = [];
  try {
    await control.call(
      "move",
      {
        displayId,
        x: inputX,
        y: inputY,
        modifiers: [],
      },
      3000,
    );
    const started = performance.now();
    const startedEpochMs = Date.now();
    for (const [index, step] of steps.entries()) {
      await sleepUntil(started + step.offsetMs);
      const timeMs = Date.now();
      await control.call(
        "scroll",
        {
          displayId,
          x: inputX,
          y: inputY,
          deltaX: 0,
          deltaY: step.down ? -linesPerStep : linesPerStep,
          modifiers: [],
        },
        3000,
      );
      events.push({
        index,
        burstIndex: step.burstIndex,
        direction: step.down ? -1 : 1,
        scheduledOffsetMs: step.offsetMs,
        timeMs,
        latenessMs: performance.now() - started - step.offsetMs,
      });
    }
    const elapsedMs = performance.now() - started;
    const lateness = events.map((event) => event.latenessMs);
    writeFileSync(
      output,
      `${JSON.stringify(
        {
          pattern: "realistic-agent-screen",
          steps: events.length,
          events: events.length,
          expectedSteps: steps.length,
          inputEvents: events,
          logicalLinesPerStep: linesPerStep,
          logicalPixelsPerStep: linesPerStep * 60,
          startedEpochMs,
          elapsedMs,
          maxLatenessMs: Math.max(0, ...lateness),
          p95LatenessMs: percentile(lateness, 95),
          meanLatenessMs:
            lateness.reduce((sum, value) => sum + value, 0) /
            Math.max(1, lateness.length),
        },
        null,
        2,
      )}\n`,
    );
  } finally {
    control.close();
  }
}

function fail(error) {
  console.error(error?.stack ?? error);
  process.exit(1);
}

main().catch(fail);
