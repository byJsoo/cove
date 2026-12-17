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

  assert.equal(byName.get("excerpts.list").coveStatus, "stubbed");
  assert.equal(
    byName.get("settings.setPrefs").coveStatus,
    "adapted-memory-only",
  );
  assert.equal(byName.get("settings.setPrefs").upstreamAccess, "review");
  assert.equal(byName.get("agent.send").upstreamAccess, "review");
  assert.equal(byName.get("agent.send").coveStatus, "missing");
  assert.equal(byName.get("saves.searchFts").coveStatus, "missing");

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
