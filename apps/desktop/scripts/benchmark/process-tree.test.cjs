const assert = require("node:assert/strict");
const { mkdirSync, mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const nodePath = require("node:path");
const { test } = require("node:test");
const {
  cpuDeltaJiffies,
  parseProcStat,
  readProcessTree,
  sampleProcessTree,
  treeCpuPercent,
} = require("./process-tree.cjs");

function statLine({
  pid,
  comm = "process",
  ppid = 0,
  utime = 0,
  stime = 0,
  rssPages = 0,
  startTime = 1000,
}) {
  const fields = Array.from({ length: 50 }, () => "0");
  fields[0] = "S";
  fields[1] = String(ppid);
  fields[11] = String(utime);
  fields[12] = String(stime);
  fields[19] = String(startTime);
  fields[21] = String(rssPages);
  return `${pid} (${comm}) ${fields.join(" ")}\n`;
}

function writeProc(root, stat) {
  const directory = nodePath.join(root, String(stat.pid));
  mkdirSync(directory, { recursive: true });
  writeFileSync(nodePath.join(directory, "stat"), statLine(stat));
}

void test("parseProcStat handles spaces and parentheses in command names", () => {
  const stat = parseProcStat(
    statLine({
      pid: 123,
      comm: "WebKitWebProcess (test)",
      ppid: 100,
      utime: 40,
      stime: 12,
      rssPages: 256,
      startTime: 987,
    }),
  );
  assert.equal(stat.pid, 123);
  assert.equal(stat.comm, "WebKitWebProcess (test)");
  assert.equal(stat.ppid, 100);
  assert.equal(stat.cpuJiffies, 52);
  assert.equal(stat.startTimeJiffies, 987);
  assert.equal(stat.rssPages, 256);
});

void test("readProcessTree recursively includes descendants and excludes unrelated processes", (t) => {
  const procRoot = mkdtempSync(nodePath.join(tmpdir(), "proc-tree-test-"));
  t.after(() => rmSync(procRoot, { recursive: true, force: true }));
  writeProc(procRoot, {
    pid: 100,
    ppid: 1,
    utime: 90,
    stime: 10,
    rssPages: 1024,
  });
  writeProc(procRoot, { pid: 200, ppid: 100, utime: 20, rssPages: 2048 });
  writeProc(procRoot, { pid: 300, ppid: 200, stime: 3, rssPages: 4096 });
  writeProc(procRoot, { pid: 999, ppid: 1, rssPages: 8192 });

  const tree = readProcessTree(100, { procRoot });
  assert.equal(tree.missingRoot, false);
  assert.deepEqual(
    tree.processes.map((process) => process.pid),
    [100, 200, 300],
  );
  const sample = sampleProcessTree(100, {
    procRoot,
    pageSize: 4096,
    now: () => 1234,
  });
  assert.equal(sample.atMs, 1234);
  assert.equal(sample.processCount, 3);
  assert.equal(sample.totalRssMB, 28);
  assert.equal(sample.totalCpuJiffies, 123);
});

void test("cpuDeltaJiffies counts new children and omits exited children without going negative", () => {
  const before = {
    processes: [
      { pid: 1, startTimeJiffies: 10, cpuJiffies: 100 },
      { pid: 2, startTimeJiffies: 20, cpuJiffies: 50 },
    ],
  };
  const after = {
    processes: [
      { pid: 1, startTimeJiffies: 10, cpuJiffies: 120 },
      { pid: 3, startTimeJiffies: 30, cpuJiffies: 70 },
    ],
  };
  assert.equal(cpuDeltaJiffies(before, after), 90);
  assert.equal(treeCpuPercent(before, after, 1000, 100), 90);
});

void test("cpuDeltaJiffies treats a reused pid with a new start time as a new process", () => {
  const before = {
    processes: [{ pid: 7, startTimeJiffies: 10, cpuJiffies: 500 }],
  };
  const after = {
    processes: [{ pid: 7, startTimeJiffies: 20, cpuJiffies: 3 }],
  };
  assert.equal(cpuDeltaJiffies(before, after), 3);
});

void test(
  "sampleProcessTree reads the current Linux process",
  { skip: process.platform !== "linux" },
  () => {
    const sample = sampleProcessTree(process.pid);
    assert.equal(sample.missingRoot, false);
    assert.ok(sample.processCount >= 1);
    assert.ok(sample.totalRssBytes > 0);
    assert.ok(sample.processes.some((entry) => entry.pid === process.pid));
  },
);

void test("sampleProcessTree classifies truncated Linux WebKit command names", (t) => {
  const procRoot = mkdtempSync(nodePath.join(tmpdir(), "proc-tree-test-"));
  t.after(() => rmSync(procRoot, { recursive: true, force: true }));
  writeProc(procRoot, { pid: 100, comm: "cove-shell", ppid: 1 });
  writeProc(procRoot, { pid: 200, comm: "WebKitWebProces", ppid: 100 });
  writeProc(procRoot, { pid: 201, comm: "WebKitNetworkPr", ppid: 100 });
  writeProc(procRoot, { pid: 202, comm: "WebKitGPUProces", ppid: 100 });
  const sample = sampleProcessTree(100, { procRoot });
  assert.deepEqual(
    sample.processes.map((process) => process.role),
    ["shell", "web-renderer", "network", "gpu"],
  );
});
