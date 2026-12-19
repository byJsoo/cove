/**
 * Benchmarks memory and CPU on generated Libraries of 100, 5,000 and 50,000 Saves and prints one table.
 * Each size gets its own sandbox: one Electron run builds the Library, a fresh one measures it.
 * `--sizes=100,5000` picks other sizes; `--measure-runs=3` repeats measurement after one prepare; `--json=<file>` keeps the raw numbers.
 * `--input=trusted|untrusted|xtest` chooses trusted host input, the shared renderer-input control, or Linux XTest OS input.
 */
import { spawn } from "node:child_process";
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
const {
  browsePatternMetadata,
  parseBenchmarkInput,
  parseBrowsePattern,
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
try {
  inputMode = parseBenchmarkInput(process.argv.slice(2), process.env);
  browsePattern = parseBrowsePattern(process.argv.slice(2), process.env);
} catch (error) {
  console.error(`bench:libraries: ${error?.message ?? error}`);
  process.exit(2);
}
const browse = browsePatternMetadata(browsePattern);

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

function run(phase, saves, sandbox, output) {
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

const runs = [];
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

const [first] = runs;
console.log(
  `Pond ${require("../package.json").version} · ${first.platform} ${first.arch} · Electron ${first.electron} · input is ${first.input.mode} · browse is ${browse.pattern} · memory is ${first.memory}, CPU is a share of one core`,
);
console.log("");
console.log(formatTable(runs));
if (json) writeFileSync(json, `${JSON.stringify(runs, null, 2)}\n`);
