const assert = require("node:assert/strict");
const { test } = require("node:test");
const {
  ORACLE_TAG,
  createOracleDecoder,
  createOracleEncoder,
  decodeOracleValue,
  encodeOracleValue,
  resolveOracleRefs,
} = require("./format.cjs");

const jsonBoundary = (value) =>
  // oxlint-disable-next-line unicorn/prefer-structured-clone -- this deliberately simulates the artifact JSON boundary.
  JSON.parse(JSON.stringify(value));

const roundTrip = (value) =>
  decodeOracleValue(jsonBoundary(encodeOracleValue(value)));

void test("oracle encoding preserves undefined separately from null and absence", () => {
  const decoded = roundTrip({
    explicitUndefined: undefined,
    explicitNull: null,
    nested: [undefined, null],
  });
  assert.equal(Object.hasOwn(decoded, "explicitUndefined"), true);
  assert.equal(decoded.explicitUndefined, undefined);
  assert.equal(decoded.explicitNull, null);
  assert.equal(Object.hasOwn(decoded, "absent"), false);
  assert.equal(decoded.nested[0], undefined);
  assert.equal(decoded.nested[1], null);
});

void test("oracle encoding preserves Dates and non-finite numbers as typed values", () => {
  const decoded = roundTrip({
    date: new Date("2026-12-15T00:00:00.000Z"),
    infinity: Number.POSITIVE_INFINITY,
    nan: Number.NaN,
    invalidDate: new Date(Number.NaN),
  });
  assert.equal(Object.prototype.toString.call(decoded.date), "[object Date]");
  assert.equal(decoded.date.toISOString(), "2026-12-15T00:00:00.000Z");
  assert.equal(decoded.infinity, Number.POSITIVE_INFINITY);
  assert.ok(Number.isNaN(decoded.nan));
  assert.ok(Number.isNaN(decoded.invalidDate.getTime()));
});

void test("encoder factory is self-contained for renderer evaluation", () => {
  // oxlint-disable-next-line no-eval -- the capture installs exactly this function source in the renderer.
  const factory = eval(`(${createOracleEncoder.toString()})`);
  const encode = factory(ORACLE_TAG);
  const source = JSON.parse('{"__proto__":{"polluted":true}}');
  const encoded = jsonBoundary(encode(source));
  assert.equal(Object.hasOwn(encoded, "__proto__"), true);
  assert.deepEqual(encoded.__proto__, { polluted: true });
});

void test("decoder factory is self-contained for renderer evaluation", () => {
  // oxlint-disable-next-line no-eval -- the capture installs exactly this function source in the renderer.
  const factory = eval(`(${createOracleDecoder.toString()})`);
  const decode = factory(ORACLE_TAG);
  const source = {
    explicitUndefined: undefined,
    explicitNull: null,
    date: new Date("2026-12-15T00:00:00.000Z"),
  };
  const decoded = decode(jsonBoundary(encodeOracleValue(source)));
  assert.equal(Object.hasOwn(decoded, "explicitUndefined"), true);
  assert.equal(decoded.explicitUndefined, undefined);
  assert.equal(decoded.explicitNull, null);
  assert.equal(Object.prototype.toString.call(decoded.date), "[object Date]");
});

void test("oracle encoding preserves dangerous raw-json object keys as data", () => {
  const source = JSON.parse(
    '{"__proto__":{"polluted":true},"constructor":{"nested":1}}',
  );
  const decoded = roundTrip(source);
  assert.equal(Object.hasOwn(decoded, "__proto__"), true);
  assert.deepEqual(decoded.__proto__, { polluted: true });
  assert.deepEqual(decoded.constructor, { nested: 1 });
  assert.equal({}.polluted, undefined);
});

void test("oracle encoding escapes product objects that use the tag key", () => {
  const source = {
    [ORACLE_TAG]: "product-data",
    nested: { value: 1 },
  };
  const encoded = encodeOracleValue(source);
  assert.equal(encoded[ORACLE_TAG], "object");
  assert.deepEqual(roundTrip(source), source);
});

void test("oracle references resolve recursively against prior outputs", () => {
  const outputs = new Map([
    [
      "first",
      {
        output: {
          ids: ["newest", "older"],
          nextCursor: { value: 10, id: "newest" },
        },
      },
    ],
  ]);
  const resolved = resolveOracleRefs(
    {
      id: {
        $oracleRef: { scenario: "first", path: ["output", "ids", 1] },
      },
      cursor: {
        $oracleRef: { scenario: "first", path: ["output", "nextCursor"] },
      },
    },
    outputs,
  );
  assert.equal(resolved.ok, true);
  assert.deepEqual(resolved.value, {
    id: "older",
    cursor: { value: 10, id: "newest" },
  });
});

void test("oracle references fail instead of invoking with a fabricated value", () => {
  const resolved = resolveOracleRefs(
    { $oracleRef: { scenario: "missing", path: ["output"] } },
    new Map(),
  );
  assert.equal(resolved.ok, false);
  assert.match(resolved.reason, /missing/);
});
