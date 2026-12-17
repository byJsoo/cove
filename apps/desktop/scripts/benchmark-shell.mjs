/**
 * Measures cove-shell's complete Linux process tree on Libraries prepared by the
 * upstream Electron benchmark. The runner never deletes the sandbox, WebKit profile,
 * shell report, event log, process samples, or child-process logs.
 */
import { execFileSync, spawn } from "node:child_process";
import {
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const require = createRequire(import.meta.url);
const { formatTable } = require("./benchmark/report.cjs");
const { browsingInputWarnings } = require("./benchmark-input.cjs");
const {
  linuxConstants,
  sampleProcessTree,
  treeCpuPercent,
} = require("./benchmark/process-tree.cjs");
const {
  locateLibraryArtifacts,
  parseBenchShellArgs,
  usage,
} = require("./benchmark-shell-lib.cjs");

const here = import.meta.dirname;
const repoRoot = path.resolve(here, "../../..");
const desktopRoot = path.resolve(here, "..");
const SCENARIOS = ["window-open", "browsing", "previews"];
const WINDOW_WIDTH = 1440;
const WINDOW_HEIGHT = 1000;

function fail(message) {
  console.error(`bench:shell: ${message}`);
  process.exit(1);
}

let options;
try {
  options = parseBenchShellArgs(process.argv.slice(2));
} catch (error) {
  console.error(error?.message ?? error);
  process.exit(2);
}
if (options.help) {
  console.log(usage());
  process.exit(0);
}
if (process.platform !== "linux") {
  fail("the process-tree sampler currently supports Linux /proc only");
}

function isFile(pathname) {
  try {
    return statSync(pathname).isFile();
  } catch {
    return false;
  }
}

function resolveShellBinary() {
  const explicit = options.shellBinary ?? process.env.COVE_SHELL_BINARY;
  if (explicit) {
    const resolved = path.resolve(explicit);
    if (isFile(resolved)) return resolved;
    throw new Error(`cove-shell binary does not exist at ${resolved}`);
  }
  const candidates = [];
  if (process.env.CARGO_TARGET_DIR) {
    candidates.push(
      path.join(process.env.CARGO_TARGET_DIR, "release", "cove-shell"),
      path.join(process.env.CARGO_TARGET_DIR, "debug", "cove-shell"),
    );
  }
  candidates.push(
    path.join(repoRoot, "crates/cove-shell/target/release/cove-shell"),
    path.join(repoRoot, "crates/cove-shell/target/debug/cove-shell"),
  );
  const found = candidates.find(isFile);
  if (found) return found;
  throw new Error(
    `cove-shell binary not found; pass --shell-binary or build the crate first (looked in ${candidates.join(", ")})`,
  );
}

function resolveRendererRoot() {
  const root = path.resolve(
    options.rendererRoot ?? path.join(desktopRoot, "out/renderer"),
  );
  if (!existsSync(path.join(root, "index.html"))) {
    throw new Error(
      `upstream renderer index.html is missing at ${root}; build @pond/desktop first or pass --renderer-root`,
    );
  }
  return root;
}

function commandOutput(command, args) {
  try {
    return execFileSync(command, args, { encoding: "utf8" }).trim() || null;
  } catch {
    return null;
  }
}

function binaryCargoProfile(binary) {
  const normalized = binary.replaceAll("\\", "/");
  if (/\/debug\/[^/]+$/.test(normalized)) return "debug";
  if (/\/release\/[^/]+$/.test(normalized)) return "release";
  return "unknown";
}

function shellMetadata(rendererRoot) {
  const cargo = readFileSync(
    path.join(repoRoot, "crates/cove-shell/Cargo.toml"),
    "utf8",
  );
  const version = cargo.match(/^version = "([^"]+)"$/m)?.[1] ?? null;
  const tauri = cargo.match(/^tauri = \{ version = "=?([^",]+)"/m)?.[1] ?? null;
  return {
    name: "cove-shell",
    version,
    tauri,
    webkitGTK: commandOutput("pkg-config", ["--modversion", "webkit2gtk-4.1"]),
    gtk: commandOutput("pkg-config", ["--modversion", "gtk+-3.0"]),
    renderer: {
      root: rendererRoot,
      upstreamVersion: require("../package.json").version,
    },
  };
}

function spawnLoggedProcess(command, args, { cwd, env, logPath }) {
  mkdirSync(path.dirname(logPath), { recursive: true });
  const stream = createWriteStream(logPath);
  const child = spawn(command, args, {
    cwd,
    env,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let tail = "";
  const append = (chunk) => {
    stream.write(chunk);
    tail = `${tail}${chunk.toString("utf8")}`.slice(-20_000);
  };
  child.stdout.on("data", append);
  child.stderr.on("data", append);
  const done = new Promise((resolve) => {
    let settled = false;
    const finish = (result) => {
      if (settled) return;
      settled = true;
      stream.end(() => resolve(result));
    };
    child.once("error", (error) => finish({ code: null, signal: null, error }));
    child.once("close", (code, signal) =>
      finish({ code, signal, error: null }),
    );
  });
  return {
    child,
    done,
    tail: () => tail,
  };
}

async function runLogged(command, args, { label, cwd, env, logPath }) {
  const spawned = spawnLoggedProcess(command, args, { cwd, env, logPath });
  const result = await spawned.done;
  if (!result.error && result.code === 0) return;
  const detail = spawned.tail() ? `\n${spawned.tail()}` : "";
  throw new Error(
    `${label} failed (${result.error?.message ?? `exit ${result.code ?? result.signal}`}); log preserved at ${logPath}${detail}`,
  );
}

async function prepareSandbox(size, sandbox, runDir) {
  const electronMain = path.join(desktopRoot, "out/main/index.js");
  if (!existsSync(electronMain)) {
    throw new Error(
      `upstream Electron build is missing at ${electronMain}; run \`pnpm --filter @pond/desktop build\` before preparing a corpus`,
    );
  }
  const logPath = path.join(runDir, "electron-prepare.log");
  await runLogged(
    require("electron"),
    [path.join(here, "benchmark-library.cjs")],
    {
      label: `Electron prepare for ${size} Saves`,
      cwd: repoRoot,
      env: {
        ...process.env,
        POND_SANDBOX: sandbox,
        POND_BENCH_PHASE: "prepare",
        POND_BENCH_SAVES: String(size),
        POND_BENCH_OUTPUT: path.join(runDir, "electron-prepare-result.json"),
      },
      logPath,
    },
  );
  return { prepareLogPath: logPath };
}

/** Polls the tiny append-only marker file; boundary latency is normally below one 25 ms poll tick. */
function watchBenchEvents(file, onEvent) {
  let completeLines = 0;
  let stopped = false;
  const errors = [];
  const read = () => {
    if (stopped) return;
    let text;
    try {
      text = readFileSync(file, "utf8");
    } catch {
      return;
    }
    const lines = text.split("\n");
    const complete = lines.length - 1;
    if (complete < completeLines) completeLines = 0;
    for (let index = completeLines; index < complete; index++) {
      completeLines = index + 1;
      const line = lines[index].trim();
      if (!line) continue;
      let event;
      try {
        event = JSON.parse(line);
      } catch (error) {
        errors.push(
          `malformed bench event line ${index + 1}: ${error.message}`,
        );
        continue;
      }
      try {
        onEvent(event);
      } catch (error) {
        errors.push(
          `bench event handler failed on line ${index + 1}: ${error.message}`,
        );
      }
    }
  };
  const timer = setInterval(read, 25);
  read();
  return {
    errors,
    read,
    stop() {
      stopped = true;
      clearInterval(timer);
    },
  };
}

function xtestDose(windowMs) {
  const tickMs = 16;
  const totalTurns = Math.ceil(windowMs / tickMs);
  const args = [
    "mousemove",
    String(Math.round(WINDOW_WIDTH / 2)),
    String(Math.round(WINDOW_HEIGHT / 2)),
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

async function findXtestWindow(rootPid) {
  const deadline = Date.now() + 3000;
  while (Date.now() < deadline) {
    const byPid = commandOutput("xdotool", [
      "search",
      "--pid",
      String(rootPid),
    ]);
    const ids = (byPid ?? "").split(/\s+/).filter(Boolean);
    if (ids.length > 0) return { id: ids.at(-1), method: "pid" };
    const byName = commandOutput("xdotool", ["search", "--name", "Cove Shell"]);
    const named = (byName ?? "").split(/\s+/).filter(Boolean);
    if (named.length > 0) return { id: named.at(-1), method: "title" };
    await sleep(100);
  }
  return null;
}

function tryXdotool(args) {
  try {
    execFileSync("xdotool", args.map(String), { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

function createXtestInputDriver(rootPid, windowMs) {
  let running = null;
  const start = async () => {
    const found = await findXtestWindow(rootPid);
    const positioning = [];
    if (found) {
      positioning.push(
        {
          action: "windowmove",
          ok: tryXdotool(["windowmove", found.id, 0, 0]),
        },
        {
          action: "windowraise",
          ok: tryXdotool(["windowraise", found.id]),
        },
        {
          action: "windowactivate",
          ok: tryXdotool(["windowactivate", found.id]),
        },
      );
    }
    const dose = xtestDose(windowMs);
    await runXtest(dose.args);
    return {
      windowId: found?.id ?? null,
      windowLookup: found?.method ?? null,
      positioning,
      steps: dose.steps,
      events: dose.events,
      reversals: dose.reversals,
    };
  };
  return {
    handleBenchEvent(event) {
      if (event.name !== "browsing" || event.phase !== "start" || running) {
        return;
      }
      running = start();
      // oxlint-disable-next-line typescript/use-unknown-in-catch-callback-variable -- plain JavaScript cannot annotate the rejection as unknown.
      running.catch((error) => {
        console.error(
          `bench:shell: xtest input failed: ${error?.message ?? error}`,
        );
      });
    },
    async finish() {
      if (!running) {
        throw new Error("xtest input never started at the browsing boundary");
      }
      return running;
    },
  };
}

function createProcessSampler(rootPid, { pageSize, sampleMs }) {
  const samples = [];
  let stopped = false;
  const sampleNow = (label) => {
    if (stopped) return null;
    const sample = sampleProcessTree(rootPid, { pageSize });
    sample.label = label;
    samples.push(sample);
    return sample;
  };
  sampleNow("spawn");
  const timer = setInterval(() => sampleNow("interval"), sampleMs);
  return {
    samples,
    sampleNow,
    stop() {
      stopped = true;
      clearInterval(timer);
    },
  };
}

function signalProcessTree(rootPid, signal, pageSize) {
  const sample = sampleProcessTree(rootPid, { pageSize });
  for (const entry of [...sample.processes].reverse()) {
    try {
      process.kill(entry.pid, signal);
    } catch {
      /** The process may already have exited. */
    }
  }
}

async function terminateProcessTree(rootPid, pageSize) {
  signalProcessTree(rootPid, "SIGTERM", pageSize);
  await sleep(2000);
  signalProcessTree(rootPid, "SIGKILL", pageSize);
}

async function measureShellProcess({
  binary,
  args,
  eventsPath,
  reportPath,
  shellLogPath,
  processSamplesPath,
  timeoutMs,
  sampleMs,
  clockTicks,
  pageSize,
  xtestInput = false,
  windowMs,
}) {
  const spawned = spawnLoggedProcess(binary, args, {
    cwd: repoRoot,
    env: process.env,
    logPath: shellLogPath,
  });
  if (!spawned.child.pid) {
    throw new Error(
      `could not start cove-shell; log preserved at ${shellLogPath}`,
    );
  }
  const sampler = createProcessSampler(spawned.child.pid, {
    pageSize,
    sampleMs,
  });
  const xtestDriver = xtestInput
    ? createXtestInputDriver(spawned.child.pid, windowMs)
    : null;
  const markers = [];
  const watcher = watchBenchEvents(eventsPath, (event) => {
    xtestDriver?.handleBenchEvent(event);
    const sample = sampler.sampleNow(`marker:${event.name}:${event.phase}`);
    if (sample) {
      markers.push({
        ...event,
        measuredAtMs: sample.atMs,
        sampleIndex: sampler.samples.length - 1,
      });
    }
  });
  let timedOut = false;
  const timeout = setTimeout(() => {
    timedOut = true;
    void terminateProcessTree(spawned.child.pid, pageSize);
  }, timeoutMs);
  const result = await spawned.done;
  clearTimeout(timeout);
  watcher.read();
  watcher.stop();
  sampler.sampleNow("exit");
  sampler.stop();
  writeFileSync(
    processSamplesPath,
    `${JSON.stringify(
      {
        schemaVersion: 1,
        rootPid: spawned.child.pid,
        clockTicks,
        pageSize,
        intervalMs: sampleMs,
        samples: sampler.samples,
      },
      null,
      2,
    )}\n`,
  );
  if (result.error) {
    throw new Error(
      `could not start cove-shell: ${result.error.message}; log preserved at ${shellLogPath}`,
    );
  }
  if (timedOut) {
    throw new Error(
      `cove-shell measurement timed out after ${timeoutMs} ms; log preserved at ${shellLogPath}`,
    );
  }
  if (result.code !== 0) {
    throw new Error(
      `cove-shell exited with ${result.code ?? result.signal}; log preserved at ${shellLogPath}`,
    );
  }
  if (watcher.errors.length > 0) {
    throw new Error(`bench event errors: ${watcher.errors.join("; ")}`);
  }
  if (!existsSync(reportPath)) {
    throw new Error(
      `cove-shell exited without writing its boot report at ${reportPath}`,
    );
  }
  const xtest = xtestDriver ? await xtestDriver.finish() : null;
  const report = JSON.parse(readFileSync(reportPath, "utf8"));
  return {
    markers,
    report,
    samples: sampler.samples,
    exit: result,
    xtest,
  };
}

function markerFor(markers, name, phase) {
  const matches = markers.filter(
    (marker) => marker.name === name && marker.phase === phase,
  );
  if (matches.length !== 1) {
    throw new Error(
      `expected exactly one ${name} ${phase} bench marker, found ${matches.length}`,
    );
  }
  return matches[0];
}

function validateMarkerSequence(markers) {
  const expected = [
    ["run", "start"],
    ["window-open", "start"],
    ["window-open", "end"],
    ["browsing", "start"],
    ["browsing", "end"],
    ["previews", "start"],
    ["previews", "end"],
    ["window-closed", "skipped"],
    ["run", "end"],
  ];
  let previous = -1;
  for (const [name, phase] of expected) {
    const positions = markers.flatMap((marker, index) =>
      marker.name === name && marker.phase === phase ? [index] : [],
    );
    if (positions.length !== 1) {
      throw new Error(
        `expected exactly one ${name} ${phase} bench marker, found ${positions.length}`,
      );
    }
    const [position] = positions;
    if (position <= previous) {
      throw new Error(`bench marker ${name} ${phase} is out of scenario order`);
    }
    previous = position;
  }
}

function readingsBetween(samples, start, end) {
  return samples
    .filter(
      (sample) =>
        sample.atMs >= start.measuredAtMs &&
        sample.atMs <= end.measuredAtMs &&
        !sample.missingRoot &&
        sample.processCount > 0,
    )
    .sort((left, right) => left.atMs - right.atMs);
}

function median(values) {
  const sorted = [...values].sort((left, right) => left - right);
  if (sorted.length === 0) return null;
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
}

const tenths = (value) => Math.round(value * 10) / 10;

function buildScenarios(markers, samples, clockTicks) {
  validateMarkerSequence(markers);
  const scenarios = {};
  const missing = [];
  for (const name of SCENARIOS) {
    try {
      const start = markerFor(markers, name, "start");
      const end = markerFor(markers, name, "end");
      if (end.measuredAtMs <= start.measuredAtMs) {
        throw new Error(`${name} end precedes its start`);
      }
      const startSample = samples[start.sampleIndex];
      const endSample = samples[end.sampleIndex];
      if (!startSample?.processCount || !endSample?.processCount) {
        throw new Error(
          `${name} boundary has an empty process tree; the shell exited before the sampler observed it`,
        );
      }
      const readings = readingsBetween(samples, start, end);
      const memoryValues = readings.map((sample) => sample.totalRssMB);
      const memoryMB =
        name === "window-open"
          ? median(memoryValues.slice(-3))
          : Math.max(...memoryValues);
      if (memoryMB === null || !Number.isFinite(memoryMB)) {
        throw new Error(`${name} has no valid memory readings`);
      }
      const scenario = {};
      if (end.detail !== null) Object.assign(scenario, end.detail);
      scenario.memoryMB = tenths(memoryMB);
      scenario.cpuPercent = treeCpuPercent(
        startSample,
        endSample,
        end.measuredAtMs - start.measuredAtMs,
        clockTicks,
      );
      scenarios[name] = scenario;
    } catch (error) {
      missing.push(`${name}: ${error.message}`);
    }
  }
  if (missing.length > 0) {
    throw new Error(
      `incomplete shell scenario boundaries — ${missing.join("; ")}`,
    );
  }
  return scenarios;
}

function summarizeBootReport(report) {
  const operations = Array.isArray(report.operations) ? report.operations : [];
  const adapterReports = Array.isArray(report.adapterReports)
    ? report.adapterReports
    : [];
  const failedOperations = operations.filter(
    (operation) => operation.ok === false,
  );
  const media = operations.filter((operation) => operation.kind === "media");
  const failedMedia = media.filter((operation) => operation.ok === false);
  const rendererFailures = adapterReports.filter((entry) =>
    [
      "window-error",
      "unhandled-rejection",
      "boot-report-error",
      "method-error",
    ].includes(entry.kind),
  );
  return {
    cardCount: report.dom?.cardCount ?? null,
    detailsCount: report.dom?.detailsCount ?? null,
    bootState: report.dom?.bootState ?? null,
    operations: operations.length,
    failedOperations: failedOperations.length,
    failedOperationNames: [
      ...new Set(failedOperations.map((operation) => operation.name)),
    ].slice(0, 10),
    mediaRequests: media.length,
    failedMediaRequests: failedMedia.length,
    rendererFailures: rendererFailures.length,
    rendererFailureKinds: [
      ...new Set(rendererFailures.map((entry) => entry.kind)),
    ],
  };
}

function validityWarnings(
  summary,
  profilePreExisted,
  profileMode,
  browsingDetail = {},
  windowMs,
  expectedTrusted = false,
) {
  const warnings = [];
  if (
    browsingDetail.windowWidth !== WINDOW_WIDTH ||
    browsingDetail.windowHeight !== WINDOW_HEIGHT
  ) {
    warnings.push(
      `browsing renderer window was ${browsingDetail.windowWidth ?? "unknown"}x${browsingDetail.windowHeight ?? "unknown"}, not the required ${WINDOW_WIDTH}x${WINDOW_HEIGHT}; the window manager or display probably constrained the measurement`,
    );
  }
  warnings.push(
    ...browsingInputWarnings(browsingDetail, {
      windowMs,
      expectedTrusted,
    }),
  );
  if (summary.failedOperations > 0) {
    warnings.push(
      `${summary.failedOperations} recorded query/method operations failed: ${summary.failedOperationNames.join(", ")}`,
    );
  }
  if (summary.failedMediaRequests > 0) {
    warnings.push(
      `${summary.failedMediaRequests} pond:// media requests failed`,
    );
  }
  if (summary.rendererFailures > 0) {
    warnings.push(
      `${summary.rendererFailures} renderer/adapter failures were recorded: ${summary.rendererFailureKinds.join(", ")}`,
    );
  }
  if (profileMode === "warm" && !profilePreExisted) {
    warnings.push(
      "warm profile mode was selected, but the profile directory did not already contain WebKit state; this first measurement is effectively cold",
    );
  }
  return warnings;
}

function prepareProfileDir(size, runDir, artifactRoot) {
  const explicit = options.profileDir ? path.resolve(options.profileDir) : null;
  const profileDir =
    explicit ??
    (options.profileMode === "warm"
      ? path.join(artifactRoot, "profiles", `${size}-warm`)
      : path.join(runDir, "webkit-profile-fresh"));
  const existed = existsSync(profileDir);
  const nonEmpty = existed && readdirSync(profileDir).length > 0;
  if (options.profileMode === "fresh" && nonEmpty) {
    throw new Error(
      `fresh profile mode refuses non-empty --profile-dir ${profileDir}; choose an empty/new directory or --profile-mode=warm`,
    );
  }
  return { profileDir, preExisting: nonEmpty };
}

async function measureOne({
  size,
  sandbox,
  runDir,
  artifactRoot,
  binary,
  rendererRoot,
  metadata,
  clockTicks,
  pageSize,
  prepareLogPath,
}) {
  const artifacts = locateLibraryArtifacts(sandbox);
  const profile = prepareProfileDir(size, runDir, artifactRoot);
  const eventsPath = path.join(runDir, "bench-events.jsonl");
  const reportPath = path.join(runDir, "boot-report.json");
  const shellLogPath = path.join(runDir, "cove-shell.log");
  const processSamplesPath = path.join(runDir, "process-samples.json");
  const launchPath = path.join(runDir, "launch.json");
  const args = [
    "--library-root",
    artifacts.libraryRoot,
    "--index-db",
    artifacts.indexDb,
    ...(artifacts.globalDb ? ["--global-db", artifacts.globalDb] : []),
    "--renderer-root",
    rendererRoot,
    "--profile-dir",
    profile.profileDir,
    "--report-path",
    reportPath,
    "--bench",
    "--bench-events-path",
    eventsPath,
    "--bench-settle-ms",
    String(options.settleMs),
    "--bench-window-ms",
    String(options.windowMs),
    "--bench-previews",
    String(options.previews),
    "--bench-input",
    options.input,
  ];
  if (options.offscreen) args.push("--offscreen");
  writeFileSync(
    launchPath,
    `${JSON.stringify(
      {
        schemaVersion: 1,
        binary,
        args,
        artifacts,
        profile: {
          mode: options.profileMode,
          dir: profile.profileDir,
          preExisting: profile.preExisting,
        },
        timing: {
          settleMs: options.settleMs,
          windowMs: options.windowMs,
          previews: options.previews,
          sampleMs: options.sampleMs,
        },
      },
      null,
      2,
    )}\n`,
  );
  const outcome = await measureShellProcess({
    binary,
    args,
    eventsPath,
    reportPath,
    shellLogPath,
    processSamplesPath,
    timeoutMs: options.timeoutMs,
    sampleMs: options.sampleMs,
    clockTicks,
    pageSize,
    xtestInput: options.input === "xtest",
    windowMs: options.windowMs,
  });
  const scenarios = buildScenarios(
    outcome.markers,
    outcome.samples,
    clockTicks,
  );
  if (outcome.xtest) {
    scenarios.browsing.xtest = outcome.xtest;
  }
  const reportSummary = summarizeBootReport(outcome.report);
  const browsingEnd = outcome.markers.find(
    (marker) => marker.name === "browsing" && marker.phase === "end",
  );
  let browsingDetail = browsingEnd?.detail;
  if (browsingDetail && outcome.xtest) {
    browsingDetail = { ...browsingDetail, xtest: outcome.xtest };
  }
  const warnings = validityWarnings(
    reportSummary,
    profile.preExisting,
    options.profileMode,
    browsingDetail,
    options.windowMs,
    options.input === "xtest",
  );
  const firstCardMarker = outcome.markers.find(
    (marker) => marker.name === "first-card" && marker.phase === "observed",
  );
  const firstCardDetail = firstCardMarker?.detail ?? null;
  const firstCard = firstCardDetail
    ? {
        ...firstCardDetail,
        shellMonotonicMs: firstCardMarker.monotonicMs,
        wallClockMs: firstCardMarker.wallClockMs,
      }
    : null;
  if (!firstCard) {
    warnings.push("first-card observation telemetry is missing");
  }
  for (const warning of warnings)
    console.error(`bench:shell: warning: ${warning}`);
  const run = {
    saves: size,
    platform: process.platform,
    arch: process.arch,
    memory: "working set",
    firstCard,
    scenarios,
    shell: metadata,
    measurement: {
      schemaVersion: 1,
      binary: {
        path: binary,
        cargoProfile: binaryCargoProfile(binary),
      },
      processTree: {
        source: "linux /proc recursive descendants",
        memory: "sum of per-process RSS pages (working set)",
        cpu: "sum of utime+stime jiffies deltas divided by elapsed wall time",
        intervalMs: options.sampleMs,
        clockTicks,
        pageSize,
        boundaryLatency:
          "events are written by cove-shell before transitions and observed by a 25 ms file poll",
        exitedProcesses:
          "CPU time of processes that exit before a boundary snapshot is omitted, as in the Electron app-metrics baseline",
      },
      input: {
        trusted: options.input === "xtest",
        mode: options.input,
        browsing:
          options.input === "xtest"
            ? "OS-level XTest pointer wheel input observed as trusted by the renderer"
            : "shared untrusted DOM wheel events plus programmatic scrollTop movement",
        previews: "shared untrusted DOM mouse/keyboard events",
        implementation:
          options.input === "xtest"
            ? "xdotool XTest OS input synchronized to the browsing bench marker; shared renderer script supplies telemetry"
            : "apps/desktop/scripts/bench-input.js embedded before the Cove adapter",
        disclosure:
          options.input === "xtest"
            ? "XTest input is Linux/X11-specific and uses real windowing-system wheel events; it is the closest available Linux OS-input control, not a macOS or Windows result."
            : "WebKitGTK does not expose Electron sendInputEvent here. Scenario input is renderer-injected and must be disclosed when comparing CPU or memory with the trusted-input Electron baseline.",
      },
      windowClosed: {
        status: "skipped",
        reason:
          "cove-shell has no tray/resident mode or hide-instead-of-exit design; closing the last window exits the process, so closed-window parity is unsupported in this harness",
      },
      window: {
        width: 1440,
        height: 1000,
        offscreen: options.offscreen,
        visibility: options.offscreen
          ? "the window is visible to the windowing system but parked far offscreen; WebKitGTK occlusion/timer behavior is not guaranteed to match Chromium's explicitly unthrottled Electron baseline"
          : "the window is visible on the X display for OS-level input; Chromium and WebKitGTK compositor behavior still may differ from a user-visible composited desktop",
      },
      rendererAdaptations: {
        requestIdleCallback: outcome.report.ipcTrace?.idleCallbackPolyfilled
          ? "polyfilled by the injected adapter because WebKitGTK did not expose it"
          : "native or already present",
        ipcTrace: outcome.report.ipcTrace ?? null,
        shellHint: "fixed light theme hint",
      },
      profile: {
        mode: options.profileMode,
        dir: profile.profileDir,
        preExisting: profile.preExisting,
      },
      timing: {
        settleMs: options.settleMs,
        windowMs: options.windowMs,
        previews: options.previews,
      },
      boundaries: outcome.markers,
    },
    reportSummary,
    validityWarnings: warnings,
    evidence: {
      sandbox,
      runDir,
      launchPath,
      eventsPath,
      bootReportPath: reportPath,
      processSamplesPath,
      shellLogPath,
      prepareLogPath: prepareLogPath ?? null,
    },
  };
  const runPath = path.join(runDir, "run.json");
  run.evidence.runPath = runPath;
  writeFileSync(runPath, `${JSON.stringify(run, null, 2)}\n`);
  return run;
}

function artifactRoot() {
  if (options.artifactDir) {
    const root = path.resolve(options.artifactDir);
    mkdirSync(root, { recursive: true });
    return root;
  }
  return mkdtempSync(path.join(tmpdir(), "cove-shell-benchmark-"));
}

async function main() {
  const binary = resolveShellBinary();
  const rendererRoot = resolveRendererRoot();
  const metadata = shellMetadata(rendererRoot);
  const { clockTicks, pageSize } = linuxConstants();
  const root = artifactRoot();
  const invocation = `${Date.now()}-${process.pid}`;
  console.error(`bench:shell: preserving evidence under ${root}`);
  console.error(`bench:shell: using ${binary}`);
  const runs = [];
  for (const size of options.sizes) {
    const runDir = path.join(root, `${size}-saves-${invocation}`);
    mkdirSync(runDir, { recursive: true });
    let sandbox = options.sandbox ? path.resolve(options.sandbox) : null;
    let prepareLogPath = null;
    if (!sandbox) {
      sandbox = mkdtempSync(path.join(root, `sandbox-${size}-`));
      console.error(
        `bench:shell: building ${size.toLocaleString("en-US")} Saves in ${sandbox}`,
      );
      ({ prepareLogPath } = await prepareSandbox(size, sandbox, runDir));
    }
    console.error(
      `bench:shell: measuring ${size.toLocaleString("en-US")} Saves with a ${options.profileMode} WebKit profile`,
    );
    runs.push(
      await measureOne({
        size,
        sandbox,
        runDir,
        artifactRoot: root,
        binary,
        rendererRoot,
        metadata,
        clockTicks,
        pageSize,
        prepareLogPath,
      }),
    );
  }
  const [first] = runs;
  console.log(
    `Cove Shell ${first.shell.version ?? "unknown"} · ${first.platform} ${first.arch} · Tauri ${first.shell.tauri ?? "unknown"} · WebKitGTK ${first.shell.webkitGTK ?? "unknown"} · memory is ${first.memory}, CPU is a share of one core`,
  );
  console.log("");
  console.log(formatTable(runs));
  if (options.json) {
    const output = path.resolve(options.json);
    mkdirSync(path.dirname(output), { recursive: true });
    writeFileSync(output, `${JSON.stringify(runs, null, 2)}\n`);
    console.error(`bench:shell: aggregate JSON written to ${output}`);
  }
}

// oxlint-disable-next-line typescript/use-unknown-in-catch-callback-variable -- plain JavaScript cannot annotate the rejection as unknown.
main().catch((error) => {
  console.error(error?.stack ?? error);
  process.exit(1);
});
