/* oxlint-disable anti-slop/no-runtime-typeof -- Oracle serialization exists to preserve runtime value types across IPC and JSON. */
/** Shared serialization and scenario-reference helpers for the upstream/Cove oracle artifacts. */
const { readFileSync } = require("node:fs");
const nodePath = require("node:path");

const ARTIFACT_SCHEMA = "pond-oracle-artifact/v1";
const ORACLE_TAG = "$pondOracle";
const ORACLE_REF = "$oracleRef";

function own(object, key) {
  return Object.hasOwn(object, key);
}

function setOwn(object, key, value) {
  Object.defineProperty(object, key, {
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  });
}

/**
 * Encodes values as plain JSON without collapsing undefined, Dates, or non-finite numbers.
 * Plain objects normally remain plain objects. An object that itself uses the tag key is
 * escaped as entries, so product data cannot collide with the encoding tags.
 */
function createOracleEncoder(tag) {
  const encode = (value) => {
    if (value === undefined) return { [tag]: "undefined" };
    if (typeof value === "number" && !Number.isFinite(value)) {
      return { [tag]: "number", value: String(value) };
    }
    if (typeof value === "bigint") {
      return { [tag]: "bigint", value: value.toString() };
    }
    if (typeof value === "symbol" || typeof value === "function") {
      return { [tag]: typeof value, value: String(value) };
    }
    if (Object.prototype.toString.call(value) === "[object Date]") {
      return {
        [tag]: "date",
        value: Number.isNaN(value.getTime()) ? null : value.toISOString(),
      };
    }
    if (Array.isArray(value)) return value.map((item) => encode(item));
    if (value !== null && typeof value === "object") {
      if (Object.hasOwn(value, tag)) {
        return {
          [tag]: "object",
          entries: Object.keys(value).map((key) => [key, encode(value[key])]),
        };
      }
      const out = {};
      for (const key of Object.keys(value)) {
        Object.defineProperty(out, key, {
          value: encode(value[key]),
          writable: true,
          enumerable: true,
          configurable: true,
        });
      }
      return out;
    }
    return value;
  };
  return encode;
}

const encodeOracleValue = createOracleEncoder(ORACLE_TAG);

function createOracleDecoder(tag) {
  const decode = (value) => {
    if (Array.isArray(value)) return value.map((item) => decode(item));
    if (value === null || typeof value !== "object") return value;
    if (Object.hasOwn(value, tag)) {
      const type = value[tag];
      if (type === "undefined") return undefined;
      if (type === "number") return Number(value.value);
      if (type === "bigint") return BigInt(value.value);
      if (type === "date") {
        return new Date(value.value === null ? Number.NaN : value.value);
      }
      if (type === "object") {
        const out = {};
        for (const [key, item] of value.entries ?? []) {
          Object.defineProperty(out, key, {
            value: decode(item),
            writable: true,
            enumerable: true,
            configurable: true,
          });
        }
        return out;
      }
      if (type === "symbol" || type === "function") return value.value;
      throw new Error(`Unknown oracle encoding type ${String(type)}`);
    }
    const out = {};
    for (const key of Object.keys(value)) {
      Object.defineProperty(out, key, {
        value: decode(value[key]),
        writable: true,
        enumerable: true,
        configurable: true,
      });
    }
    return out;
  };
  return decode;
}

const decodeOracleValue = createOracleDecoder(ORACLE_TAG);

function serializeError(error) {
  const out = {
    name:
      error && typeof error.name === "string" && error.name.length > 0
        ? error.name
        : "Error",
    message:
      error && typeof error.message === "string"
        ? error.message
        : String(error),
  };
  if (
    error &&
    (typeof error.code === "string" || typeof error.code === "number")
  ) {
    out.code = error.code;
  }
  return out;
}

function isOracleRef(value) {
  return (
    value !== null &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.keys(value).length === 1 &&
    own(value, ORACLE_REF)
  );
}

function readRefPath(root, path) {
  let current = root;
  for (const part of path) {
    if (typeof part === "number") {
      if (!Array.isArray(current) || part < 0 || part >= current.length) {
        return { ok: false, reason: `array index ${part} is absent` };
      }
      current = current[part];
      continue;
    }
    if (
      current === null ||
      typeof current !== "object" ||
      Array.isArray(current) ||
      !own(current, part)
    ) {
      return { ok: false, reason: `object key ${String(part)} is absent` };
    }
    current = current[part];
  }
  return { ok: true, value: current };
}

function resolveOracleRef(ref, outputs) {
  if (
    ref === null ||
    typeof ref !== "object" ||
    typeof ref.scenario !== "string" ||
    !Array.isArray(ref.path)
  ) {
    return { ok: false, reason: "malformed oracle reference" };
  }
  const output = outputs.get(ref.scenario);
  if (output === undefined) {
    return {
      ok: false,
      reason: `scenario ${ref.scenario} has no successful output`,
    };
  }
  return readRefPath(output, ref.path);
}

/** Resolves `{ $oracleRef: { scenario, path } }` recursively against prior successful outputs. */
function resolveOracleRefs(value, outputs) {
  if (isOracleRef(value)) {
    return resolveOracleRef(value[ORACLE_REF], outputs);
  }
  if (Array.isArray(value)) {
    const out = [];
    for (const item of value) {
      const resolved = resolveOracleRefs(item, outputs);
      if (!resolved.ok) return resolved;
      out.push(resolved.value);
    }
    return { ok: true, value: out };
  }
  if (value !== null && typeof value === "object") {
    const out = {};
    for (const key of Object.keys(value)) {
      const resolved = resolveOracleRefs(value[key], outputs);
      if (!resolved.ok) return resolved;
      setOwn(out, key, resolved.value);
    }
    return { ok: true, value: out };
  }
  return { ok: true, value };
}

function containsOracleRef(value) {
  if (isOracleRef(value)) return true;
  if (Array.isArray(value))
    return value.some((item) => containsOracleRef(item));
  if (value !== null && typeof value === "object") {
    return Object.values(value).some((item) => containsOracleRef(item));
  }
  return false;
}

function defaultMatrixPath() {
  return nodePath.join(__dirname, "scenario-matrix.json");
}

function loadScenarioMatrix(path = defaultMatrixPath()) {
  const matrix = JSON.parse(readFileSync(path, "utf8"));
  if (matrix.schemaVersion !== 1 || !Array.isArray(matrix.scenarios)) {
    throw new Error(`Invalid oracle scenario matrix at ${path}`);
  }
  return matrix;
}

module.exports = {
  ARTIFACT_SCHEMA,
  ORACLE_REF,
  ORACLE_TAG,
  containsOracleRef,
  createOracleDecoder,
  createOracleEncoder,
  decodeOracleValue,
  defaultMatrixPath,
  encodeOracleValue,
  loadScenarioMatrix,
  resolveOracleRefs,
  serializeError,
};
