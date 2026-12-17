/* oxlint-disable anti-slop/no-runtime-typeof -- The comparator reports runtime type drift, so it must inspect decoded value types. */
/** Compares upstream Electron and Cove oracle artifacts without hiding normalization choices. */
const { mkdirSync, readFileSync, writeFileSync } = require("node:fs");
const nodePath = require("node:path");
const {
  ARTIFACT_SCHEMA,
  containsOracleRef,
  decodeOracleValue,
  loadScenarioMatrix,
} = require("./format.cjs");

const DIFF_SCHEMA = "pond-oracle-diff/v1";
const ABSENT = Symbol("absent");
const DEFAULT_DIFF_LIMIT = 1000;

function own(object, key) {
  return Object.hasOwn(object, key);
}

function typeOf(value) {
  if (value === ABSENT) return "absent";
  if (value === undefined) return "undefined";
  if (value === null) return "null";
  if (Object.prototype.toString.call(value) === "[object Date]") return "date";
  if (Array.isArray(value)) return "array";
  return typeof value;
}

function canonical(value) {
  if (value === ABSENT) return "<absent>";
  if (value === undefined) return "<undefined>";
  if (Object.prototype.toString.call(value) === "[object Date]") {
    return `date:${value.getTime()}`;
  }
  if (typeof value === "bigint") return `bigint:${value.toString()}`;
  if (typeof value === "number") {
    if (Number.isNaN(value)) return "number:NaN";
    if (Object.is(value, -0)) return "number:-0";
    if (!Number.isFinite(value)) return `number:${String(value)}`;
    return `number:${JSON.stringify(value)}`;
  }
  if (value === null || typeof value !== "object") {
    return `${typeof value}:${JSON.stringify(value)}`;
  }
  if (Array.isArray(value)) {
    return `[${value.map((item) => canonical(item)).join(",")}]`;
  }
  return `{${Object.keys(value)
    .sort()
    .map((key) => `${JSON.stringify(key)}:${canonical(value[key])}`)
    .join(",")}}`;
}

function preview(value) {
  const text = canonical(value);
  return text.length > 240 ? `${text.slice(0, 237)}...` : text;
}

function formatPath(path) {
  let out = "$";
  for (const part of path) {
    if (typeof part === "number") out += `[${part}]`;
    else if (/^[A-Za-z_$][A-Za-z0-9_$]*$/.test(part)) out += `.${part}`;
    else out += `[${JSON.stringify(part)}]`;
  }
  return out;
}

function compareValues(upstream, cove, path = [], limit = DEFAULT_DIFF_LIMIT) {
  const state = { diffs: [], truncated: false };
  const note = (kind, at, left, right) => {
    if (state.diffs.length >= limit) {
      state.truncated = true;
      return;
    }
    state.diffs.push({
      path: formatPath(at),
      kind,
      upstream: preview(left),
      cove: preview(right),
    });
  };
  const visit = (left, right, at) => {
    if (state.truncated) return;
    if (left === ABSENT || right === ABSENT) {
      if (left !== right) note("presence", at, left, right);
      return;
    }
    const leftType = typeOf(left);
    const rightType = typeOf(right);
    if (leftType !== rightType) {
      note("type", at, left, right);
      return;
    }
    if (leftType === "date") {
      if (!Object.is(left.getTime(), right.getTime())) {
        note("value", at, left, right);
      }
      return;
    }
    if (leftType === "array") {
      if (left.length !== right.length) {
        note("value", [...at, "length"], left.length, right.length);
      }
      const shared = Math.min(left.length, right.length);
      for (let index = 0; index < shared; index += 1) {
        visit(left[index], right[index], [...at, index]);
      }
      return;
    }
    if (leftType === "object") {
      const keys = [
        ...new Set([...Object.keys(left), ...Object.keys(right)]),
      ].sort();
      for (const key of keys) {
        visit(
          own(left, key) ? left[key] : ABSENT,
          own(right, key) ? right[key] : ABSENT,
          [...at, key],
        );
      }
      return;
    }
    if (leftType === "number" && Number.isNaN(left) && Number.isNaN(right)) {
      return;
    }
    if (!Object.is(left, right)) note("value", at, left, right);
  };
  visit(upstream, cove, path);
  return state;
}

function setOwn(object, key, value) {
  Object.defineProperty(object, key, {
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  });
}

function cloneOracleValue(value) {
  if (Object.prototype.toString.call(value) === "[object Date]") {
    return new Date(value.getTime());
  }
  if (Array.isArray(value)) return value.map((item) => cloneOracleValue(item));
  if (value !== null && typeof value === "object") {
    const out = {};
    for (const key of Object.keys(value))
      setOwn(out, key, cloneOracleValue(value[key]));
    return out;
  }
  return value;
}

function pathExists(value, path) {
  let current = value;
  for (const part of path) {
    if (typeof part === "number") {
      if (!Array.isArray(current) || part < 0 || part >= current.length) {
        return false;
      }
      current = current[part];
    } else {
      if (
        current === null ||
        typeof current !== "object" ||
        Array.isArray(current) ||
        !own(current, part)
      ) {
        return false;
      }
      current = current[part];
    }
  }
  return true;
}

function removeAtPath(value, path) {
  if (path.length === 0) return undefined;
  let current = value;
  for (const part of path.slice(0, -1)) current = current?.[part];
  const last = path.at(-1);
  if (
    current !== null &&
    typeof current === "object" &&
    !Array.isArray(current) &&
    own(current, last)
  ) {
    delete current[last];
  }
  return value;
}

function sortArray(array) {
  return [...array].sort((left, right) =>
    canonical(left).localeCompare(canonical(right)),
  );
}

function sortAtPath(value, path) {
  if (path.length === 0) {
    return Array.isArray(value) ? sortArray(value) : value;
  }
  let current = value;
  for (const part of path.slice(0, -1)) current = current?.[part];
  const last = path.at(-1);
  if (Array.isArray(current?.[last])) current[last] = sortArray(current[last]);
  return value;
}

function rulesFor(matrix, key, operation) {
  return (matrix[key] ?? []).filter(
    (rule) =>
      Array.isArray(rule.operations) && rule.operations.includes(operation),
  );
}

function normalizeOutput(value, operation, matrix, options) {
  let out = cloneOracleValue(value);
  const appliedVolatileFields = [];
  const appliedUnorderedArrays = [];
  if (options.volatileFields) {
    for (const rule of rulesFor(matrix, "volatileFields", operation)) {
      if (pathExists(out, rule.path)) {
        out = removeAtPath(out, rule.path);
        appliedVolatileFields.push(rule);
      }
    }
  }
  if (options.unorderedArrays) {
    for (const rule of rulesFor(matrix, "unorderedArrays", operation)) {
      if (pathExists(out, rule.path) || rule.path.length === 0) {
        out = sortAtPath(out, rule.path);
        appliedUnorderedArrays.push(rule);
      }
    }
  }
  return { value: out, appliedVolatileFields, appliedUnorderedArrays };
}

function decodeInputEnvelope(envelope) {
  if (!envelope || envelope.presence !== "present") return ABSENT;
  return decodeOracleValue(envelope.value);
}

function decodeScenario(scenario) {
  return {
    raw: scenario,
    inputTemplate: scenario.inputTemplatePresent
      ? scenario.inputTemplate
      : ABSENT,
    input: decodeInputEnvelope(scenario.input),
    outcome: scenario.outcome,
    output:
      scenario.outcome === "success" && own(scenario, "output")
        ? decodeOracleValue(scenario.output)
        : ABSENT,
    error: own(scenario, "error") ? scenario.error : ABSENT,
  };
}

function compareDecodedPair(left, right, path) {
  return compareValues(left, right, path);
}

function comparePayloads(upstream, cove, operation, matrix) {
  if (upstream.outcome !== cove.outcome) {
    const outcome = compareValues(upstream.outcome, cove.outcome, ["outcome"]);
    return {
      outcome,
      exact: { diffs: [], truncated: false },
      unordered: null,
      normalized: {
        diffs: [],
        truncated: false,
        appliedVolatileFields: [],
        appliedUnorderedArrays: [],
      },
    };
  }
  const outcome = { diffs: [], truncated: false };
  const left =
    upstream.outcome === "success" ? upstream.output : upstream.error;
  const right = cove.outcome === "success" ? cove.output : cove.error;
  const root = [upstream.outcome === "success" ? "output" : "error"];
  const exact = compareDecodedPair(left, right, root);
  let unordered = null;
  const unorderedRules = rulesFor(matrix, "unorderedArrays", operation);
  if (upstream.outcome === "success" && unorderedRules.length > 0) {
    const unorderedLeft = normalizeOutput(left, operation, matrix, {
      volatileFields: false,
      unorderedArrays: true,
    }).value;
    const unorderedRight = normalizeOutput(right, operation, matrix, {
      volatileFields: false,
      unorderedArrays: true,
    }).value;
    const orderInsensitive = compareDecodedPair(
      unorderedLeft,
      unorderedRight,
      root,
    );
    unordered = {
      applies: true,
      rules: unorderedRules,
      orderInsensitive,
      orderOnly: exact.diffs.length > 0 && orderInsensitive.diffs.length === 0,
    };
  }
  let normalized = {
    diffs: exact.diffs,
    truncated: exact.truncated,
    appliedVolatileFields: [],
    appliedUnorderedArrays: [],
  };
  if (upstream.outcome === "success") {
    const normalizedLeft = normalizeOutput(left, operation, matrix, {
      volatileFields: true,
      unorderedArrays: true,
    });
    const normalizedRight = normalizeOutput(right, operation, matrix, {
      volatileFields: true,
      unorderedArrays: true,
    });
    normalized = {
      ...compareDecodedPair(normalizedLeft.value, normalizedRight.value, root),
      appliedVolatileFields: normalizedLeft.appliedVolatileFields,
      appliedUnorderedArrays: normalizedLeft.appliedUnorderedArrays,
    };
  }
  return { outcome, exact, unordered, normalized };
}

function countResult(result) {
  return result.diffs.length + (result.truncated ? 1 : 0);
}

function compareScenarioPair(upstreamScenario, coveScenario, matrix) {
  const operation = upstreamScenario.operation;
  const upstream = decodeScenario(upstreamScenario);
  const cove = decodeScenario(coveScenario);
  const inputTemplate = compareDecodedPair(
    upstream.inputTemplate,
    cove.inputTemplate,
    ["inputTemplate"],
  );
  const input = compareDecodedPair(upstream.input, cove.input, ["input"]);
  const payloads = comparePayloads(upstream, cove, operation, matrix);
  const exactParts = [inputTemplate, input, payloads.outcome, payloads.exact];
  const normalizedParts = [
    inputTemplate,
    input,
    payloads.outcome,
    payloads.normalized,
  ];
  return {
    id: upstreamScenario.id,
    operation,
    usesImplementationInputs: Boolean(
      upstreamScenario.inputTemplateUsesImplementationValues ||
      (upstreamScenario.inputTemplatePresent &&
        containsOracleRef(upstreamScenario.inputTemplate)),
    ),
    exact: {
      matches: exactParts.every((part) => part.diffs.length === 0),
      diffCount: exactParts.reduce((sum, part) => sum + countResult(part), 0),
      inputTemplate,
      input,
      outcome: payloads.outcome,
      payload: payloads.exact,
    },
    normalized: {
      matches: normalizedParts.every((part) => part.diffs.length === 0),
      diffCount: normalizedParts.reduce(
        (sum, part) => sum + countResult(part),
        0,
      ),
      inputTemplate,
      input,
      outcome: payloads.outcome,
      payload: payloads.normalized,
    },
    unordered: payloads.unordered,
  };
}

function readArtifact(path) {
  const artifact = JSON.parse(readFileSync(path, "utf8"));
  if (artifact.schemaVersion !== ARTIFACT_SCHEMA) {
    throw new Error(
      `${path} has schema ${artifact.schemaVersion}; expected ${ARTIFACT_SCHEMA}`,
    );
  }
  if (!Array.isArray(artifact.scenarios)) {
    throw new Error(`${path} has no scenarios array`);
  }
  const seen = new Set();
  for (const scenario of artifact.scenarios) {
    if (seen.has(scenario.id)) {
      throw new Error(`${path} repeats scenario id ${scenario.id}`);
    }
    seen.add(scenario.id);
  }
  return artifact;
}

function artifactMeta(artifact, path) {
  return {
    path,
    implementation: artifact.implementation,
    capturedAt: artifact.capturedAt ?? null,
    capturedAtUnixMs: artifact.capturedAtUnixMs ?? null,
    platform: artifact.platform ?? null,
    arch: artifact.arch ?? null,
    electron: artifact.electron ?? null,
    libraryId: artifact.libraryId ?? null,
    matrix: artifact.matrix ?? null,
  };
}

function compareArtifacts(upstream, cove, matrix, paths = {}) {
  const upstreamById = new Map(
    upstream.scenarios.map((scenario) => [scenario.id, scenario]),
  );
  const coveById = new Map(
    cove.scenarios.map((scenario) => [scenario.id, scenario]),
  );
  const ids = [];
  for (const scenario of upstream.scenarios) ids.push(scenario.id);
  for (const scenario of cove.scenarios) {
    if (!upstreamById.has(scenario.id)) ids.push(scenario.id);
  }
  const scenarios = [];
  for (const id of ids) {
    const upstreamScenario = upstreamById.get(id);
    const coveScenario = coveById.get(id);
    if (!upstreamScenario || !coveScenario) {
      scenarios.push({
        id,
        operation: (upstreamScenario ?? coveScenario).operation,
        missing: upstreamScenario ? "cove" : "upstream",
        exact: { matches: false, diffCount: 1 },
        normalized: { matches: false, diffCount: 1 },
      });
      continue;
    }
    scenarios.push(compareScenarioPair(upstreamScenario, coveScenario, matrix));
  }
  const exactMatches = scenarios.filter(
    (scenario) => scenario.exact.matches,
  ).length;
  const normalizedMatches = scenarios.filter(
    (scenario) => scenario.normalized.matches,
  ).length;
  return {
    schemaVersion: DIFF_SCHEMA,
    generatedAt: new Date().toISOString(),
    upstream: artifactMeta(upstream, paths.upstream),
    cove: artifactMeta(cove, paths.cove),
    normalizations: {
      volatileFields: matrix.volatileFields ?? [],
      unorderedArrays: matrix.unorderedArrays ?? [],
    },
    summary: {
      scenarios: scenarios.length,
      exactMatches,
      exactDifferences: scenarios.length - exactMatches,
      normalizedMatches,
      normalizedDifferences: scenarios.length - normalizedMatches,
      exactDiffCount: scenarios.reduce(
        (sum, scenario) => sum + (scenario.exact.diffCount ?? 1),
        0,
      ),
      normalizedDiffCount: scenarios.reduce(
        (sum, scenario) => sum + (scenario.normalized.diffCount ?? 1),
        0,
      ),
      unorderedOrderOnly: scenarios.filter(
        (scenario) => scenario.unordered?.orderOnly,
      ).length,
      missing: scenarios.filter((scenario) => scenario.missing).length,
    },
    scenarios,
  };
}

function printSummary(report) {
  const summary = report.summary;
  console.log(
    `ORACLE_DIFF scenarios=${summary.scenarios} exactMatches=${summary.exactMatches} exactDiffCount=${summary.exactDiffCount} normalizedMatches=${summary.normalizedMatches} normalizedDiffCount=${summary.normalizedDiffCount} unorderedOrderOnly=${summary.unorderedOrderOnly} missing=${summary.missing}`,
  );
  console.log(
    `ORACLE_DIFF_NORMALIZATIONS volatileFields=${report.normalizations.volatileFields.length} unorderedArrays=${report.normalizations.unorderedArrays.length}`,
  );
  for (const scenario of report.scenarios) {
    if (scenario.exact.matches && scenario.normalized.matches) continue;
    const first =
      scenario.normalized.payload?.diffs[0] ??
      scenario.normalized.input?.diffs[0] ??
      scenario.exact.payload?.diffs[0] ??
      scenario.exact.input?.diffs[0];
    console.log(
      `ORACLE_DIFF_SCENARIO ${scenario.id} exact=${scenario.exact.diffCount} normalized=${scenario.normalized.diffCount}${scenario.missing ? ` missing=${scenario.missing}` : ""}${first ? ` first=${first.path} upstream=${first.upstream} cove=${first.cove}` : ""}`,
    );
  }
}

function cli(argv) {
  const positional = [];
  const values = {};
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg.startsWith("--")) {
      const equals = arg.indexOf("=");
      if (equals !== -1) values[arg.slice(2, equals)] = arg.slice(equals + 1);
      else values[arg.slice(2)] = argv[++index];
    } else {
      positional.push(arg);
    }
  }
  const upstreamPath = values.upstream ?? positional[0];
  const covePath = values.cove ?? positional[1];
  if (!upstreamPath || !covePath) {
    throw new Error(
      "usage: node compare.cjs --upstream <artifact> --cove <artifact> [--output <diff.json>] [--matrix <matrix.json>]",
    );
  }
  const matrix = loadScenarioMatrix(values.matrix);
  const upstream = readArtifact(upstreamPath);
  const cove = readArtifact(covePath);
  const report = compareArtifacts(upstream, cove, matrix, {
    upstream: upstreamPath,
    cove: covePath,
  });
  if (values.output) {
    mkdirSync(nodePath.dirname(values.output), { recursive: true });
    writeFileSync(values.output, `${JSON.stringify(report, null, 2)}\n`);
  }
  printSummary(report);
  return report;
}

if (require.main === module) {
  try {
    cli(process.argv.slice(2));
  } catch (error) {
    console.error(error?.stack ?? error);
    process.exitCode = 2;
  }
}

module.exports = {
  ABSENT,
  canonical,
  compareArtifacts,
  compareValues,
  decodeOracleValue,
  normalizeOutput,
  preview,
};
