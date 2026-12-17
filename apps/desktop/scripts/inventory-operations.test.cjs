const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const nodePath = require("node:path");
const { test } = require("node:test");
const { buildInventory } = require("./inventory-operations.cjs");

void test("operations inventory derives one complete typed contract surface", () => {
  const inventory = buildInventory();
  const { validation, summary } = inventory;

  assert.equal(validation.inputCount, validation.resultCount);
  assert.equal(validation.accessCount, validation.inputCount);
  assert.equal(summary.total, validation.inputCount);
  assert.ok(summary.total > 400, "expected the full upstream query surface");
  assert.deepEqual(validation.inputOnly, []);
  assert.deepEqual(validation.resultOnly, []);
  assert.deepEqual(validation.missingAccess, []);
  assert.deepEqual(validation.accessOnly, []);
});

void test("operations inventory classifies upstream access and Cove status", () => {
  const inventory = buildInventory();
  const byName = new Map(
    inventory.operations.map((operation) => [operation.name, operation]),
  );

  const queryPage = byName.get("saves.queryPage");
  assert.equal(queryPage.upstreamAccess, "read");
  assert.equal(queryPage.kind, "read");
  assert.equal(queryPage.coveStatus, "implemented");
  assert.equal(
    queryPage.inputContract.file,
    "apps/desktop/src/shared/saves-read-contracts.ts",
  );

  assert.equal(byName.get("excerpts.list").coveStatus, "implemented");
  assert.equal(
    byName.get("settings.setPrefs").coveStatus,
    "adapted-memory-only",
  );
  assert.equal(byName.get("settings.setPrefs").upstreamAccess, "review");
  assert.equal(byName.get("agent.send").upstreamAccess, "review");
  assert.equal(byName.get("saves.loadSubtitles").upstreamAccess, "review");
  assert.equal(byName.get("agent.send").coveStatus, "missing");
  assert.equal(byName.get("saves.searchFts").coveStatus, "implemented");
  assert.equal(byName.get("settings.get").coveStatus, "implemented");
  assert.equal(byName.get("library.recent").coveStatus, "implemented");
  assert.equal(byName.get("saves.filePath").coveStatus, "implemented");

  assert.ok(inventory.summary.byCoveStatus.implemented > 0);
  assert.ok(inventory.summary.byCoveStatus.stubbed > 0);
  assert.ok(inventory.summary.byCoveStatus.missing > 0);
});

void test("committed operations inventory artifact is current", () => {
  const artifactPath = nodePath.resolve(
    __dirname,
    "../../../docs/inventory/operations-inventory.json",
  );
  const committed = JSON.parse(readFileSync(artifactPath, "utf8"));
  assert.deepEqual(committed, buildInventory());
});

void test("L1 read-alpha artifact is consistent with the inventory", () => {
  const artifactPath = nodePath.resolve(
    __dirname,
    "../../../docs/inventory/l1-read-alpha.json",
  );
  const artifact = JSON.parse(readFileSync(artifactPath, "utf8"));
  const inventory = buildInventory();
  const byName = new Map(
    inventory.operations.map((operation) => [operation.name, operation]),
  );

  assert.equal(artifact.schemaVersion, "cove-l1-read-alpha/v1");
  const selected = new Set();
  for (const operation of [
    ...artifact.operations,
    ...artifact.memoryOnlyWriteAdaptations,
  ]) {
    const inventoried = byName.get(operation.name);
    assert.ok(inventoried, `${operation.name} is not in the typed inventory`);
    assert.equal(operation.coveStatus, inventoried.coveStatus);
    assert.equal(operation.upstreamAccess, inventoried.upstreamAccess);
    assert.ok(!selected.has(operation.name), `duplicate ${operation.name}`);
    selected.add(operation.name);
  }

  const deferredReads = new Set();
  for (const operation of artifact.deferredReads) {
    const inventoried = byName.get(operation.name);
    assert.ok(inventoried, `${operation.name} is not in the typed inventory`);
    assert.equal(operation.coveStatus, inventoried.coveStatus);
    assert.equal(operation.upstreamAccess, inventoried.upstreamAccess);
    assert.ok(!selected.has(operation.name), `duplicate ${operation.name}`);
    assert.ok(
      !deferredReads.has(operation.name),
      `duplicate ${operation.name}`,
    );
    deferredReads.add(operation.name);
  }

  const uncoveredReads = inventory.operations
    .filter(
      (operation) =>
        operation.upstreamAccess === "read" &&
        !selected.has(operation.name) &&
        !deferredReads.has(operation.name),
    )
    .map((operation) => operation.name);
  assert.deepEqual(uncoveredReads, []);
  assert.equal(
    artifact.summary.deferredReadCount,
    artifact.deferredReads.length,
  );
});
