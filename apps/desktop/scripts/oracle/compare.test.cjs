const assert = require("node:assert/strict");
const { test } = require("node:test");
const { compareArtifacts } = require("./compare.cjs");
const { encodeOracleValue } = require("./format.cjs");

function scenario(id, operation, output) {
  return {
    id,
    operation,
    inputTemplatePresent: true,
    inputTemplate: {},
    inputTemplateUsesImplementationValues: false,
    input: {
      presence: "present",
      value: encodeOracleValue({}),
    },
    invoked: true,
    outcome: "success",
    output: encodeOracleValue(output),
  };
}

function artifact(implementation, scenarios) {
  return {
    schemaVersion: "pond-oracle-artifact/v1",
    implementation,
    capturedAt: "2026-12-17T00:00:00.000Z",
    scenarios,
  };
}

function matrix(overrides = {}) {
  return {
    schemaVersion: 1,
    unorderedArrays: [],
    volatileFields: [],
    scenarios: [],
    ...overrides,
  };
}

void test("compare distinguishes undefined object values from absent keys", () => {
  const report = compareArtifacts(
    artifact("upstream-electron", [
      scenario("case", "saves.get", { explicitUndefined: undefined }),
    ]),
    artifact("cove-shell", [scenario("case", "saves.get", {})]),
    matrix(),
  );
  const diff = report.scenarios[0].exact.payload.diffs[0];
  assert.equal(diff.path, "$.output.explicitUndefined");
  assert.equal(diff.kind, "presence");
  assert.equal(diff.upstream, "<undefined>");
  assert.equal(diff.cove, "<absent>");
});

void test("unordered arrays are separated from ordered exact diffs", () => {
  const rules = [
    {
      operations: ["saves.getMany"],
      path: [],
      reason: "test unordered hydration rows",
    },
  ];
  const report = compareArtifacts(
    artifact("upstream-electron", [
      scenario("case", "saves.getMany", [{ id: "a" }, { id: "b" }]),
    ]),
    artifact("cove-shell", [
      scenario("case", "saves.getMany", [{ id: "b" }, { id: "a" }]),
    ]),
    matrix({ unorderedArrays: rules }),
  );
  const result = report.scenarios[0];
  assert.equal(result.exact.matches, false);
  assert.equal(result.normalized.matches, true);
  assert.equal(result.unordered.orderOnly, true);
  assert.equal(report.normalizations.unorderedArrays, rules);
});

void test("ordered arrays keep order differences in normalized output", () => {
  const report = compareArtifacts(
    artifact("upstream-electron", [
      scenario("case", "saves.queryIds", { ids: ["a", "b"] }),
    ]),
    artifact("cove-shell", [
      scenario("case", "saves.queryIds", { ids: ["b", "a"] }),
    ]),
    matrix(),
  );
  assert.equal(report.scenarios[0].exact.matches, false);
  assert.equal(report.scenarios[0].normalized.matches, false);
});

void test("volatile fields are exact diffs but explicitly normalized away", () => {
  const rules = [
    {
      operations: ["saves.queryPage"],
      path: ["revision"],
      reason: "test connection-local revision",
    },
  ];
  const report = compareArtifacts(
    artifact("upstream-electron", [
      scenario("case", "saves.queryPage", { ids: ["a"], revision: 10 }),
    ]),
    artifact("cove-shell", [
      scenario("case", "saves.queryPage", { ids: ["a"], revision: 0 }),
    ]),
    matrix({ volatileFields: rules }),
  );
  const result = report.scenarios[0];
  assert.equal(result.exact.matches, false);
  assert.equal(result.normalized.matches, true);
  assert.deepEqual(result.normalized.payload.appliedVolatileFields, rules);
  assert.deepEqual(report.normalizations.volatileFields, rules);
});

void test("compare distinguishes absent inputs from present null inputs", () => {
  const upstreamScenario = scenario("case", "saves.listPage", { rows: [] });
  upstreamScenario.inputTemplatePresent = false;
  upstreamScenario.inputTemplate = null;
  upstreamScenario.input = { presence: "absent", value: null };
  const coveScenario = scenario("case", "saves.listPage", { rows: [] });
  coveScenario.inputTemplate = null;
  coveScenario.input = {
    presence: "present",
    value: encodeOracleValue(null),
  };
  const report = compareArtifacts(
    artifact("upstream-electron", [upstreamScenario]),
    artifact("cove-shell", [coveScenario]),
    matrix(),
  );
  const diff = report.scenarios[0].exact.input.diffs[0];
  assert.equal(diff.path, "$.input");
  assert.equal(diff.kind, "presence");
  assert.equal(diff.upstream, "<absent>");
  assert.equal(diff.cove, "object:null");
});

void test("error payloads compare name and message fields without normalization", () => {
  const upstreamScenario = scenario("case", "saves.get", null);
  upstreamScenario.outcome = "error";
  delete upstreamScenario.output;
  upstreamScenario.error = { name: "Error", message: "upstream failed" };
  const coveScenario = scenario("case", "saves.get", null);
  coveScenario.outcome = "error";
  delete coveScenario.output;
  coveScenario.error = { name: "Error", message: "cove failed" };
  const report = compareArtifacts(
    artifact("upstream-electron", [upstreamScenario]),
    artifact("cove-shell", [coveScenario]),
    matrix(),
  );
  const result = report.scenarios[0];
  assert.equal(result.exact.matches, false);
  assert.equal(result.normalized.matches, false);
  assert.equal(result.exact.payload.diffs[0].path, "$.error.message");
});

void test("Dates compare by type and timestamp instead of collapsing to JSON strings", () => {
  const date = new Date("2026-12-15T00:00:00.000Z");
  const report = compareArtifacts(
    artifact("upstream-electron", [
      scenario("case", "folders.list", [{ createdAt: date }]),
    ]),
    artifact("cove-shell", [
      scenario("case", "folders.list", [{ createdAt: date.getTime() }]),
    ]),
    matrix(),
  );
  const diff = report.scenarios[0].exact.payload.diffs[0];
  assert.equal(diff.kind, "type");
  assert.equal(diff.path, "$.output[0].createdAt");
});
