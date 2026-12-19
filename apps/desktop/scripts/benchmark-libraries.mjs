/**
 * Benchmarks memory and CPU on generated Libraries of 100, 5,000 and 50,000 Saves and prints one table.
 * Each size gets its own sandbox: one Electron run builds the Library, a fresh one measures it.
 * `--sizes=100,5000` picks other sizes; `--measure-runs=3` repeats measurement after one prepare; `--json=<file>` keeps the raw numbers.
 * `--input=trusted|untrusted|xtest|agent-screen` chooses trusted host input, the shared renderer-input control, Linux XTest OS input, or isolated Agent Screen input.
 */
import { spawn, spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";

const require = createRequire(import.meta.url);
const { formatTable } = require("./benchmark/report.cjs");
const { AgentScreenControl } = require("./agent-screen-control.cjs");
const {
  browsePatternMetadata,
  interactionMetadata,
  parseBenchmarkInput,
  parseBrowsePattern,
  parseInteractive,
} = require("./benchmark-input.cjs");
const electron = require("electron");

const here = import.meta.dirname;
const option = (name) =>
  process.argv
    .find((arg) => arg.startsWith(`--${name}=`))
    ?.slice(name.length + 3);
const sizes = (option("sizes") ?? "100,5000,50000").split(",").map(Number);
const measureRuns = Number(option("measure-runs") ?? "1");
const json = option("json");
let inputMode;
let browsePattern;
let interactiveMode;
try {
  inputMode = parseBenchmarkInput(process.argv.slice(2), process.env);
  browsePattern = parseBrowsePattern(process.argv.slice(2), process.env);
  interactiveMode = parseInteractive(process.argv.slice(2), process.env);
} catch (error) {
  console.error(`bench:libraries: ${error?.message ?? error}`);
  process.exit(2);
}
const browse = browsePatternMetadata(browsePattern);
const interaction = interactionMetadata(interactiveMode);

if (interactiveMode && !["trusted", "xtest"].includes(inputMode)) {
  console.error(
    "bench:libraries: --interactive currently supports --input=trusted or --input=xtest only.",
  );
  process.exit(2);
}
if (interactiveMode && browsePattern !== "realistic") {
  console.error(
    "bench:libraries: --interactive requires --browse-pattern=realistic.",
  );
  process.exit(2);
}

if (!existsSync(path.join(here, "../out/main/index.js"))) {
  console.error(
    "bench:libraries: out/main/index.js is missing. Run `pnpm --filter @pond/desktop build` first.",
  );
  process.exit(1);
}
if (sizes.some((size) => !Number.isInteger(size) || size < 1)) {
  console.error(
    `bench:libraries: --sizes takes whole numbers, got ${option("sizes")}`,
  );
  process.exit(1);
}
if (!Number.isInteger(measureRuns) || measureRuns < 1) {
  console.error(
    `bench:libraries: --measure-runs takes a positive whole number, got ${option("measure-runs")}`,
  );
  process.exit(1);
}

function benchmarkEnvironment(phase, saves, sandbox, output, status, display) {
  const inherited = Object.fromEntries(
    Object.entries(process.env).filter(
      ([name, value]) =>
        value !== undefined &&
        (name.startsWith("POND_BENCH_") || name === "POND_KEEP_SANDBOX"),
    ),
  );
  return {
    ...inherited,
    POND_SANDBOX: sandbox,
    POND_BENCH_PHASE: phase,
    POND_BENCH_SAVES: String(saves),
    POND_BENCH_OUTPUT: output,
    POND_BENCH_INPUT: inputMode,
    POND_BENCH_BROWSE_PATTERN: browsePattern,
    POND_BENCH_INTERACTIVE: interactiveMode ? "1" : "0",
    POND_BENCH_STATUS: status,
    POND_BENCH_AGENT_DISPLAY_ID: String(display.displayId),
    POND_BENCH_AGENT_SCALE: String(display.scale),
    POND_BENCH_AGENT_SESSION_KEY: agentScreen?.sessionKey ?? "",
    POND_BENCH_ONSCREEN: "1",
  };
}

function processActive(pid) {
  const result = spawnSync("ps", ["-o", "stat=", "-p", String(pid)], {
    encoding: "utf8",
  });
  if (result.status !== 0) return false;
  const state = result.stdout.trim();
  return state.length > 0 && !state.startsWith("Z");
}

async function wait(ms) {
  await new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

const agentInputChildren = new Set();

function launchRequestedAgentInput(sandbox, state) {
  if (process.env.POND_BENCH_AGENT_INPUT_BACKEND !== "direct") return;
  const requestPath = path.join(sandbox, "agent-screen-input-request.json");
  if (!existsSync(requestPath)) return;
  let request;
  try {
    request = JSON.parse(readFileSync(requestPath, "utf8"));
  } catch {
    return;
  }
  if (!request.token || request.token === state.token) return;
  state.token = request.token;
  rmSync(requestPath, { force: true });
  const child = spawn(request.helperPath, [], {
    env: {
      ...process.env,
      POND_BENCH_AGENT_INPUT_OUTPUT: String(request.outputPath),
      POND_BENCH_AGENT_PID: String(request.pid),
      POND_BENCH_AGENT_WINDOW_ID: String(request.windowId),
      POND_BENCH_AGENT_WINDOW_X: String(request.windowX ?? 0),
      POND_BENCH_AGENT_WINDOW_Y: String(request.windowY ?? 0),
      POND_BENCH_AGENT_WINDOW_WIDTH: String(request.windowWidth ?? 0),
      POND_BENCH_AGENT_WINDOW_HEIGHT: String(request.windowHeight ?? 0),
      POND_BENCH_AGENT_INPUT_X: String(request.inputX),
      POND_BENCH_AGENT_INPUT_Y: String(request.inputY),
      POND_BENCH_AGENT_SCALE: String(request.scale ?? 1),
      POND_BENCH_WINDOW_MS: String(request.windowMs),
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  agentInputChildren.add(child);
  let stderr = "";
  let reported = false;
  const reportError = (message) => {
    if (reported || existsSync(request.outputPath)) return;
    reported = true;
    writeFileSync(request.errorPath, `${message}\n`);
  };
  child.stderr?.on("data", (chunk) => {
    stderr = `${stderr}${chunk}`.slice(-8000);
  });
  child.once("error", (error) => {
    reportError(`could not launch direct input: ${error?.message ?? error}`);
  });
  child.once("close", (code, signal) => {
    agentInputChildren.delete(child);
    if (code !== 0) {
      reportError(
        `direct input exited with ${code ?? signal}${stderr ? `: ${stderr}` : ""}`,
      );
    }
  });
}

async function runAgentScreen(phase, saves, sandbox, output) {
  const status = path.join(
    sandbox,
    `${phase}-${Date.now()}-${randomUUID()}.status.json`,
  );
  const environment = benchmarkEnvironment(
    phase,
    saves,
    sandbox,
    output,
    status,
    agentScreen.display,
  );
  const script = path.join(here, "benchmark-library.cjs");
  const launch = await agentScreen.control.call(
    "launchApp",
    {
      displayId: agentScreen.display.displayId,
      app: agentScreen.electronBundle,
      arguments: [script],
      environment,
    },
    60_000,
  );
  const requestedWidth = Number(process.env.POND_BENCH_WINDOW_WIDTH ?? 1440);
  const requestedHeight = Number(process.env.POND_BENCH_WINDOW_HEIGHT ?? 1000);
  const pid = launch.pid;
  if (!Number.isInteger(pid)) {
    throw new Error(
      `Agent Screen launch returned no benchmark pid: ${JSON.stringify(launch)}`,
    );
  }
  const windowId = launch.window?.windowId;
  let placedWindow = null;
  if (Number.isInteger(windowId)) {
    const placed = await agentScreen.control.call(
      "placeWindow",
      {
        displayId: agentScreen.display.displayId,
        windowId,
        x: 0,
        y: 0,
        timeoutSeconds: 5,
      },
      8000,
    );
    placedWindow = placed.window ?? null;
  }
  if (Number.isInteger(windowId)) {
    writeFileSync(
      path.join(sandbox, "agent-window.json"),
      `${JSON.stringify({
        pid,
        windowId,
        x: placedWindow?.x ?? 0,
        y: placedWindow?.y ?? 0,
        width: placedWindow?.width ?? requestedWidth,
        height: placedWindow?.height ?? requestedHeight + 32,
      })}\n`,
    );
  }

  const timeoutMs =
    Number(environment.POND_BENCH_TIMEOUT_MS ?? 1_800_000) + 30_000;
  const deadline = Date.now() + timeoutMs;
  const inputState = { token: null };
  while (Date.now() < deadline) {
    launchRequestedAgentInput(sandbox, inputState);
    if (existsSync(status)) {
      const finished = JSON.parse(readFileSync(status, "utf8"));
      if (finished.state === "completed") {
        for (
          let waited = 0;
          waited < 10_000 && processActive(pid);
          waited += 100
        ) {
          await wait(100);
        }
        return;
      }
      const message = finished.error?.message ?? "unknown benchmark failure";
      const stack = finished.error?.stack ? `\n${finished.error.stack}` : "";
      throw new Error(
        `${phase} ${saves} Saves failed at ${finished.step}: ${message}${stack}`,
      );
    }
    if (!processActive(pid)) {
      await wait(500);
      if (existsSync(status)) continue;
      throw new Error(
        `${phase} ${saves} Saves exited before writing its status file`,
      );
    }
    await wait(200);
  }
  throw new Error(`${phase} ${saves} Saves timed out after ${timeoutMs} ms`);
}

function run(phase, saves, sandbox, output) {
  if (inputMode === "agent-screen") {
    return runAgentScreen(phase, saves, sandbox, output);
  }
  return new Promise((resolve, reject) => {
    const child = spawn(electron, [path.join(here, "benchmark-library.cjs")], {
      env: {
        ...process.env,
        POND_SANDBOX: sandbox,
        POND_BENCH_PHASE: phase,
        POND_BENCH_SAVES: String(saves),
        POND_BENCH_OUTPUT: output,
        POND_BENCH_INPUT: inputMode,
        POND_BENCH_BROWSE_PATTERN: browsePattern,
        POND_BENCH_INTERACTIVE: interactiveMode ? "1" : "0",
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    /** The app logs a lot; keep it for a failure and print only the table otherwise. */
    const log = [];
    child.stdout.on("data", (chunk) => log.push(chunk));
    child.stderr.on("data", (chunk) => log.push(chunk));
    child.on("error", reject);
    child.on("exit", (code) => {
      if (code === 0) return resolve();
      process.stderr.write(Buffer.concat(log).toString("utf8").slice(-20_000));
      reject(new Error(`${phase} ${saves} Saves exited with ${code}`));
    });
  });
}

async function createAgentScreenDisplay() {
  if (process.platform !== "darwin") {
    throw new Error("--input=agent-screen is only available on macOS");
  }
  const control = new AgentScreenControl(process.env.POND_BENCH_AGENT_SOCKET);
  let connected = false;
  let firstError = null;
  for (let attempt = 0; attempt < 40 && !connected; attempt += 1) {
    try {
      await control.connect(2000);
      connected = true;
    } catch (error) {
      firstError ??= error;
      if (attempt === 0) spawnSync("open", ["-a", "Agent Screen"]);
      await wait(250);
    }
  }
  if (!connected) {
    throw new Error(
      `could not connect to Agent Screen control socket: ${firstError?.message ?? firstError}`,
    );
  }
  const width = Number(process.env.POND_BENCH_WINDOW_WIDTH ?? 1440);
  const height = Number(process.env.POND_BENCH_WINDOW_HEIGHT ?? 1000);
  const sessionKey = `pond-electron-benchmark:${process.pid}:${randomUUID()}`;
  const display = await control.call("createDisplay", {
    sessionKey,
    client: "Devin",
    title: "Pond Electron grid benchmark",
    width: Math.min(2560, width + 40),
    height: Math.min(1600, height + 72),
    new: false,
  });
  if (!Number.isInteger(display.displayId)) {
    throw new Error(
      `Agent Screen did not create a display: ${JSON.stringify(display)}`,
    );
  }
  const bundle = path.resolve(path.dirname(electron), "..", "..");
  const preview = display.preview_url ?? display.previewUrl;
  if (preview) console.error(`Agent Display preview: ${preview}`);
  return { control, display, electronBundle: bundle, sessionKey };
}

const agentScreen =
  inputMode === "agent-screen" ? await createAgentScreenDisplay() : null;
const runs = [];
try {
  for (const saves of sizes) {
    const sandbox = mkdtempSync(path.join(tmpdir(), "pond-bench-"));
    const output = path.join(sandbox, "result.json");
    try {
      const started = Date.now();
      console.error(
        `bench:libraries: building ${saves.toLocaleString("en-US")} Saves`,
      );
      await run("prepare", saves, sandbox, output);
      for (let measureRun = 1; measureRun <= measureRuns; measureRun += 1) {
        console.error(
          `bench:libraries: measuring ${saves.toLocaleString("en-US")} Saves, run ${measureRun}/${measureRuns} (built in ${Math.round((Date.now() - started) / 1000)} s)`,
        );
        await run("measure", saves, sandbox, output);
        const measured = JSON.parse(readFileSync(output, "utf8"));
        measured.measureRun = measureRun;
        runs.push(measured);
      }
    } finally {
      rmSync(sandbox, { recursive: true, force: true });
    }
  }
} finally {
  for (const child of agentInputChildren) {
    if (!child.killed) child.kill("SIGTERM");
  }
  if (agentScreen) {
    try {
      await agentScreen.control.call(
        "endDisplay",
        { displayId: agentScreen.display.displayId },
        5000,
      );
    } catch (error) {
      console.error(
        `bench:libraries: could not end the Agent Display cleanly: ${error?.message ?? error}`,
      );
    }
    agentScreen.control.close();
  }
}

const [first] = runs;
console.log(
  `Pond ${require("../package.json").version} · ${first.platform} ${first.arch} · Electron ${first.electron} · input is ${first.input.mode} · browse is ${browse.pattern}${interaction.enabled ? " · interactive" : ""} · memory is ${first.memory}, CPU is a share of one core`,
);
console.log("");
console.log(formatTable(runs));
if (json) writeFileSync(json, `${JSON.stringify(runs, null, 2)}\n`);
