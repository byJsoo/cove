/**
 * Linux `/proc` process-tree sampler for shells that do not expose Electron-style app metrics.
 * The sampler is dependency-free so unit tests can run it against a fixture proc root.
 */
const { execFileSync } = require("node:child_process");
const { readdirSync, readFileSync } = require("node:fs");
const nodePath = require("node:path");

const numberField = (value, name, text) => {
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) {
    throw new Error(`invalid ${name} in proc stat: ${text.slice(0, 120)}`);
  }
  return parsed;
};

/**
 * Parses `/proc/<pid>/stat`. The command is parenthesized and can itself contain
 * spaces or parentheses, so the final closing parenthesis separates it from the numeric fields.
 */
function parseProcStat(text) {
  const open = text.indexOf("(");
  const close = text.lastIndexOf(")");
  if (open < 0 || close <= open) {
    throw new Error(`malformed proc stat: ${text.slice(0, 120)}`);
  }
  const pid = numberField(text.slice(0, open).trim(), "pid", text);
  const comm = text.slice(open + 1, close);
  const fields = text
    .slice(close + 1)
    .trim()
    .split(/\s+/);
  if (fields.length < 22) {
    throw new Error(`short proc stat for pid ${pid}: ${fields.length} fields`);
  }
  const utimeJiffies = numberField(fields[11], "utime", text);
  const stimeJiffies = numberField(fields[12], "stime", text);
  return {
    pid,
    comm,
    state: fields[0],
    ppid: numberField(fields[1], "ppid", text),
    utimeJiffies,
    stimeJiffies,
    cpuJiffies: utimeJiffies + stimeJiffies,
    startTimeJiffies: numberField(fields[19], "start time", text),
    rssPages: numberField(fields[21], "rss", text),
  };
}

function readProcStats(procRoot) {
  const entries = readdirSync(procRoot, { withFileTypes: true });
  const stats = new Map();
  for (const entry of entries) {
    if (!entry.isDirectory() || !/^\d+$/.test(entry.name)) continue;
    try {
      const stat = parseProcStat(
        readFileSync(nodePath.join(procRoot, entry.name, "stat"), "utf8"),
      );
      stats.set(stat.pid, stat);
    } catch {
      /** Processes routinely exit while `/proc` is being scanned. */
    }
  }
  return stats;
}

/**
 * Returns the root plus every currently visible descendant. Processes that exit during
 * the scan are omitted rather than failing the whole measurement.
 */
function readProcessTree(rootPid, { procRoot = "/proc" } = {}) {
  if (!Number.isInteger(rootPid) || rootPid <= 0) {
    throw new Error(`root pid must be a positive integer, got ${rootPid}`);
  }
  const stats = readProcStats(procRoot);
  if (!stats.has(rootPid)) {
    return { rootPid, missingRoot: true, processes: [] };
  }
  const children = new Map();
  for (const stat of stats.values()) {
    const siblings = children.get(stat.ppid);
    if (siblings) siblings.push(stat.pid);
    else children.set(stat.ppid, [stat.pid]);
  }
  const processes = [];
  const seen = new Set();
  const visit = (pid) => {
    if (seen.has(pid)) return;
    seen.add(pid);
    const stat = stats.get(pid);
    if (!stat) return;
    processes.push(stat);
    for (const child of children.get(pid) ?? []) visit(child);
  };
  visit(rootPid);
  processes.sort((left, right) => left.pid - right.pid);
  return { rootPid, missingRoot: false, processes };
}

function processRole(comm) {
  if (comm.startsWith("cove-shell")) return "shell";
  if (comm.startsWith("WebKitWebProces")) return "web-renderer";
  if (comm.startsWith("WebKitNetworkPr")) return "network";
  if (comm.startsWith("WebKitGPUProces")) return "gpu";
  return "other";
}

const tenths = (value) => Math.round(value * 10) / 10;

/** Samples the complete visible process tree, summing RSS bytes and CPU jiffies. */
function sampleProcessTree(
  rootPid,
  { procRoot = "/proc", pageSize = 4096, now = () => Date.now() } = {},
) {
  const tree = readProcessTree(rootPid, { procRoot });
  const processes = tree.processes.map((stat) => {
    const rssBytes = Math.max(0, stat.rssPages) * pageSize;
    return {
      pid: stat.pid,
      ppid: stat.ppid,
      comm: stat.comm,
      role: processRole(stat.comm),
      state: stat.state,
      rssBytes,
      rssMB: tenths(rssBytes / 1024 ** 2),
      cpuJiffies: stat.cpuJiffies,
      utimeJiffies: stat.utimeJiffies,
      stimeJiffies: stat.stimeJiffies,
      startTimeJiffies: stat.startTimeJiffies,
    };
  });
  const totalRssBytes = processes.reduce(
    (sum, process) => sum + process.rssBytes,
    0,
  );
  const totalCpuJiffies = processes.reduce(
    (sum, process) => sum + process.cpuJiffies,
    0,
  );
  return {
    atMs: now(),
    rootPid,
    missingRoot: tree.missingRoot,
    processCount: processes.length,
    totalRssBytes,
    totalRssMB: tenths(totalRssBytes / 1024 ** 2),
    totalCpuJiffies,
    processes,
  };
}

const identity = (process) => `${process.pid}:${process.startTimeJiffies ?? 0}`;

/**
 * CPU used by the tree between two snapshots. A process first seen in the later
 * snapshot counts from zero; one that exited is omitted, matching the Electron
 * baseline's app-metrics approximation rather than pretending its CPU time is known.
 */
function cpuDeltaJiffies(before, after) {
  const prior = new Map(
    (before?.processes ?? []).map((process) => [
      identity(process),
      process.cpuJiffies,
    ]),
  );
  let jiffies = 0;
  for (const process of after?.processes ?? []) {
    const start = prior.get(identity(process));
    const delta =
      start === undefined
        ? process.cpuJiffies
        : Math.max(0, process.cpuJiffies - start);
    if (delta > 0) jiffies += delta;
  }
  return jiffies;
}

/** Share of one core used between two tree samples, as a percent. */
function treeCpuPercent(before, after, elapsedMs, clockTicks = 100) {
  if (!(elapsedMs > 0) || !(clockTicks > 0)) return 0;
  const seconds = cpuDeltaJiffies(before, after) / clockTicks;
  return Math.round((seconds / (elapsedMs / 1000)) * 1000) / 10;
}

function getconf(name, fallback) {
  try {
    const value = Number(
      execFileSync("getconf", [name], { encoding: "utf8" }).trim(),
    );
    return Number.isFinite(value) && value > 0 ? value : fallback;
  } catch {
    return fallback;
  }
}

function linuxConstants() {
  return {
    clockTicks: getconf("CLK_TCK", 100),
    pageSize: getconf("PAGESIZE", 4096),
  };
}

module.exports = {
  cpuDeltaJiffies,
  linuxConstants,
  parseProcStat,
  readProcessTree,
  sampleProcessTree,
  treeCpuPercent,
};
