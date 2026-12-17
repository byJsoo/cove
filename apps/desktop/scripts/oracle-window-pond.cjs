/* oxlint-disable anti-slop/no-runtime-typeof -- The capture rewrites arbitrary sandbox JSON values before booting Electron. */
/**
 * Captures the upstream Electron window.pond read oracle for a deterministic scenario matrix.
 * A preserved sandbox is copied before use; the copy, never the preserved fixture, is booted.
 */
const { app } = require("electron");
const {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} = require("node:fs");
const { tmpdir } = require("node:os");
const nodePath = require("node:path");
const { setTimeout: sleep } = require("node:timers/promises");
const {
  createSandbox,
  driver,
  keepOffscreen,
  keepPainting,
  openLibrary,
  seedLibrary,
} = require("./harness/driver.cjs");
const {
  ARTIFACT_SCHEMA,
  ORACLE_TAG,
  containsOracleRef,
  createOracleDecoder,
  createOracleEncoder,
  decodeOracleValue,
  encodeOracleValue,
  loadScenarioMatrix,
  resolveOracleRefs,
  serializeError,
} = require("./oracle/format.cjs");

const WINDOW_SIZE = { width: 1440, height: 1000 };
const args = process.argv.slice(2);
const argValue = (name) =>
  args.find((arg) => arg.startsWith(`--${name}=`))?.slice(name.length + 3);
const output = argValue("output");
const sandboxSource = argValue("sandbox");
const sandboxCopy = argValue("sandbox-copy");
const matrixPath = argValue("matrix");
const settleTimeoutMs = Number(
  argValue("settle-timeout-ms") ??
    process.env.POND_ORACLE_SETTLE_TIMEOUT_MS ??
    20_000,
);
const settlePollMs = Number(
  argValue("settle-poll-ms") ?? process.env.POND_ORACLE_SETTLE_POLL_MS ?? 750,
);
const keepCopiedSandbox =
  args.includes("--keep-sandbox") || process.env.POND_KEEP_SANDBOX === "1";

keepPainting();
app.on("browser-window-created", (_, win) => keepOffscreen(win));

let step = "launch";
const onStep = (name) => {
  step = name;
};
const deadline = setTimeout(
  () => fail(new Error("timed out")),
  Number(process.env.POND_ORACLE_TIMEOUT_MS ?? 240_000),
);

function fail(error) {
  clearTimeout(deadline);
  console.error(`WINDOW_POND_ORACLE_FAILED at ${step}`);
  console.error(error?.stack ?? error);
  app.exit(1);
}

function rewriteStrings(value, from, to) {
  if (typeof value === "string") {
    return value.startsWith(from) ? to + value.slice(from.length) : value;
  }
  if (Array.isArray(value)) {
    return value.map((item) => rewriteStrings(item, from, to));
  }
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        key,
        rewriteStrings(item, from, to),
      ]),
    );
  }
  return value;
}

function rewriteJsonPaths(file, from, to) {
  if (!existsSync(file)) return;
  const parsed = JSON.parse(readFileSync(file, "utf8"));
  writeFileSync(
    file,
    `${JSON.stringify(rewriteStrings(parsed, from, to), null, 2)}\n`,
  );
}

function findLibraryRoot(sandbox) {
  const pondDirectory = nodePath.join(sandbox, "home", "Pond");
  if (!existsSync(pondDirectory)) return null;
  const name = readdirSync(pondDirectory).find((entry) =>
    entry.endsWith(".pond"),
  );
  return name ? nodePath.join(pondDirectory, name) : null;
}

function removeSQLiteShmFiles(root) {
  if (!existsSync(root)) return;
  for (const entry of readdirSync(root, { withFileTypes: true })) {
    const path = nodePath.join(root, entry.name);
    if (entry.isDirectory()) removeSQLiteShmFiles(path);
    else if (entry.isFile() && entry.name.endsWith(".db-shm")) rmSync(path);
  }
}

function copyPreservedSandbox(source) {
  if (!existsSync(source)) {
    throw new Error(`Preserved sandbox does not exist: ${source}`);
  }
  let parent = null;
  let copy;
  if (sandboxCopy) {
    copy = nodePath.resolve(sandboxCopy);
    if (existsSync(copy)) {
      throw new Error(`Oracle working copy already exists: ${copy}`);
    }
    mkdirSync(nodePath.dirname(copy), { recursive: true });
  } else {
    parent = mkdtempSync(nodePath.join(tmpdir(), "pond-oracle-copy-"));
    copy = nodePath.join(parent, "sandbox");
  }
  cpSync(source, copy, { recursive: true });
  removeSQLiteShmFiles(copy);
  /** Browser storage is ephemeral run state; the oracle fixture is the Library plus app data. */
  rmSync(nodePath.join(copy, "chromium"), { recursive: true, force: true });
  rewriteJsonPaths(
    nodePath.join(copy, "app-data", "library-location.json"),
    source,
    copy,
  );
  rewriteJsonPaths(
    nodePath.join(copy, "app-data", "recent-libraries.json"),
    source,
    copy,
  );
  if (sandboxCopy) {
    console.log(`POND_ORACLE_WORKING_COPY ${copy}`);
  } else if (!keepCopiedSandbox) {
    process.once("exit", () => {
      try {
        rmSync(parent, { recursive: true, force: true });
      } catch {
        /** Chromium can keep files locked until process exit; leave the temp dir to the OS. */
      }
    });
  } else {
    console.log(`POND_ORACLE_SANDBOX_KEPT ${copy}`);
  }
  return copy;
}

function prepareSandbox() {
  if (sandboxCopy && !sandboxSource) {
    throw new Error("--sandbox-copy requires --sandbox");
  }
  if (sandboxSource) {
    const copy = copyPreservedSandbox(sandboxSource);
    process.env.POND_SANDBOX = copy;
    return {
      sandbox: copy,
      mode: sandboxCopy ? "working-copy-preserved" : "copied-preserved",
      seeded: false,
      reusable: Boolean(sandboxCopy),
    };
  }
  return {
    sandbox: createSandbox("pond-oracle-"),
    mode: "fresh",
    seeded: true,
    reusable: false,
  };
}

function readLibraryId(sandbox) {
  const root = findLibraryRoot(sandbox);
  if (!root) return null;
  try {
    const metadata = JSON.parse(
      readFileSync(nodePath.join(root, "metadata.json"), "utf8"),
    );
    return typeof metadata.id === "string" ? metadata.id : null;
  } catch {
    return null;
  }
}

async function installOracleEncoder(ctx) {
  await ctx.eval(
    `window.__pondOracleEncode = (${createOracleEncoder.toString()})(${JSON.stringify(ORACLE_TAG)});
     window.__pondOracleDecode = (${createOracleDecoder.toString()})(${JSON.stringify(ORACLE_TAG)});
     window.__pondOracleSerializeError = ${serializeError.toString()};
     true`,
  );
}

function scenarioRepeat(scenario) {
  return Number.isInteger(scenario.repeat) && scenario.repeat > 0
    ? Math.min(scenario.repeat, 1000)
    : 1;
}

function queryExpression(operation, inputPresent, input, repeat) {
  const queryArgs = [JSON.stringify(operation)];
  if (inputPresent) {
    queryArgs.push(
      `window.__pondOracleDecode(${JSON.stringify(encodeOracleValue(input))})`,
    );
  }
  return `(async () => {
    const started = performance.now();
    try {
      let output;
      for (let index = 0; index < ${repeat}; index += 1) {
        output = await window.pond.query(${queryArgs.join(", ")});
      }
      return {
        outcome: "success",
        output: window.__pondOracleEncode(output),
        ms: (performance.now() - started) / ${repeat},
      };
    } catch (error) {
      return { outcome: "error", error: window.__pondOracleSerializeError(error) };
    }
  })()`;
}

function scenarioRecord(scenario, inputPresent, inputTemplate) {
  return {
    id: scenario.id,
    operation: scenario.operation,
    inputTemplatePresent: inputPresent,
    inputTemplate: inputTemplate ?? null,
    inputTemplateUsesImplementationValues: inputPresent
      ? containsOracleRef(inputTemplate)
      : false,
    input: {
      presence: inputPresent ? "present" : "absent",
      value: null,
    },
    invoked: false,
    outcome: "not_run",
  };
}

function readSurfaceProbeExpression() {
  const probes = [
    ["saves.listPage", { limit: 500 }],
    ["saves.queryIds", {}],
    ["saves.sidebarCounts", {}],
    ["queue.summary", {}],
  ];
  return `(async () => {
    const probe = {};
    for (const [operation, input] of ${JSON.stringify(probes)}) {
      try {
        probe[operation] = window.__pondOracleEncode(
          await window.pond.query(operation, input),
        );
      } catch (error) {
        probe[operation] = {
          error: window.__pondOracleSerializeError(error),
        };
      }
    }
    return JSON.stringify(probe);
  })()`;
}

async function waitForStableReadSurface(ctx) {
  if (
    !Number.isFinite(settleTimeoutMs) ||
    settleTimeoutMs < 0 ||
    !Number.isFinite(settlePollMs) ||
    settlePollMs <= 0
  ) {
    throw new Error(
      "oracle settle timeout must be non-negative and the poll interval positive",
    );
  }
  const started = Date.now();
  let previous = null;
  let consecutiveMatches = 0;
  let probes = 0;
  while (Date.now() - started <= settleTimeoutMs) {
    const signature = await ctx.eval(readSurfaceProbeExpression());
    probes += 1;
    if (signature === previous) {
      consecutiveMatches += 1;
      if (consecutiveMatches >= 2) {
        return {
          settled: true,
          probes,
          elapsedMs: Date.now() - started,
          pollMs: settlePollMs,
          timeoutMs: settleTimeoutMs,
        };
      }
    } else {
      consecutiveMatches = 0;
    }
    previous = signature;
    await sleep(settlePollMs);
  }
  return {
    settled: false,
    probes,
    elapsedMs: Date.now() - started,
    pollMs: settlePollMs,
    timeoutMs: settleTimeoutMs,
  };
}

async function runScenarioMatrix(ctx, matrix) {
  const outputs = new Map();
  const records = [];
  for (const scenario of matrix.scenarios) {
    const inputPresent = scenario.input !== undefined;
    const inputTemplate = inputPresent ? scenario.input : undefined;
    const record = scenarioRecord(scenario, inputPresent, inputTemplate);
    records.push(record);
    if (!inputPresent) {
      record.input.value = null;
    }
    const resolved = inputPresent
      ? resolveOracleRefs(inputTemplate, outputs)
      : { ok: true, value: undefined };
    if (!resolved.ok) {
      record.outcome = "resolution_error";
      record.error = {
        name: "OracleResolutionError",
        message: resolved.reason,
      };
      continue;
    }
    if (inputPresent) record.input.value = encodeOracleValue(resolved.value);
    record.invoked = true;
    const repeat = scenarioRepeat(scenario);
    if (repeat !== 1) record.repeat = repeat;
    const started = performance.now();
    const response = await ctx.eval(
      queryExpression(scenario.operation, inputPresent, resolved.value, repeat),
    );
    const measuredMs =
      typeof response.ms === "number" && Number.isFinite(response.ms)
        ? response.ms
        : performance.now() - started;
    record.ms = Math.round(measuredMs * 100) / 100;
    record.outcome = response.outcome;
    if (response.outcome === "success") {
      record.output = response.output;
      outputs.set(scenario.id, { output: decodeOracleValue(response.output) });
    } else {
      record.error = response.error;
    }
  }
  return records;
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

async function main() {
  const matrix = loadScenarioMatrix(matrixPath);
  const fixture = prepareSandbox();
  const win = await openLibrary(fixture.sandbox, {
    size: WINDOW_SIZE,
    onStep,
  });
  const ctx = driver(win, { sandbox: fixture.sandbox, onStep });

  if (fixture.seeded) {
    onStep("seed library");
    await seedLibrary(ctx);
  }
  if (fixture.seeded) {
    onStep("wait for complete saves");
    await until(
      async () => {
        const rows = await ctx.query("saves.listPage", { limit: 20 });
        return rows.rows.length >= 6 &&
          rows.rows.every((save) => save?.status === "complete")
          ? rows
          : null;
      },
      120_000,
      "synthetic fixture completion",
    );
  } else {
    onStep("wait for preserved fixture visibility");
    await until(
      async () => {
        const rows = await ctx.query("saves.listPage", { limit: 20 });
        return rows.rows.length > 0 ? rows : null;
      },
      30_000,
      "preserved fixture visibility",
    );
  }

  onStep("install oracle encoder");
  await installOracleEncoder(ctx);
  onStep("wait for read surface to settle");
  const stabilization = await waitForStableReadSurface(ctx);
  console.log(
    `WINDOW_POND_ORACLE_SURFACE settled=${stabilization.settled} probes=${stabilization.probes} elapsedMs=${stabilization.elapsedMs}`,
  );
  onStep("run oracle scenario matrix");
  const scenarios = await runScenarioMatrix(ctx, matrix);
  const errors = scenarios.filter((scenario) => scenario.outcome === "error");
  const resolutionErrors = scenarios.filter(
    (scenario) => scenario.outcome === "resolution_error",
  );

  const artifact = {
    schemaVersion: ARTIFACT_SCHEMA,
    implementation: "upstream-electron",
    capturedAt: new Date().toISOString(),
    capturedAtUnixMs: Date.now(),
    platform: process.platform,
    arch: process.arch,
    electron: process.versions.electron,
    libraryId: readLibraryId(fixture.sandbox),
    fixture: {
      mode: fixture.mode,
      reusable: fixture.reusable,
      chromiumProfile:
        fixture.mode === "fresh" ? "created" : "removed-from-copy",
    },
    stabilization,
    matrix: {
      name: matrix.name,
      schemaVersion: matrix.schemaVersion,
      scenarioCount: matrix.scenarios.length,
    },
    summary: {
      scenarios: scenarios.length,
      successful: scenarios.filter((scenario) => scenario.outcome === "success")
        .length,
      errors: errors.length,
      resolutionErrors: resolutionErrors.length,
    },
    scenarios,
  };
  const json = `${JSON.stringify(artifact, null, 2)}\n`;
  if (output) {
    mkdirSync(nodePath.dirname(output), { recursive: true });
    writeFileSync(output, json);
  }
  console.log(
    `WINDOW_POND_ORACLE ${scenarios.length} scenarios (${artifact.summary.successful} success, ${errors.length} errors, ${resolutionErrors.length} resolution errors)`,
  );
  if (!output) console.log(json);
  clearTimeout(deadline);
  app.exit(0);
}

import("../out/main/index.js").catch(fail);
main().catch(fail);
