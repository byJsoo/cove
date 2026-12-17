const assert = require("node:assert/strict");
const { test } = require("node:test");
const vm = require("node:vm");
const {
  benchInputSource,
  inputMetadata,
  parseBenchmarkInput,
} = require("./benchmark-input.cjs");

void test("parseBenchmarkInput defaults to the published trusted-input baseline", () => {
  assert.equal(parseBenchmarkInput([], {}), "trusted");
});

void test("parseBenchmarkInput accepts the environment and CLI untrusted control", () => {
  assert.equal(
    parseBenchmarkInput([], { POND_BENCH_INPUT: "untrusted" }),
    "untrusted",
  );
  assert.equal(
    parseBenchmarkInput(["--input=untrusted"], {
      POND_BENCH_INPUT: "trusted",
    }),
    "untrusted",
  );
  assert.equal(parseBenchmarkInput(["--input=trusted"], {}), "trusted");
});

void test("parseBenchmarkInput rejects invalid and repeated input modes", () => {
  assert.throws(
    () => parseBenchmarkInput([], { POND_BENCH_INPUT: "dom" }),
    /trusted or untrusted/,
  );
  assert.throws(() => parseBenchmarkInput(["--input"], {}), /--input=trusted/);
  assert.throws(
    () => parseBenchmarkInput(["--input=trusted", "--input=untrusted"], {}),
    /passed twice/,
  );
});

void test("inputMetadata discloses the input implementation", () => {
  assert.deepEqual(inputMetadata("trusted"), {
    mode: "trusted",
    trusted: true,
    method:
      "trusted Electron webContents.sendInputEvent mouse/keyboard/wheel input",
    implementation: "Electron main-process webContents.sendInputEvent",
  });
  const untrusted = inputMetadata("untrusted");
  assert.equal(untrusted.mode, "untrusted");
  assert.equal(untrusted.trusted, false);
  assert.match(untrusted.method, /untrusted DOM/);
  assert.match(untrusted.implementation, /bench-input\.js/);
});

void test("the shared renderer input script parses and exposes its marker API", () => {
  const source = benchInputSource();
  const script = new vm.Script(source, { filename: "bench-input.js" });
  const context = vm.createContext({ window: {} });
  script.runInContext(context);
  const api = context.window.__pondBenchInput;
  assert.ok(api);
  assert.equal(api.inputMode, "untrusted");
  assert.match(api.inputMethod, /programmatic scrollTop/);
  assert.equal(api.inputMethod, inputMetadata("untrusted").method);
  for (const name of [
    "browseGrid",
    "browseGridWithTelemetry",
    "previewCards",
    "observeFirstCard",
    "waitForSelector",
    "startInputProbe",
    "startFrameStats",
    "thumbnailReport",
    "findGridScroller",
    "dispatchBenchWheel",
  ]) {
    assert.match(
      Object.prototype.toString.call(api[name]),
      /^\[object (?:Async)?Function\]$/,
    );
  }
});
