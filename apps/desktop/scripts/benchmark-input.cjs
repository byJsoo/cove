const { readFileSync } = require("node:fs");
const nodePath = require("node:path");

const INPUT_MODES = new Set(["trusted", "untrusted"]);
const INPUT_METHODS = {
  trusted:
    "trusted Electron webContents.sendInputEvent mouse/keyboard/wheel input",
  untrusted:
    "untrusted DOM mouse/keyboard/wheel events plus programmatic scrollTop movement",
};

function inputOption(argv) {
  const matches = argv.filter((arg) => arg.startsWith("--input="));
  if (matches.length > 1) {
    throw new Error("--input was passed twice");
  }
  if (argv.includes("--input")) {
    throw new Error("--input must use --input=trusted or --input=untrusted");
  }
  return matches[0]?.slice("--input=".length) ?? null;
}

function parseBenchmarkInput(argv = [], env = {}) {
  const mode = inputOption(argv) ?? env.POND_BENCH_INPUT ?? "trusted";
  if (!INPUT_MODES.has(mode)) {
    throw new Error(`input mode must be trusted or untrusted, got ${mode}`);
  }
  return mode;
}

function inputMetadata(mode) {
  return {
    mode,
    trusted: mode === "trusted",
    method: INPUT_METHODS[mode],
    implementation:
      mode === "trusted"
        ? "Electron main-process webContents.sendInputEvent"
        : "shared renderer script apps/desktop/scripts/bench-input.js evaluated with executeJavaScript",
  };
}

function benchInputSource() {
  return readFileSync(nodePath.join(__dirname, "bench-input.js"), "utf8");
}

module.exports = {
  benchInputSource,
  inputMetadata,
  parseBenchmarkInput,
};
