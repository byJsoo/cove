const assert = require("node:assert/strict");
const { mkdirSync, mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const nodePath = require("node:path");
const { test } = require("node:test");
const {
  locateLibraryArtifacts,
  parseBenchShellArgs,
} = require("./benchmark-shell-lib.cjs");

void test("parseBenchShellArgs defaults to the comparable 100/5,000-Save fresh-profile benchmark", () => {
  const options = parseBenchShellArgs([]);
  assert.deepEqual(options.sizes, [100, 5000]);
  assert.equal(options.sandbox, null);
  assert.equal(options.profileMode, "fresh");
  assert.equal(options.profileDir, null);
  assert.equal(options.settleMs, 20_000);
  assert.equal(options.windowMs, 15_000);
  assert.equal(options.previews, 12);
  assert.equal(options.sampleMs, 1000);
  assert.equal(options.offscreen, true);
  assert.equal(options.input, "untrusted");
});

void test("parseBenchShellArgs accepts an existing sandbox and warm explicit profile", () => {
  const options = parseBenchShellArgs([
    "--sizes=6",
    "--sandbox=/tmp/prepared",
    "--artifact-dir=/tmp/artifacts",
    "--json=/tmp/result.json",
    "--profile-mode=warm",
    "--profile-dir=/tmp/profile",
    "--settle-ms=0",
    "--window-ms=1000",
    "--previews=2",
    "--sample-ms=250",
    "--timeout-ms=20000",
    "--input=xtest",
    "--no-offscreen",
  ]);
  assert.deepEqual(options.sizes, [6]);
  assert.equal(options.sandbox, "/tmp/prepared");
  assert.equal(options.artifactDir, "/tmp/artifacts");
  assert.equal(options.json, "/tmp/result.json");
  assert.equal(options.profileMode, "warm");
  assert.equal(options.profileDir, "/tmp/profile");
  assert.equal(options.settleMs, 0);
  assert.equal(options.windowMs, 1000);
  assert.equal(options.previews, 2);
  assert.equal(options.sampleMs, 250);
  assert.equal(options.timeoutMs, 20_000);
  assert.equal(options.offscreen, false);
  assert.equal(options.input, "xtest");
});

void test("parseBenchShellArgs rejects unknown, repeated, and incompatible arguments", () => {
  assert.throws(() => parseBenchShellArgs(["--unknown"]), /unknown argument/);
  assert.throws(
    () => parseBenchShellArgs(["--sizes=100", "--sizes=100"]),
    /passed twice/,
  );
  assert.throws(
    () => parseBenchShellArgs(["--sandbox=/tmp/a"]),
    /one prepared Library size/,
  );
  assert.throws(
    () => parseBenchShellArgs(["--profile-dir=/tmp/profile"]),
    /one Library size/,
  );
  assert.throws(
    () => parseBenchShellArgs(["--sizes=1", "--profile-mode=legacy"]),
    /fresh or warm/,
  );
  assert.throws(
    () => parseBenchShellArgs(["--sizes=1", "--window-ms=0"]),
    /integer >= 1/,
  );
  assert.throws(
    () => parseBenchShellArgs(["--input=xtest"]),
    /requires --no-offscreen/,
  );
  assert.throws(
    () => parseBenchShellArgs(["--input=trusted"]),
    /untrusted or xtest/,
  );
  assert.throws(
    () => parseBenchShellArgs(["positional"]),
    /unexpected positional/,
  );
});

function fixtureSandbox(t, { id = "fixture-library-id", global = true } = {}) {
  const sandbox = mkdtempSync(nodePath.join(tmpdir(), "shell-bench-fixture-"));
  t.after(() => rmSync(sandbox, { recursive: true, force: true }));
  const libraryRoot = nodePath.join(sandbox, "home", "Pond", "Fixture.pond");
  mkdirSync(libraryRoot, { recursive: true });
  writeFileSync(
    nodePath.join(libraryRoot, "metadata.json"),
    JSON.stringify({ id, name: "Fixture", schemaVersion: 1 }),
  );
  mkdirSync(nodePath.join(sandbox, "app-data", "indexes"), {
    recursive: true,
  });
  writeFileSync(
    nodePath.join(sandbox, "app-data", "indexes", `${id}.db`),
    "sqlite fixture",
  );
  if (global) {
    writeFileSync(nodePath.join(sandbox, "app-data", "global.db"), "global");
  }
  return { sandbox, libraryRoot, id };
}

void test("locateLibraryArtifacts finds the Library by metadata id without guessing", (t) => {
  const fixture = fixtureSandbox(t);
  const artifacts = locateLibraryArtifacts(fixture.sandbox);
  assert.equal(artifacts.libraryRoot, fixture.libraryRoot);
  assert.equal(artifacts.libraryId, fixture.id);
  assert.equal(artifacts.libraryName, "Fixture");
  assert.equal(
    artifacts.indexDb,
    nodePath.join(fixture.sandbox, "app-data", "indexes", `${fixture.id}.db`),
  );
  assert.equal(
    artifacts.globalDb,
    nodePath.join(fixture.sandbox, "app-data", "global.db"),
  );
});

void test("locateLibraryArtifacts rejects multiple Libraries and a mismatched index", (t) => {
  const first = fixtureSandbox(t);
  const secondRoot = nodePath.join(first.sandbox, "other", "Second.pond");
  mkdirSync(secondRoot, { recursive: true });
  writeFileSync(
    nodePath.join(secondRoot, "metadata.json"),
    JSON.stringify({ id: "second" }),
  );
  assert.throws(
    () => locateLibraryArtifacts(first.sandbox),
    /exactly one \.pond Library/,
  );

  const second = fixtureSandbox(t, { id: "expected-id" });
  rmSync(
    nodePath.join(second.sandbox, "app-data", "indexes", "expected-id.db"),
  );
  writeFileSync(
    nodePath.join(second.sandbox, "app-data", "indexes", "other-id.db"),
    "wrong database",
  );
  assert.throws(
    () => locateLibraryArtifacts(second.sandbox),
    /index database for Library id expected-id is missing/,
  );
});
