/**
 * One Library size of `bench:libraries`, run by Electron in the sandbox the runner passes in POND_SANDBOX.
 * `prepare` imports a few real image Saves, copies their folders until the Library holds POND_BENCH_SAVES,
 * and indexes them. `measure` opens that Library in a fresh process and records memory and CPU for each scenario.
 */
const { app } = require("electron");
const { spawn, spawnSync } = require("node:child_process");
const { randomBytes } = require("node:crypto");
const {
  existsSync,
  linkSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  writeFileSync,
} = require("node:fs");
const nodePath = require("node:path");
const { setTimeout: sleep } = require("node:timers/promises");
const { cpuPercent } = require("./benchmark/report.cjs");
const { AgentScreenControl } = require("./agent-screen-control.cjs");
const { footprintTotals, snapshot } = require("./benchmark/metrics.cjs");
const {
  driver,
  evalIn,
  keepOffscreen,
  keepPainting,
  openLibrary,
} = require("./harness/driver.cjs");
const {
  benchInputSource,
  browsePatternMetadata,
  browsingInputWarnings,
  inputMetadata,
  interactionLatencyReport,
  interactionMetadata,
  interactiveResizeSchedule,
  parseBenchmarkInput,
  parseBrowsePattern,
  parseInteractive,
  trustedKeyCode,
} = require("./benchmark-input.cjs");
const { card, select } = require("./harness/steps.cjs");

const phase = process.env.POND_BENCH_PHASE;
const size = Number(process.env.POND_BENCH_SAVES);
const sandbox = process.env.POND_SANDBOX;
const output = process.env.POND_BENCH_OUTPUT;
let inputMode;
let browsePattern;
let interactiveMode;
try {
  inputMode = parseBenchmarkInput(process.argv, process.env);
  browsePattern = parseBrowsePattern(process.argv, process.env);
  interactiveMode = parseInteractive(process.argv, process.env);
} catch (error) {
  console.error(`benchmark-library: ${error?.message ?? error}`);
  process.exit(2);
}
const input = inputMetadata(
  inputMode,
  process.env.POND_BENCH_AGENT_INPUT_BACKEND ?? "control",
);
const browse = browsePatternMetadata(browsePattern);
const BENCH_INPUT_SOURCE = benchInputSource();
/** Real imports give every copy a finished record, thumbnail and blurhash to start from. */
const TEMPLATES = 24;
const SETTLE_MS = Number(process.env.POND_BENCH_SETTLE_MS ?? 20_000);
const WINDOW_MS = Number(process.env.POND_BENCH_WINDOW_MS ?? 15_000);
const PREVIEWS = 12;
const BROWSING_ONLY = process.env.POND_BENCH_BROWSING_ONLY === "1";
const WINDOW_SIZE = {
  width: Number(process.env.POND_BENCH_WINDOW_WIDTH ?? 1440),
  height: Number(process.env.POND_BENCH_WINDOW_HEIGHT ?? 1000),
};
const interaction = interactionMetadata(interactiveMode, WINDOW_SIZE);
const PALETTE = [
  ["#0f766e", "#99f6e4"],
  ["#b45309", "#fde68a"],
  ["#1e1b4b", "#818cf8"],
  ["#be123c", "#fecdd3"],
  ["#3f6212", "#d9f99d"],
  ["#0c4a6e", "#e0f2fe"],
];
const IMAGE_SIZES = [
  [1600, 1000],
  [1000, 1400],
  [1200, 1200],
  [1600, 900],
];

if (interactiveMode && !["trusted", "xtest"].includes(inputMode)) {
  console.error(
    "benchmark-library: --interactive currently supports --input=trusted or --input=xtest only.",
  );
  process.exit(2);
}
if (interactiveMode && browsePattern !== "realistic") {
  console.error(
    "benchmark-library: --interactive requires --browse-pattern=realistic.",
  );
  process.exit(2);
}

if (
  !["prepare", "measure"].includes(phase) ||
  !(size > 0) ||
  !sandbox ||
  !(WINDOW_SIZE.width >= 400) ||
  !(WINDOW_SIZE.height >= 400)
) {
  console.error(
    "benchmark-library: run through `pnpm --filter @pond/desktop bench:libraries`.",
  );
  process.exit(1);
}

keepPainting();
const keepWindowsOnscreen =
  process.env.POND_BENCH_ONSCREEN === "1" || inputMode === "agent-screen";
if (inputMode !== "xtest" && !keepWindowsOnscreen) {
  app.on("browser-window-created", (_, win) => keepOffscreen(win));
}

let step = "launch";
const onStep = (name) => {
  step = name;
};
const deadline = setTimeout(
  () => fail(new Error("timed out")),
  Number(process.env.POND_BENCH_TIMEOUT_MS ?? 1_800_000),
);

const statusPath = process.env.POND_BENCH_STATUS;

function writeStatus(state, error = null) {
  if (!statusPath) return;
  writeFileSync(
    statusPath,
    `${JSON.stringify({
      state,
      phase,
      saves: size,
      step,
      error: error
        ? {
            message: error?.message ?? String(error),
            stack: error?.stack ?? null,
          }
        : null,
    })}\n`,
  );
}

function fail(error) {
  clearTimeout(deadline);
  writeStatus("failed", error);
  console.error(`BENCHMARK_FAILED ${phase} ${size} at ${step}`);
  console.error(error?.stack ?? error);
  app.exit(1);
}

async function until(check, ms, what) {
  const started = Date.now();
  while (Date.now() - started < ms) {
    const value = await check();
    if (value) return value;
    await sleep(500);
  }
  throw new Error(`${what} timed out after ${ms} ms`);
}

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/** A ULID, so copies sort and look like the Saves Pond makes. */
function ulid(time) {
  let id = "";
  for (let rest = time, i = 0; i < 10; i++, rest = Math.floor(rest / 32)) {
    id = CROCKFORD[rest % 32] + id;
  }
  for (const byte of randomBytes(16)) id += CROCKFORD[byte % 32];
  return id;
}

/** Copies a Save's folder under a new id: the record is rewritten, every other file is a hard link, so 50,000 Saves cost little disk. */
function copySave(items, templateId, id) {
  const from = nodePath.join(items, `${templateId}.info`);
  const to = nodePath.join(items, `${id}.info`);
  mkdirSync(to);
  for (const name of readdirSync(from)) {
    const target = nodePath.join(to, name.replaceAll(templateId, id));
    if (name.endsWith(".json")) {
      writeFileSync(
        target,
        readFileSync(nodePath.join(from, name), "utf8").replaceAll(
          templateId,
          id,
        ),
      );
    } else {
      linkSync(nodePath.join(from, name), target);
    }
  }
}

const savesCount = (ctx) =>
  ctx
    .query("saves.queryCount", { query: null })
    .then((result) => result.count)
    .catch(() => null);

async function prepare(ctx) {
  const templates = Math.min(TEMPLATES, size);
  for (let index = 0; index < templates; index++) {
    await ctx.seed.image({
      title: `Benchmark ${index + 1}`,
      size: IMAGE_SIZES[index % IMAGE_SIZES.length],
      colors: PALETTE[index % PALETTE.length],
    });
  }
  onStep("templates complete");
  await until(
    async () => {
      const rows = await ctx.query("saves.getMany", { ids: ctx.seed.saves });
      return rows.every((save) => save?.status === "complete");
    },
    120_000,
    "template import",
  );
  const { path } = await ctx.query("library.info");
  const items = nodePath.join(path, "items");
  onStep("copy");
  const now = Date.now();
  for (let index = templates; index < size; index++) {
    copySave(
      items,
      ctx.seed.saves[index % templates],
      ulid(now - (size - index) * 60_000),
    );
  }
  onStep("index");
  /** A rescan of thousands of folders outlasts the harness's query timeout, so start it and watch the count. */
  await ctx.eval('void window.pond.query("library.rescan")');
  const indexed = await until(
    async () => {
      const total = await savesCount(ctx);
      return total === size ? total : null;
    },
    /** About 20 Saves a second at worst, so 100,000 get the time they need. */
    Math.max(600_000, size * 50),
    `indexing ${size} Saves`,
  );
  console.log(`BENCHMARK_PREPARED ${indexed} in ${Date.now() - now} ms`);
}

/** Median of three readings of the total, in MB: physical footprint on macOS, working set elsewhere. */
async function memoryMB() {
  const readings = [];
  for (let index = 0; index < 3; index++) {
    if (index > 0) await sleep(1000);
    const { totals, processes } = snapshot();
    const footprint = await footprintTotals(processes, sandbox);
    readings.push(footprint?.total ?? Math.round(totals.total / 102.4) / 10);
  }
  return readings.sort((a, b) => a - b)[1];
}

/** Runs `work` (or waits) for a window, reading CPU across it and memory at its peak. */
async function scenario(work = () => sleep(WINDOW_MS)) {
  const before = app.getAppMetrics();
  const started = Date.now();
  let peak = 0;
  let running = true;
  const watch = (async () => {
    while (running) {
      const { processes } = snapshot();
      const footprint = await footprintTotals(processes, sandbox);
      const total =
        footprint?.total ??
        processes.reduce((sum, entry) => sum + entry.workingSetMB, 0);
      peak = Math.max(peak, total);
      await sleep(1000);
    }
  })();
  const detail = await work();
  const cpu = cpuPercent(before, app.getAppMetrics(), Date.now() - started);
  running = false;
  await watch;
  return { cpuPercent: cpu, peakMB: Math.round(peak * 10) / 10, detail };
}

async function idle() {
  await sleep(SETTLE_MS);
  const cpu = await scenario();
  return { memoryMB: await memoryMB(), cpuPercent: cpu.cpuPercent };
}

async function installBenchInput(win) {
  const installed = await evalIn(
    win,
    `${BENCH_INPUT_SOURCE}\n;window.__pondBenchInput.configureInputMode(${JSON.stringify(inputMode)}, ${JSON.stringify(input.method)})\n;window.__pondBenchFirstCard ??= window.__pondBenchInput.observeFirstCard({ timeoutMs: 30_000 })\n;Boolean(window.__pondBenchInput)`,
    10_000,
  );
  if (!installed) {
    throw new Error("shared benchmark input script did not install");
  }
}

async function startBrowseTelemetry(win) {
  await evalIn(
    win,
    `window.__pondBenchTelemetry = {
      inputProbe: window.__pondBenchInput.startInputProbe(),
      frameStats: window.__pondBenchInput.startFrameStats(),
    };
    true`,
  );
}

async function stopBrowseTelemetry(win) {
  const telemetry = await evalIn(
    win,
    `(() => {
      const probes = window.__pondBenchTelemetry;
      delete window.__pondBenchTelemetry;
      if (!probes) return null;
      return {
        inputProbe: probes.inputProbe.stop(),
        frameStats: probes.frameStats.stop(),
        thumbnails: window.__pondBenchInput.thumbnailReport(),
      };
    })()`,
  );
  if (!telemetry) {
    throw new Error("shared benchmark browsing telemetry did not start");
  }
  return telemetry;
}

function realisticExpectedSteps(ms, burstMs, pauseMs, tickMs) {
  const cycleMs = burstMs + pauseMs;
  let total = 0;
  for (let burstStart = 0; burstStart < ms; burstStart += cycleMs) {
    const activeMs = Math.min(burstMs, ms - burstStart);
    if (activeMs > 0) total += Math.floor(activeMs / tickMs) + 1;
  }
  return total;
}

function realisticExpectedEndTop(
  startTop,
  maximum,
  ms,
  burstMs,
  pauseMs,
  tickMs,
  stepPixels = 120,
) {
  const cycleMs = burstMs + pauseMs;
  let position = startTop;
  let burstIndex = 0;
  for (let burstStart = 0; burstStart < ms; burstStart += cycleMs) {
    const activeMs = Math.min(burstMs, ms - burstStart);
    if (activeMs > 0) {
      const count = Math.floor(activeMs / tickMs) + 1;
      const direction = burstIndex % 3 === 2 ? -stepPixels : stepPixels;
      position = Math.max(0, Math.min(maximum, position + direction * count));
    }
    burstIndex += 1;
  }
  return position;
}

function sendTrustedMouseClick(win, x, y, clickCount) {
  win.webContents.sendInputEvent({ type: "mouseMove", x, y });
  win.webContents.sendInputEvent({
    type: "mouseDown",
    x,
    y,
    button: "left",
    clickCount,
  });
  win.webContents.sendInputEvent({
    type: "mouseUp",
    x,
    y,
    button: "left",
    clickCount,
  });
}

function sendTrustedKey(win, key) {
  const keyCode = trustedKeyCode(key);
  win.webContents.sendInputEvent({ type: "keyDown", keyCode });
  win.webContents.sendInputEvent({ type: "keyUp", keyCode });
}

async function waitForRenderer(win, js, ms, what) {
  const started = Date.now();
  while (Date.now() - started < ms) {
    if (await evalIn(win, js, 3000)) return true;
    await sleep(50);
  }
  throw new Error(`${what} timed out after ${ms} ms`);
}

async function firstCardPoint(win) {
  const point = await evalIn(
    win,
    `(() => {
      const card = document.querySelector("[data-library-card][data-save-id]");
      const option = card?.querySelector('[role="option"]');
      if (!card || !option) return null;
      const rect = option.getBoundingClientRect();
      return {
        id: card.dataset.saveId,
        x: Math.round(rect.left + rect.width / 2),
        y: Math.round(rect.top + rect.height / 2),
      };
    })()`,
  );
  if (!point)
    throw new Error("interactive prelude found no visible Library card");
  return point;
}

async function driveInteractivePrelude(win) {
  if (inputMode === "xtest") return runXtestInput("prelude");
  const started = Date.now();
  const events = [];
  const record = (action, extra = {}) => {
    events.push({ action, timeMs: Date.now() - started, ...extra });
  };
  const point = await firstCardPoint(win);
  let inputEpochMs = Date.now();
  sendTrustedMouseClick(win, point.x, point.y, 1);
  record("click", {
    epochMs: inputEpochMs,
    x: point.x,
    y: point.y,
    saveId: point.id,
  });
  await sleep(120);
  inputEpochMs = Date.now();
  sendTrustedMouseClick(win, point.x, point.y, 2);
  record("doubleClick", {
    epochMs: inputEpochMs,
    x: point.x,
    y: point.y,
    saveId: point.id,
  });
  await waitForRenderer(
    win,
    'Boolean(document.querySelector("[data-save-details]"))',
    5000,
    "interactive prelude details open",
  );
  await sleep(350);
  inputEpochMs = Date.now();
  sendTrustedKey(win, "ArrowRight");
  record("key", { epochMs: inputEpochMs, key: "ArrowRight" });
  await sleep(120);
  inputEpochMs = Date.now();
  sendTrustedKey(win, "ArrowRight");
  record("key", { epochMs: inputEpochMs, key: "ArrowRight" });
  await sleep(350);
  inputEpochMs = Date.now();
  sendTrustedKey(win, "Escape");
  record("key", { epochMs: inputEpochMs, key: "Escape" });
  await waitForRenderer(
    win,
    '!document.querySelector("[data-save-details]")',
    5000,
    "interactive prelude details close",
  );
  await sleep(200);
  return {
    selectionClicks: 2,
    keyboardNavigationEvents: 2,
    detailsOpenCloseCycles: 1,
    events,
  };
}

async function driveInteractiveResize(win) {
  const schedule = interactiveResizeSchedule(
    WINDOW_SIZE.width,
    WINDOW_SIZE.height,
  );
  const started = Date.now();
  const events = [];
  for (const step of schedule) {
    const waitMs = step.atMs - (Date.now() - started);
    if (waitMs > 0) await sleep(waitMs);
    const inputEpochMs = Date.now();
    win.setContentSize(step.width, step.height);
    const timeMs = Date.now() - started;
    const deadline = Date.now() + 1500;
    let actual = win.getContentSize();
    while (
      Date.now() < deadline &&
      (actual[0] !== step.width || actual[1] !== step.height)
    ) {
      await sleep(25);
      actual = win.getContentSize();
    }
    events.push({
      scheduledOffsetMs: step.atMs,
      timeMs,
      epochMs: inputEpochMs,
      width: step.width,
      height: step.height,
      actualWidth: actual[0],
      actualHeight: actual[1],
      settled: actual[0] === step.width && actual[1] === step.height,
    });
  }
  return events;
}

/** Sends trusted input in short skimming bursts separated by rendering pauses. */
async function browseTrustedRealistic(win) {
  const x = Math.round(WINDOW_SIZE.width / 2);
  const y = Math.round(WINDOW_SIZE.height / 2);
  const tickMs = browse.eventIntervalMs;
  const burstMs = browse.burstMs;
  const pauseMs = browse.pauseMs;
  const cycleMs = burstMs + pauseMs;
  const started = Date.now();
  const end = started + WINDOW_MS;
  let turns = 0;
  let reversals = 0;
  let currentBurst = null;
  let burstTurns = 0;
  let previousDirection = null;
  let burstCount = 0;
  let firstInputEpochMs = null;
  const pendingKeys = interactiveMode
    ? interaction.measuredKeySchedule.map((step) => ({ ...step }))
    : [];
  const interactiveKeyEvents = [];
  while (Date.now() < end) {
    const elapsed = Math.min(WINDOW_MS, Date.now() - started);
    while (pendingKeys.length > 0 && elapsed >= pendingKeys[0].atMs) {
      const step = pendingKeys.shift();
      const inputEpochMs = Date.now();
      sendTrustedKey(win, step.key);
      interactiveKeyEvents.push({
        action: "key",
        key: step.key,
        scheduledOffsetMs: step.atMs,
        timeMs: elapsed,
        epochMs: inputEpochMs,
        latenessMs: elapsed - step.atMs,
      });
    }
    const burstIndex = Math.floor(elapsed / cycleMs);
    const burstElapsed = elapsed % cycleMs;
    if (burstElapsed < burstMs) {
      if (currentBurst !== burstIndex) {
        currentBurst = burstIndex;
        burstTurns = 0;
        burstCount += 1;
      }
      const direction = burstIndex % 3 === 2 ? 120 : -120;
      if (previousDirection !== null && direction !== previousDirection) {
        reversals += 1;
      }
      previousDirection = direction;
      const dueTurns = Math.floor(burstElapsed / tickMs) + 1;
      while (burstTurns < dueTurns) {
        firstInputEpochMs ??= Date.now();
        win.webContents.sendInputEvent({
          type: "mouseWheel",
          x,
          y,
          deltaX: 0,
          deltaY: direction,
        });
        turns += 1;
        burstTurns += 1;
      }
      await sleep(1);
    } else {
      await sleep(10);
    }
  }
  return {
    pattern: "realistic",
    steps: turns,
    expectedSteps: realisticExpectedSteps(WINDOW_MS, burstMs, pauseMs, tickMs),
    events: turns,
    reversals,
    burstCount,
    burstMs,
    pauseMs,
    eventIntervalMs: tickMs,
    firstInputEpochMs,
    interactiveKeyEvents,
  };
}

/** Wheels down the grid for the window, then back up, the way someone skims a Library. */
async function browseTrusted(win) {
  if (browsePattern === "realistic") return browseTrustedRealistic(win);
  const end = Date.now() + WINDOW_MS;
  const x = Math.round(WINDOW_SIZE.width / 2);
  const y = Math.round(WINDOW_SIZE.height / 2);
  let deltaY = -120;
  let turns = 0;
  let reversals = 0;
  while (Date.now() < end) {
    win.webContents.sendInputEvent({
      type: "mouseWheel",
      x,
      y,
      deltaX: 0,
      deltaY,
    });
    await sleep(16);
    turns++;
    if (turns % 200 === 0) {
      deltaY = -deltaY;
      reversals += 1;
    }
  }
  return { steps: turns, events: turns, reversals };
}

async function drainInputEvents(win, expectedEvents, ms = 250) {
  const started = Date.now();
  let observed = 0;
  while (Date.now() - started < ms) {
    observed =
      (await evalIn(
        win,
        "window.__pondBenchTelemetry?.inputProbe.counts().events.wheel ?? 0",
        3000,
      )) ?? 0;
    if (observed >= expectedEvents) break;
    await sleep(10);
  }
  return {
    expectedEvents,
    observedEvents: observed,
    waitMs: Date.now() - started,
    timedOut: observed < expectedEvents,
  };
}

async function browseTrustedWithTelemetry(win) {
  await startBrowseTelemetry(win);
  const resizing = interactiveMode ? driveInteractiveResize(win) : null;
  const dose = await browseTrusted(win);
  const resizeEvents = resizing ? await resizing : null;
  const inputDrain = interactiveMode
    ? await drainInputEvents(win, dose.events)
    : null;
  const telemetry = await stopBrowseTelemetry(win);
  const scroll = telemetry.inputProbe.scroll;
  const detail = {
    ...dose,
    startTop: scroll.startTop,
    endTop: scroll.endTop,
    maximum: scroll.maximum,
    clientWidth: scroll.clientWidth,
    clientHeight: scroll.clientHeight,
    windowWidth: scroll.windowWidth,
    windowHeight: scroll.windowHeight,
    scrollHeight: scroll.scrollHeight,
    scrollMovement: scroll.movement,
    ...telemetry,
  };
  if (resizeEvents) detail.resizeEvents = resizeEvents;
  if (inputDrain) {
    detail.inputDrain = inputDrain;
    detail.inputDrainMs = inputDrain.waitMs;
  }
  return detail;
}

function xtestDose(windowMs) {
  const tickMs = 16;
  const totalTurns = Math.ceil(windowMs / tickMs);
  const args = [
    "mousemove",
    String(Math.round(WINDOW_SIZE.width / 2)),
    String(Math.round(WINDOW_SIZE.height / 2)),
    "sleep",
    "0.2",
  ];
  let remaining = totalTurns;
  let phase = 0;
  while (remaining > 0) {
    const count = Math.min(200, remaining);
    /** X11 button 5 scrolls down and button 4 scrolls up. */
    args.push(
      "click",
      "--delay",
      String(tickMs),
      "--repeat",
      String(count),
      phase % 2 === 0 ? "5" : "4",
    );
    remaining -= count;
    phase += 1;
  }
  return {
    args,
    steps: totalTurns,
    events: totalTurns,
    reversals: Math.floor(totalTurns / 200),
  };
}

async function runXtest(args) {
  await new Promise((resolve, reject) => {
    const child = spawn("xdotool", args, {
      stdio: ["ignore", "ignore", "pipe"],
    });
    let stderr = "";
    child.stderr.on("data", (chunk) => {
      stderr = `${stderr}${chunk}`.slice(-4000);
    });
    child.once("error", reject);
    child.once("close", (code, signal) => {
      if (code === 0) {
        resolve();
      } else {
        reject(
          new Error(
            `xdotool exited with ${code ?? signal}${stderr ? `: ${stderr}` : ""}`,
          ),
        );
      }
    });
  });
}

function xtestInputPoint() {
  return {
    x: Number(process.env.POND_BENCH_XTEST_INPUT_X ?? 500),
    y: Number(process.env.POND_BENCH_XTEST_INPUT_Y ?? 500),
  };
}

function xtestWindowGeometry(id) {
  const result = spawnSync(
    "xdotool",
    ["getwindowgeometry", "--shell", String(id)],
    {
      encoding: "utf8",
    },
  );
  if (result.status !== 0) return null;
  const fields = Object.fromEntries(
    result.stdout
      .trim()
      .split("\n")
      .map((line) => line.split("="))
      .filter((parts) => parts.length === 2),
  );
  return {
    id,
    x: Number(fields.X),
    y: Number(fields.Y),
    width: Number(fields.WIDTH),
    height: Number(fields.HEIGHT),
  };
}

function xtestWindowId() {
  const result = spawnSync(
    "xdotool",
    ["search", "--pid", String(process.pid)],
    {
      encoding: "utf8",
    },
  );
  if (result.status !== 0) {
    throw new Error(
      `xdotool could not find benchmark windows for pid ${process.pid}: ${result.stderr}`,
    );
  }
  const candidates = result.stdout
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .map((id) => xtestWindowGeometry(id))
    .filter((geometry) => geometry?.width >= 400 && geometry?.height >= 400);
  candidates.sort((a, b) => b.width * b.height - a.width * a.height);
  if (!candidates[0]) {
    throw new Error(
      `xdotool found no large benchmark window for pid ${process.pid}`,
    );
  }
  return candidates[0].id;
}

async function prepareXtestWindow(win) {
  win.setPosition(0, 0);
  win.show();
  win.moveTop();
  win.focus();
  await sleep(250);
  const windowId = xtestWindowId();
  spawnSync("xdotool", ["windowactivate", String(windowId)], {
    encoding: "utf8",
  });
  await sleep(250);
  return windowId;
}

async function runXtestInput(mode, environment = {}) {
  const output = nodePath.join(
    sandbox,
    `xtest-input-${mode}-${process.pid}-${Date.now()}.json`,
  );
  const point = xtestInputPoint();
  const childEnvironment = {
    ...process.env,
    POND_BENCH_XTEST_MODE: mode,
    POND_BENCH_XTEST_OUTPUT: output,
    POND_BENCH_XTEST_INPUT_X: String(point.x),
    POND_BENCH_XTEST_INPUT_Y: String(point.y),
  };
  for (const [name, value] of Object.entries(environment)) {
    childEnvironment[name] = String(value);
  }
  await new Promise((resolve, reject) => {
    const child = spawn(
      "python3",
      [nodePath.join(__dirname, "xtest-input.py")],
      {
        env: childEnvironment,
        stdio: ["ignore", "ignore", "pipe"],
      },
    );
    let stderr = "";
    child.stderr.on("data", (chunk) => {
      stderr = `${stderr}${chunk}`.slice(-8000);
    });
    child.once("error", reject);
    child.once("close", (code, signal) => {
      if (code === 0) resolve();
      else {
        reject(
          new Error(
            `xtest-input exited with ${code ?? signal}${stderr ? `: ${stderr}` : ""}`,
          ),
        );
      }
    });
  });
  return JSON.parse(readFileSync(output, "utf8"));
}

function externalBrowsingArguments(expectedSteps) {
  return `${WINDOW_MS}, { steps: ${expectedSteps}, graceMs: 5000, pattern: ${JSON.stringify(browsePattern)}, burstMs: ${browse.burstMs}, pauseMs: ${browse.pauseMs} }`;
}

/**
 * executeJavaScript awaits a promise completion value, so storing the browsing
 * promise and returning true makes this a real happens-before barrier: the async
 * renderer function has already installed its input probe before any OS input starts.
 */
async function startExternalBrowsing(win, expectedSteps) {
  const started = await evalIn(
    win,
    `(() => {
      window.__pondBenchExternalBrowsing =
        window.__pondBenchInput.browseGridExternal(${externalBrowsingArguments(expectedSteps)});
      return true;
    })()`,
    5000,
  );
  if (!started) {
    throw new Error("external browsing telemetry did not start");
  }
}

async function finishExternalBrowsing(win) {
  const detail = await evalIn(
    win,
    `(() => {
      const browsing = window.__pondBenchExternalBrowsing;
      delete window.__pondBenchExternalBrowsing;
      return browsing ?? null;
    })()`,
    WINDOW_MS + 10_000,
  );
  if (!detail) {
    throw new Error("external browsing telemetry did not finish");
  }
  return detail;
}

async function browseXtestRealistic(win) {
  const expectedSteps = realisticExpectedSteps(
    WINDOW_MS,
    browse.burstMs,
    browse.pauseMs,
    browse.eventIntervalMs,
  );
  const resizeSchedule = interactiveMode
    ? interactiveResizeSchedule(WINDOW_SIZE.width, WINDOW_SIZE.height)
    : [];
  await startExternalBrowsing(win, expectedSteps);
  const dose = await runXtestInput("measure", {
    POND_BENCH_WINDOW_MS: WINDOW_MS,
    POND_BENCH_XTEST_BURST_MS: browse.burstMs,
    POND_BENCH_XTEST_PAUSE_MS: browse.pauseMs,
    POND_BENCH_XTEST_STEP_MS: browse.eventIntervalMs,
    POND_BENCH_XTEST_WINDOW_ID: xtestWindowId(),
    POND_BENCH_XTEST_KEY_SCHEDULE: JSON.stringify(
      interactiveMode ? interaction.measuredKeySchedule : [],
    ),
    POND_BENCH_XTEST_RESIZE_SCHEDULE: JSON.stringify(resizeSchedule),
  });
  const detail = await finishExternalBrowsing(win);
  const expectedEndTop = realisticExpectedEndTop(
    detail.startTop,
    detail.initialMaximum,
    WINDOW_MS,
    browse.burstMs,
    browse.pauseMs,
    browse.eventIntervalMs,
  );
  const result = {
    ...detail,
    expectedEndTop,
    reversals: dose.reversals,
    xtest: {
      steps: dose.steps,
      events: dose.steps,
      reversals: dose.reversals,
      input: dose,
    },
  };
  if (interactiveMode) {
    result.interactiveKeyEvents = dose.interactiveKeyEvents;
    result.resizeEvents = dose.resizeEvents;
  }
  return result;
}

async function browseXtest(win) {
  if (browsePattern === "realistic") return browseXtestRealistic(win);
  const dose = xtestDose(WINDOW_MS);
  await startExternalBrowsing(win, dose.steps);
  await runXtest(dose.args);
  const detail = await finishExternalBrowsing(win);
  return {
    ...detail,
    xtest: {
      steps: dose.steps,
      events: dose.events,
      reversals: dose.reversals,
    },
  };
}

async function agentWindowMetadata() {
  const metadataPath = nodePath.join(sandbox, "agent-window.json");
  const deadline = Date.now() + 5000;
  while (Date.now() < deadline) {
    if (existsSync(metadataPath)) {
      const metadata = JSON.parse(readFileSync(metadataPath, "utf8"));
      if (
        Number.isInteger(metadata.pid) &&
        Number.isInteger(metadata.windowId)
      ) {
        return metadata;
      }
    }
    await sleep(50);
  }
  throw new Error("Agent Screen window metadata did not arrive");
}

let bundledDirectInputHelper = null;

function directInputHelper() {
  if (bundledDirectInputHelper && existsSync(bundledDirectInputHelper)) {
    return bundledDirectInputHelper;
  }
  const bundle = nodePath.join(sandbox, "PondBenchInput.app");
  const contents = nodePath.join(bundle, "Contents");
  const macos = nodePath.join(contents, "MacOS");
  mkdirSync(macos, { recursive: true });
  writeFileSync(
    nodePath.join(contents, "Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>PondBenchInput</string>
  <key>CFBundleIdentifier</key><string>dev.pond.benchmark.input</string>
  <key>CFBundleName</key><string>PondBenchInput</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
</dict>
</plist>
`,
  );
  const executable = nodePath.join(macos, "PondBenchInput");
  const source = nodePath.join(__dirname, "agent-screen-direct-input.c");
  const built = spawnSync(
    "clang",
    [
      "-O2",
      "-Wall",
      "-Wextra",
      "-Werror",
      "-framework",
      "CoreGraphics",
      "-framework",
      "ApplicationServices",
      "-o",
      executable,
      source,
    ],
    { encoding: "utf8" },
  );
  if (built.status !== 0) {
    throw new Error(
      `could not build the bundled direct-input helper: ${built.stderr || built.stdout || built.error?.message || built.status}`,
    );
  }
  bundledDirectInputHelper = executable;
  return executable;
}

function agentLocalInputPoint() {
  return {
    x: Number(process.env.POND_BENCH_AGENT_INPUT_X ?? 500),
    y: Number(process.env.POND_BENCH_AGENT_INPUT_Y ?? 500),
  };
}

function agentDirectInputPoint(metadata) {
  const local = agentLocalInputPoint();
  return {
    x: (metadata?.x ?? 0) + local.x,
    y: (metadata?.y ?? 0) + local.y,
  };
}

async function runAgentScreenInput() {
  const inputOutput = nodePath.join(
    sandbox,
    `agent-screen-input-${process.pid}-${Date.now()}.json`,
  );
  const direct = process.env.POND_BENCH_AGENT_INPUT_BACKEND === "direct";
  const metadata = await agentWindowMetadata();
  const inputAt = direct
    ? agentDirectInputPoint(metadata)
    : agentLocalInputPoint();

  if (direct) {
    const helper = directInputHelper();
    const errorOutput = `${inputOutput}.error`;
    const token = randomBytes(8).toString("hex");
    const requestPath = nodePath.join(
      sandbox,
      "agent-screen-input-request.json",
    );
    const temporaryRequest = `${requestPath}.${token}.tmp`;
    writeFileSync(
      temporaryRequest,
      `${JSON.stringify({
        token,
        helperPath: helper,
        outputPath: inputOutput,
        errorPath: errorOutput,
        pid: metadata.pid,
        windowId: metadata.windowId,
        windowX: metadata.x ?? 0,
        windowY: metadata.y ?? 0,
        windowWidth: metadata.width ?? 0,
        windowHeight: metadata.height ?? 0,
        inputX: inputAt.x,
        inputY: inputAt.y,
        scale: Number(process.env.POND_BENCH_AGENT_SCALE ?? 1),
        windowMs: WINDOW_MS,
      })}\n`,
    );
    renameSync(temporaryRequest, requestPath);

    const deadline = Date.now() + WINDOW_MS + 20_000;
    while (Date.now() < deadline) {
      if (existsSync(errorOutput)) {
        throw new Error(readFileSync(errorOutput, "utf8").trim());
      }
      if (existsSync(inputOutput)) {
        try {
          return JSON.parse(readFileSync(inputOutput, "utf8"));
        } catch {
          await sleep(25);
          continue;
        }
      }
      await sleep(25);
    }
    throw new Error("externally launched direct input did not finish");
  }

  const script = nodePath.join(__dirname, "agent-screen-input.cjs");
  const environment = {
    ...process.env,
    POND_BENCH_AGENT_INPUT_OUTPUT: inputOutput,
    POND_BENCH_AGENT_INPUT_X: String(inputAt.x),
    POND_BENCH_AGENT_INPUT_Y: String(inputAt.y),
    POND_BENCH_WINDOW_MS: String(WINDOW_MS),
    ELECTRON_RUN_AS_NODE: "1",
  };
  await new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [script], {
      env: environment,
      stdio: ["ignore", "ignore", "pipe"],
    });
    let stderr = "";
    child.stderr.on("data", (chunk) => {
      stderr = `${stderr}${chunk}`.slice(-8000);
    });
    child.once("error", reject);
    child.once("close", (code, signal) => {
      if (code === 0) resolve();
      else
        reject(
          new Error(
            `agent-screen input exited with ${code ?? signal}${stderr ? `: ${stderr}` : ""}`,
          ),
        );
    });
  });
  return JSON.parse(readFileSync(inputOutput, "utf8"));
}

async function wakeAgentScreenWindow(win) {
  const control = new AgentScreenControl(process.env.POND_BENCH_AGENT_SOCKET);
  await control.connect();
  const scale = Number(process.env.POND_BENCH_AGENT_SCALE ?? 1);
  const logicalAt = agentLocalInputPoint();
  const at = {
    x: logicalAt.x * scale,
    y: logicalAt.y * scale,
  };
  try {
    await control.call(
      "scroll",
      {
        displayId: Number(process.env.POND_BENCH_AGENT_DISPLAY_ID),
        sessionKey: process.env.POND_BENCH_AGENT_SESSION_KEY,
        x: at.x,
        y: at.y,
        deltaX: 0,
        deltaY: -1,
        modifiers: [],
      },
      3000,
    );
  } finally {
    control.close();
  }
  await sleep(200);
  await evalIn(
    win,
    "window.__pondBenchInput.findGridScroller()?.scrollTop && (window.__pondBenchInput.findGridScroller().scrollTop = 0)",
    3000,
  );
  return { x: logicalAt.x, y: logicalAt.y, deltaY: -1 };
}

async function browseAgentScreen(win) {
  const windowMetadata = agentWindowMetadata();
  if (process.env.POND_BENCH_AGENT_INPUT_BACKEND === "direct") {
    directInputHelper();
  }
  const expectedSteps = realisticExpectedSteps(
    WINDOW_MS,
    browse.burstMs,
    browse.pauseMs,
    browse.eventIntervalMs,
  );
  const direct = process.env.POND_BENCH_AGENT_INPUT_BACKEND === "direct";
  const controlWake = direct ? null : await wakeAgentScreenWindow(win);
  await startExternalBrowsing(win, expectedSteps);
  const dose = await runAgentScreenInput();
  const detail = await finishExternalBrowsing(win);
  const expectedEndTop = realisticExpectedEndTop(
    detail.startTop,
    detail.initialMaximum,
    WINDOW_MS,
    browse.burstMs,
    browse.pauseMs,
    browse.eventIntervalMs,
  );
  return {
    ...detail,
    expectedEndTop,
    agentScreen: {
      backend:
        process.env.POND_BENCH_AGENT_INPUT_BACKEND === "direct"
          ? "direct"
          : "control",
      displayId: Number(process.env.POND_BENCH_AGENT_DISPLAY_ID),
      scale: Number(process.env.POND_BENCH_AGENT_SCALE ?? 1),
      window: await windowMetadata,
      controlWake,
      input: dose,
    },
  };
}

function browseMeasured(win) {
  if (inputMode === "agent-screen") {
    if (browsePattern !== "realistic") {
      throw new Error(
        "--browse-pattern=stress is not implemented for Agent Screen input",
      );
    }
    return browseAgentScreen(win);
  }
  if (inputMode === "xtest") {
    return browseXtest(win);
  }
  if (inputMode === "untrusted") {
    return evalIn(
      win,
      `window.__pondBenchInput.browseGridWithTelemetry(${WINDOW_MS}, { pattern: ${JSON.stringify(browsePattern)} })`,
      WINDOW_MS + 30_000,
    );
  }
  return browseTrustedWithTelemetry(win);
}

/** Opens the first cards in the grid one after another and lets each preview load before closing it. */
async function preview(ctx, win) {
  if (inputMode !== "trusted") {
    return evalIn(
      win,
      `window.__pondBenchInput.previewCards(${PREVIEWS})`,
      60_000,
    );
  }
  const ids = await ctx.eval(
    `[...document.querySelectorAll("[data-library-card][data-save-id]")].slice(0, ${PREVIEWS}).map((el) => el.dataset.saveId)`,
  );
  if (ids.length === 0) throw new Error("The grid shows no cards to preview");
  for (const id of ids) {
    await select(ctx, id);
    await ctx.key("Enter");
    await ctx.waitFor("[data-save-details]");
    await sleep(800);
    await ctx.key("Escape");
    await ctx.waitFor(card(id));
  }
  return { count: ids.length, ids };
}

async function measure(ctx, win) {
  await installBenchInput(win);
  const firstCard = await evalIn(win, "window.__pondBenchFirstCard", 35_000);
  const total = await savesCount(ctx);
  if (total !== size)
    throw new Error(`Library holds ${total} of ${size} Saves`);
  const scenarios = {};
  if (!BROWSING_ONLY) {
    onStep("idle, window open");
    scenarios["window-open"] = await idle();
  }
  onStep("browsing");
  await ctx.navigate("/");
  const browsingWarmup = await evalIn(
    win,
    `window.__pondBenchInput.warmGridPagination({ expectedCount: ${size} })`,
    75_000,
  );
  const browsingGeometry = await evalIn(
    win,
    "window.__pondBenchInput.settleGridGeometry()",
    35_000,
  );
  if (inputMode === "xtest") await prepareXtestWindow(win);
  let interactivePrelude = null;
  if (interactiveMode) {
    await evalIn(
      win,
      `(() => {
        window.__pondBenchInteractionProbe =
          window.__pondBenchInput.startInteractionProbe();
        return true;
      })()`,
      5000,
    );
    interactivePrelude = await driveInteractivePrelude(win);
  }
  const browsing = await scenario(() => browseMeasured(win));
  const scrollSettle = await evalIn(
    win,
    "window.__pondBenchInput.settleGridScroll()",
    5000,
  );
  const thumbnailDecodeSettle = await evalIn(
    win,
    "window.__pondBenchInput.settleCardThumbnails()",
    20_000,
  );
  const interactionProbe = interactiveMode
    ? await evalIn(
        win,
        `(() => {
          const probe = window.__pondBenchInteractionProbe;
          delete window.__pondBenchInteractionProbe;
          return probe ? probe.stop() : null;
        })()`,
        5000,
      )
    : null;
  scenarios.browsing = {
    memoryMB: browsing.peakMB,
    cpuPercent: browsing.cpuPercent,
    ...(browsing.detail ?? {}),
    scrollSettle,
    thumbnailDecodeSettle,
    paginationWarmup: browsingWarmup,
    geometry: browsingGeometry,
  };
  if (interactivePrelude)
    scenarios.browsing.interactivePrelude = interactivePrelude;
  if (interactionProbe) scenarios.browsing.interaction = interactionProbe;
  if (interactiveMode) {
    scenarios.browsing.interactionLatency = interactionLatencyReport(
      scenarios.browsing,
    );
  }
  if (!BROWSING_ONLY) {
    onStep("previews");
    await ctx.navigate("/");
    const previews = await scenario(() => preview(ctx, win));
    scenarios.previews = {
      memoryMB: previews.peakMB,
      cpuPercent: previews.cpuPercent,
      ...(previews.detail ?? {}),
    };
    onStep("idle, window closed");
    /** Windows and Linux quit on last close unless a tray keeps Pond resident, which this scenario models. */
    if (process.platform !== "darwin") {
      app.removeAllListeners("window-all-closed");
      app.on("window-all-closed", () => {});
    }
    await new Promise((resolve) => {
      win.once("closed", resolve);
      win.close();
    });
    scenarios["window-closed"] = await idle();
  }
  const validityWarnings = browsingInputWarnings(scenarios.browsing, {
    windowMs: WINDOW_MS,
    expectedTrusted: input.trusted,
    expectedResults: size,
    interactive: interactiveMode,
    browsePattern,
    burstMs: browse.burstMs,
    pauseMs: browse.pauseMs,
    eventIntervalMs: browse.eventIntervalMs,
  });
  return { scenarios, firstCard, validityWarnings };
}

async function main() {
  const win = await openLibrary(sandbox, {
    size: WINDOW_SIZE,
    onStep,
    onReloadDomReady: phase === "measure" ? installBenchInput : undefined,
  });
  if (keepWindowsOnscreen) {
    win.webContents.setBackgroundThrottling(false);
    win.setContentSize(WINDOW_SIZE.width, WINDOW_SIZE.height);
    if (inputMode === "agent-screen") {
      const metadataPath = nodePath.join(sandbox, "agent-window.json");
      if (existsSync(metadataPath)) {
        const metadata = JSON.parse(readFileSync(metadataPath, "utf8"));
        const bounds = win.getBounds();
        writeFileSync(
          metadataPath,
          `${JSON.stringify({ ...metadata, ...bounds })}\n`,
        );
      }
    } else {
      win.setPosition(0, 0);
      win.show();
      win.moveTop();
    }
  }
  const ctx = driver(win, { sandbox, onStep });
  if (phase === "prepare") {
    await prepare(ctx);
    clearTimeout(deadline);
    writeStatus("completed");
    app.exit(0);
    return;
  }
  const { scenarios, firstCard, validityWarnings } = await measure(ctx, win);
  clearTimeout(deadline);
  const run = {
    saves: size,
    platform: process.platform,
    arch: process.arch,
    electron: process.versions.electron,
    memory: process.platform === "darwin" ? "footprint" : "working set",
    input,
    browse,
    interaction,
    windowPlacement:
      keepWindowsOnscreen || inputMode === "xtest" ? "onscreen" : "offscreen",
    firstCard,
    scenarios,
    validityWarnings,
  };
  if (output) writeFileSync(output, JSON.stringify(run, null, 2));
  writeStatus("completed");
  console.log(`BENCHMARK_MEASURED ${JSON.stringify(run)}`);
  app.exit(0);
}

import("../out/main/index.js").catch(fail);
main().catch(fail);
