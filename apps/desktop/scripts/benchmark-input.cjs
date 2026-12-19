const { readFileSync } = require("node:fs");
const nodePath = require("node:path");

const INPUT_MODES = new Set(["trusted", "untrusted", "xtest", "agent-screen"]);
const BROWSE_PATTERNS = new Set(["stress", "realistic"]);
const INTERACTIVE_MEASURED_KEY_SCHEDULE = [
  { atMs: 2200, key: "Enter" },
  { atMs: 5000, key: "ArrowRight" },
  { atMs: 8500, key: "ArrowRight" },
  { atMs: 13_000, key: "Escape" },
];
const TRUSTED_KEY_CODES = {
  ArrowLeft: "Left",
  ArrowRight: "Right",
  ArrowUp: "Up",
  ArrowDown: "Down",
};
const INPUT_METHODS = {
  trusted:
    "trusted Electron webContents.sendInputEvent mouse/keyboard/wheel input",
  untrusted:
    "untrusted DOM mouse/keyboard/wheel events plus programmatic scrollTop movement",
  xtest:
    "OS-level XTest pointer, keyboard, and wheel input observed as trusted by the renderer",
  "agent-screen":
    "process-targeted Agent Screen wheel input on an isolated virtual display",
};

function trustedKeyCode(key) {
  return TRUSTED_KEY_CODES[key] ?? key;
}

function inputOption(argv) {
  const matches = argv.filter((arg) => arg.startsWith("--input="));
  if (matches.length > 1) {
    throw new Error("--input was passed twice");
  }
  if (argv.includes("--input")) {
    throw new Error(
      "--input must use --input=trusted, --input=untrusted, --input=xtest, or --input=agent-screen",
    );
  }
  return matches[0]?.slice("--input=".length) ?? null;
}

function parseBenchmarkInput(argv = [], env = {}) {
  const mode = inputOption(argv) ?? env.POND_BENCH_INPUT ?? "trusted";
  if (!INPUT_MODES.has(mode)) {
    throw new Error(
      `input mode must be trusted, untrusted, xtest, or agent-screen, got ${mode}`,
    );
  }
  return mode;
}

function browsePatternOption(argv) {
  const matches = argv.filter((arg) => arg.startsWith("--browse-pattern="));
  if (matches.length > 1) {
    throw new Error("--browse-pattern was passed twice");
  }
  if (argv.includes("--browse-pattern")) {
    throw new Error(
      "--browse-pattern must use --browse-pattern=stress or --browse-pattern=realistic",
    );
  }
  return matches[0]?.slice("--browse-pattern=".length) ?? null;
}

function parseBrowsePattern(argv = [], env = {}) {
  const pattern =
    browsePatternOption(argv) ?? env.POND_BENCH_BROWSE_PATTERN ?? "stress";
  if (!BROWSE_PATTERNS.has(pattern)) {
    throw new Error(
      `browse pattern must be stress or realistic, got ${pattern}`,
    );
  }
  return pattern;
}

function interactiveOption(argv) {
  const matches = argv.filter(
    (arg) => arg === "--interactive" || arg.startsWith("--interactive="),
  );
  if (matches.length > 1) {
    throw new Error("--interactive was passed twice");
  }
  if (
    argv.some(
      (arg) => arg.startsWith("--interactive") && !matches.includes(arg),
    )
  ) {
    throw new Error(
      "--interactive must use --interactive, --interactive=true, or --interactive=false",
    );
  }
  return matches[0] ?? null;
}

function parseBooleanOption(value, name) {
  if (["1", "true", "yes"].includes(value)) return true;
  if (["0", "false", "no"].includes(value)) return false;
  throw new Error(`${name} must be true or false, got ${value}`);
}

function parseInteractive(argv = [], env = {}) {
  const option = interactiveOption(argv);
  if (option === "--interactive") return true;
  if (option?.startsWith("--interactive=")) {
    return parseBooleanOption(
      option.slice("--interactive=".length).toLowerCase(),
      "--interactive",
    );
  }
  const value = env.POND_BENCH_INTERACTIVE;
  if (value === undefined) return false;
  return parseBooleanOption(value.toLowerCase(), "POND_BENCH_INTERACTIVE");
}

function realisticDose(windowMs, burstMs, pauseMs, eventIntervalMs) {
  const cycleMs = burstMs + pauseMs;
  let steps = 0;
  let positive = 0;
  let negative = 0;
  for (let burstStart = 0; burstStart < windowMs; burstStart += cycleMs) {
    const burstIndex = Math.floor(burstStart / cycleMs);
    const activeMs = Math.min(burstMs, windowMs - burstStart);
    if (activeMs <= 0) continue;
    const count = Math.floor(activeMs / eventIntervalMs) + 1;
    steps += count;
    if (burstIndex % 3 === 2) negative -= count * 120;
    else positive += count * 120;
  }
  return {
    steps,
    positive,
    negative,
    total: positive + negative,
    absTotal: positive - negative,
  };
}

function browsePatternMetadata(pattern) {
  if (pattern === "realistic") {
    return {
      pattern,
      description:
        "burst-skimming control: 1.2-second wheel bursts separated by 0.9-second rendering pauses",
      burstMs: 1200,
      pauseMs: 900,
      eventIntervalMs: 32,
    };
  }
  return {
    pattern,
    description:
      "sustained high-velocity stress scroll with wheel input every 16 ms",
    eventIntervalMs: 16,
  };
}

function inputMetadata(mode, agentBackend = "control") {
  return {
    mode,
    trusted: mode !== "untrusted",
    method: INPUT_METHODS[mode],
    implementation:
      mode === "trusted"
        ? "Electron main-process webContents.sendInputEvent"
        : mode === "xtest"
          ? "xdotool or Python ctypes XTest OS input with shared renderer telemetry"
          : mode === "agent-screen"
            ? agentBackend === "direct"
              ? "direct process-targeted CoreGraphics/SkyLight input with shared renderer telemetry"
              : "Agent Screen control socket input with shared renderer telemetry"
            : "shared renderer script apps/desktop/scripts/bench-input.js evaluated with executeJavaScript",
  };
}

function interactiveResizeSchedule(width, height) {
  return [
    {
      atMs: 3500,
      width: Math.round((width * 5) / 6),
      height: Math.round((height * 9) / 10),
    },
    { atMs: 7000, width, height },
    {
      atMs: 10_500,
      width: Math.round((width * 55) / 72),
      height: Math.round((height * 17) / 20),
    },
    { atMs: 13_500, width, height },
  ];
}

function interactionMetadata(enabled, windowSize = {}) {
  if (!enabled) return { enabled: false };
  return {
    enabled: true,
    description:
      "interactive slice: click selection, details open/close, product keyboard navigation, realistic scrolling, and timed viewport resizes",
    productAdaptation:
      "Electron uses horizontal Save-viewer stepping for the two keyboard-navigation inputs because plain ArrowDown does not navigate image Saves; the native spike uses spatial Right/Down navigation",
    prelude: {
      selectionClicks: 2,
      keyboardNavigationEvents: 2,
      detailsOpenCloseCycles: 1,
      navigationKeys: ["ArrowRight", "ArrowRight"],
    },
    measuredKeySchedule: INTERACTIVE_MEASURED_KEY_SCHEDULE,
    resizeSchedule:
      windowSize.width && windowSize.height
        ? interactiveResizeSchedule(windowSize.width, windowSize.height)
        : [],
  };
}

function interactiveWarnings(detail = {}) {
  const warnings = [];
  const prelude = detail.interactivePrelude;
  if (!prelude) {
    warnings.push("interactive prelude telemetry is missing");
  } else {
    if (prelude.selectionClicks !== 2) {
      warnings.push(
        "interactive prelude did not deliver the two selection clicks",
      );
    }
    if (prelude.keyboardNavigationEvents !== 2) {
      warnings.push(
        "interactive prelude did not deliver two keyboard-navigation inputs",
      );
    }
    if (prelude.detailsOpenCloseCycles !== 1) {
      warnings.push(
        "interactive prelude did not complete one details open/close cycle",
      );
    }
  }
  if (
    (detail.interactiveKeyEvents ?? []).length !==
    INTERACTIVE_MEASURED_KEY_SCHEDULE.length
  ) {
    warnings.push("measured interactive keyboard schedule did not complete");
  }
  const probe = detail.interaction;
  if (!probe) {
    warnings.push("interactive effect telemetry is missing");
  } else {
    if ((probe.selectionEvents ?? 0) < 2) {
      warnings.push("interactive click selection was not observed");
    }
    if ((probe.selectionChanges ?? 0) < 1) {
      warnings.push(
        "interactive click selection did not change the grid selection",
      );
    }
    if ((probe.keyboardSelectionEvents ?? 0) < 4) {
      warnings.push("interactive keyboard navigation was not observed");
    }
    if ((probe.detailsOpened ?? 0) < 2 || (probe.detailsClosed ?? 0) < 2) {
      warnings.push("details open/close cycles were not observed");
    }
    if (probe.detailsOpenAtEnd) {
      warnings.push(
        "details were still open when the interactive measurement ended",
      );
    }
  }
  const resizeEvents = detail.resizeEvents ?? [];
  if (resizeEvents.length !== 4) {
    warnings.push("interactive resize schedule did not complete");
  } else if (!resizeEvents.every((event) => event.settled)) {
    warnings.push("one or more interactive resize steps did not settle");
  }
  const keydowns = detail.inputProbe?.events?.keydown ?? 0;
  if (keydowns < INTERACTIVE_MEASURED_KEY_SCHEDULE.length) {
    warnings.push(
      "measured interactive keyboard input did not reach the renderer probe",
    );
  }
  return warnings;
}

function browsingInputWarnings(detail = {}, options = {}) {
  const warnings = [];
  const windowMs = options.windowMs ?? null;
  const expectedTrusted = options.expectedTrusted ?? null;
  if (Number.isInteger(windowMs) && Number.isInteger(detail.steps)) {
    const expectedSteps = Number.isInteger(detail.expectedSteps)
      ? detail.expectedSteps
      : Math.floor(windowMs / 16) + 1;
    if (Math.abs(detail.steps - expectedSteps) > 2) {
      warnings.push(
        `browsing input delivered ${detail.steps} wheel steps instead of the controlled ${expectedSteps}`,
      );
    }
  }
  const externallyDriven = Boolean(detail.xtest || detail.agentScreen);
  const agentInput = detail.agentScreen?.input;
  if (agentInput) {
    if (
      agentInput.meanLatenessMs > 5 ||
      agentInput.p95LatenessMs > 10 ||
      agentInput.maxLatenessMs > 30 ||
      agentInput.meanAckLatenessMs > 5 ||
      agentInput.p95AckLatenessMs > 10 ||
      agentInput.maxAckLatenessMs > 30
    ) {
      warnings.push("Agent Screen input timing distribution was too loose");
    }
  }
  if (
    !externallyDriven &&
    Number.isInteger(detail.steps) &&
    detail.events !== detail.steps
  ) {
    warnings.push(
      `browsing input delivered ${detail.events ?? "unknown"} wheel events across ${detail.steps} steps`,
    );
  }
  const xtestInput = detail.xtest?.input;
  if (xtestInput) {
    if (
      (xtestInput.meanLatenessMs ?? 0) > 5 ||
      (xtestInput.p95LatenessMs ?? 0) > 10 ||
      (xtestInput.maxLatenessMs ?? 0) > 30
    ) {
      warnings.push("XTest input timing distribution was too loose");
    }
  }
  const probe = detail.inputProbe;
  if (!probe) {
    warnings.push("browsing input-probe telemetry is missing");
  } else {
    if (externallyDriven && (probe.events?.wheel ?? 0) === 0) {
      warnings.push(
        "OS-level browsing input produced no renderer wheel events",
      );
    }
    if (
      Number.isInteger(detail.events) &&
      probe.events?.wheel !== detail.events
    ) {
      warnings.push(
        `input probe observed ${probe.events?.wheel ?? "unknown"} wheel events while the benchmark delivered ${detail.events}`,
      );
    }
    if (expectedTrusted !== null && Number.isInteger(detail.events)) {
      const trustedExpected = expectedTrusted ? detail.events : 0;
      const untrustedExpected = expectedTrusted ? 0 : detail.events;
      if (probe.trusted?.wheel !== trustedExpected) {
        warnings.push(
          `input probe observed ${probe.trusted?.wheel ?? "unknown"} trusted wheel events instead of ${trustedExpected}`,
        );
      }
      if (probe.untrusted?.wheel !== untrustedExpected) {
        warnings.push(
          `input probe observed ${probe.untrusted?.wheel ?? "unknown"} untrusted wheel events instead of ${untrustedExpected}`,
        );
      }
    }
  }
  if ((detail.frameStats?.count ?? 0) < 2) {
    warnings.push(
      "frame telemetry observed fewer than two frame intervals, so renderer frame behavior cannot be compared",
    );
  }
  if ((detail.maximum ?? 0) > 0 && (detail.scrollMovement ?? 0) === 0) {
    warnings.push(
      "the grid was scrollable but the browsing input produced no commanded scroll movement",
    );
  }
  if (detail.paginationWarmup?.complete === false) {
    warnings.push("grid pagination did not finish warming before browsing");
  }
  if (detail.geometry?.stable === false) {
    warnings.push(
      "grid geometry and rendered-card image state did not stabilize before browsing",
    );
  }
  if (
    Number.isFinite(detail.maximum) &&
    Number.isFinite(detail.finalMaximum) &&
    detail.maximum !== detail.finalMaximum
  ) {
    warnings.push(
      `grid scroll geometry changed during browsing (${detail.maximum}px maximum before, ${detail.finalMaximum}px after)`,
    );
  }
  const validationEndTop =
    externallyDriven && Number.isFinite(detail.scrollSettle?.endTop)
      ? detail.scrollSettle.endTop
      : detail.endTop;
  if (
    externallyDriven &&
    detail.scrollSettle &&
    detail.scrollSettle.stable === false
  ) {
    warnings.push("scrolling did not settle after the browsing input ended");
  }
  if (
    !options.interactive &&
    Number.isFinite(detail.expectedEndTop) &&
    Number.isFinite(validationEndTop) &&
    Math.abs(validationEndTop - detail.expectedEndTop) > 1
  ) {
    warnings.push(
      `browsing ended at scrollTop ${validationEndTop} instead of the commanded ${detail.expectedEndTop}`,
    );
  }
  if (options.browsePattern === "realistic" && Number.isInteger(windowMs)) {
    const expectedDose = realisticDose(
      windowMs,
      options.burstMs ?? 1200,
      options.pauseMs ?? 900,
      options.eventIntervalMs ?? 32,
    );
    const observedDose = detail.inputProbe?.deltaY;
    if (!observedDose) {
      warnings.push("realistic browsing input dose telemetry is missing");
    } else if (
      observedDose.total !== expectedDose.total ||
      observedDose.positive !== expectedDose.positive ||
      observedDose.negative !== expectedDose.negative ||
      observedDose.absTotal !== expectedDose.absTotal
    ) {
      warnings.push(
        `realistic browsing input dose was net ${observedDose.total}, positive ${observedDose.positive}, negative ${observedDose.negative}, absolute ${observedDose.absTotal} instead of net ${expectedDose.total}, positive ${expectedDose.positive}, negative ${expectedDose.negative}, absolute ${expectedDose.absTotal}`,
      );
    }
  }
  if ((detail.thumbnails?.cards ?? 0) === 0) {
    warnings.push("thumbnail telemetry observed no rendered Library cards");
  }
  if (options.interactive) warnings.push(...interactiveWarnings(detail));
  return warnings;
}

function benchInputSource() {
  return readFileSync(nodePath.join(__dirname, "bench-input.js"), "utf8");
}

module.exports = {
  benchInputSource,
  browsePatternMetadata,
  browsingInputWarnings,
  realisticDose,
  inputMetadata,
  interactionMetadata,
  interactiveResizeSchedule,
  parseBenchmarkInput,
  parseBrowsePattern,
  parseInteractive,
  trustedKeyCode,
};
