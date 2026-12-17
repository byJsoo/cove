/** Testable argument parsing and sandbox discovery for benchmark-shell.mjs. */
const { existsSync, readdirSync, readFileSync, statSync } = require("node:fs");
const nodePath = require("node:path");

const DEFAULT_SIZES = "100,5000";
const DEFAULT_SETTLE_MS = 20_000;
const DEFAULT_WINDOW_MS = 15_000;
const DEFAULT_PREVIEWS = 12;
const DEFAULT_TIMEOUT_MS = 180_000;
const DEFAULT_SAMPLE_MS = 1000;

function usage() {
  return `usage: node scripts/benchmark-shell.mjs [options]

Measures cove-shell's complete Linux process tree against a synthetic Pond Library
prepared by the upstream Electron benchmark harness. Sandboxes, logs, reports,
profiles, and process samples are always preserved.

Options:
  --sizes=100,5000       Library sizes to prepare and measure (default ${DEFAULT_SIZES})
  --sandbox=<dir>        Use an existing prepared sandbox; requires exactly one size
  --artifact-dir=<dir>   Preserve all evidence under this directory
  --json=<file>          Write the aggregate JSON array to this file
  --shell-binary=<file>  cove-shell binary (or COVE_SHELL_BINARY/CARGO_TARGET_DIR)
  --renderer-root=<dir>  Upstream renderer build directory
  --profile-mode=<mode>  fresh or warm WebKit profile mode (default fresh)
  --profile-dir=<dir>    Explicit WebKit profile directory; one size only
  --settle-ms=<ms>       Settle before the window-open scenario (default ${DEFAULT_SETTLE_MS})
  --window-ms=<ms>       Scenario measurement window (default ${DEFAULT_WINDOW_MS})
  --previews=<count>     Preview count target (default ${DEFAULT_PREVIEWS})
  --sample-ms=<ms>       Process-tree memory sampling interval (default ${DEFAULT_SAMPLE_MS})
  --timeout-ms=<ms>      Shell measurement timeout (default ${DEFAULT_TIMEOUT_MS})
  --input=<mode>         untrusted or xtest browsing input (default untrusted)
  --no-offscreen         Do not pass --offscreen to cove-shell
  --help                 Show this help
`;
}

const VALUE_OPTIONS = new Set([
  "sizes",
  "sandbox",
  "artifact-dir",
  "json",
  "shell-binary",
  "renderer-root",
  "profile-mode",
  "profile-dir",
  "settle-ms",
  "window-ms",
  "previews",
  "sample-ms",
  "timeout-ms",
  "input",
]);
const FLAG_OPTIONS = new Set(["help", "no-offscreen"]);

function integer(value, name, { minimum = 1 } = {}) {
  const parsed = Number(value);
  if (!Number.isInteger(parsed) || parsed < minimum) {
    throw new Error(`--${name} takes an integer >= ${minimum}, got ${value}`);
  }
  return parsed;
}

function parseSizes(value) {
  const sizes = value.split(",").map((part) => integer(part, "sizes"));
  if (new Set(sizes).size !== sizes.length) {
    throw new Error(`--sizes must not repeat a size, got ${value}`);
  }
  return sizes;
}

/** Parses argv after `node benchmark-shell.mjs`; throws user-facing errors. */
function parseBenchShellArgs(argv) {
  const values = new Map();
  const flags = new Set();
  for (const arg of argv) {
    if (!arg.startsWith("--")) {
      throw new Error(`unexpected positional argument ${arg}\n${usage()}`);
    }
    const equals = arg.indexOf("=");
    const name = arg.slice(2, equals === -1 ? undefined : equals);
    const value = equals === -1 ? undefined : arg.slice(equals + 1);
    if (FLAG_OPTIONS.has(name)) {
      if (value !== undefined)
        throw new Error(`--${name} does not take a value`);
      if (flags.has(name)) throw new Error(`--${name} was passed twice`);
      flags.add(name);
      continue;
    }
    if (!VALUE_OPTIONS.has(name)) {
      throw new Error(`unknown argument --${name}\n${usage()}`);
    }
    if (value === undefined || value === "") {
      throw new Error(`missing value for --${name}`);
    }
    if (values.has(name)) throw new Error(`--${name} was passed twice`);
    values.set(name, value);
  }

  const sizes = parseSizes(values.get("sizes") ?? DEFAULT_SIZES);
  const sandbox = values.get("sandbox") ?? null;
  const profileDir = values.get("profile-dir") ?? null;
  if (sandbox && sizes.length !== 1) {
    throw new Error("--sandbox measures one prepared Library size at a time");
  }
  if (profileDir && sizes.length !== 1) {
    throw new Error("--profile-dir measures one Library size at a time");
  }
  const profileMode = values.get("profile-mode") ?? "fresh";
  if (!["fresh", "warm"].includes(profileMode)) {
    throw new Error(`--profile-mode must be fresh or warm, got ${profileMode}`);
  }
  const input = values.get("input") ?? "untrusted";
  if (!["untrusted", "xtest"].includes(input)) {
    throw new Error(`--input must be untrusted or xtest, got ${input}`);
  }
  if (input === "xtest" && !flags.has("no-offscreen")) {
    throw new Error(
      "--input=xtest requires --no-offscreen so the window can receive OS input",
    );
  }
  return {
    help: flags.has("help"),
    offscreen: !flags.has("no-offscreen"),
    sizes,
    sandbox,
    artifactDir: values.get("artifact-dir") ?? null,
    json: values.get("json") ?? null,
    shellBinary: values.get("shell-binary") ?? null,
    rendererRoot: values.get("renderer-root") ?? null,
    profileMode,
    profileDir,
    input,
    settleMs: integer(
      values.get("settle-ms") ?? DEFAULT_SETTLE_MS,
      "settle-ms",
      {
        minimum: 0,
      },
    ),
    windowMs: integer(
      values.get("window-ms") ?? DEFAULT_WINDOW_MS,
      "window-ms",
    ),
    previews: integer(values.get("previews") ?? DEFAULT_PREVIEWS, "previews"),
    sampleMs: integer(
      values.get("sample-ms") ?? DEFAULT_SAMPLE_MS,
      "sample-ms",
    ),
    timeoutMs: integer(
      values.get("timeout-ms") ?? DEFAULT_TIMEOUT_MS,
      "timeout-ms",
      "input",
    ),
  };
}

const SKIP_DIRECTORIES = new Set([
  ".git",
  ".transactions",
  "app-data",
  "backup",
  "items",
  "node_modules",
  "trash",
]);

function collectLibraryRoots(directory, depth, found) {
  if (depth > 6) return;
  let entries;
  try {
    entries = readdirSync(directory, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (!entry.isDirectory()) continue;
    const path = nodePath.join(directory, entry.name);
    if (entry.name.endsWith(".pond")) {
      if (existsSync(nodePath.join(path, "metadata.json"))) found.push(path);
      /** Library contents are large; a benchmark sandbox never nests another Library there. */
      continue;
    }
    if (SKIP_DIRECTORIES.has(entry.name)) continue;
    collectLibraryRoots(path, depth + 1, found);
  }
}

/**
 * Locates the synthetic Library, its index database, and the sandbox global database.
 * The index filename must match metadata.json's id rather than a guessed or first db.
 */
function locateLibraryArtifacts(sandbox) {
  if (!sandbox || !existsSync(sandbox) || !statSync(sandbox).isDirectory()) {
    throw new Error(`prepared sandbox does not exist at ${sandbox}`);
  }
  const libraries = [];
  collectLibraryRoots(sandbox, 0, libraries);
  if (libraries.length !== 1) {
    throw new Error(
      `expected exactly one .pond Library with metadata.json under ${sandbox}, found ${libraries.length}`,
    );
  }
  const libraryRoot = libraries[0];
  const metadataPath = nodePath.join(libraryRoot, "metadata.json");
  const metadata = JSON.parse(readFileSync(metadataPath, "utf8"));
  // oxlint-disable-next-line anti-slop/no-runtime-typeof -- metadata.json is untrusted input at its I/O boundary; establish the id contract before use.
  if (typeof metadata.id !== "string" || metadata.id.length === 0) {
    throw new Error(`${metadataPath} has no string id`);
  }
  const indexDirectory = nodePath.join(sandbox, "app-data", "indexes");
  const indexDb = nodePath.join(indexDirectory, `${metadata.id}.db`);
  if (!existsSync(indexDb)) {
    throw new Error(
      `index database for Library id ${metadata.id} is missing at ${indexDb}`,
    );
  }
  const globalDb = nodePath.join(sandbox, "app-data", "global.db");
  return {
    sandbox: nodePath.resolve(sandbox),
    libraryRoot,
    libraryId: metadata.id,
    libraryName:
      // oxlint-disable-next-line anti-slop/no-runtime-typeof -- metadata.json is untrusted input at its I/O boundary; preserve only a valid display-name string.
      typeof metadata.name === "string" && metadata.name ? metadata.name : null,
    indexDb,
    globalDb: existsSync(globalDb) ? globalDb : null,
  };
}

module.exports = {
  DEFAULT_PREVIEWS,
  DEFAULT_SAMPLE_MS,
  DEFAULT_SETTLE_MS,
  DEFAULT_TIMEOUT_MS,
  DEFAULT_WINDOW_MS,
  locateLibraryArtifacts,
  parseBenchShellArgs,
  usage,
};
