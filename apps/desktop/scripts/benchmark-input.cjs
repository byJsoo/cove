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
const INTERACTIVE_PRELUDE_KEY_SEQUENCE = ["ArrowRight", "ArrowRight", "Escape"];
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
      navigationKeys: INTERACTIVE_PRELUDE_KEY_SEQUENCE.slice(0, 2),
    },
    measuredKeySchedule: INTERACTIVE_MEASURED_KEY_SCHEDULE,
    resizeSchedule:
      windowSize.width && windowSize.height
        ? interactiveResizeSchedule(windowSize.width, windowSize.height)
        : [],
  };
}

function finiteMs(value) {
  return Number.isFinite(value) ? value : null;
}

function roundLatencyMs(value) {
  return Number.isFinite(value) ? Math.round(value * 100) / 100 : null;
}

function latencyDistribution(values) {
  const finite = values.filter((value) => Number.isFinite(value));
  if (finite.length === 0) {
    return { count: 0, meanMs: null, p95Ms: null, maxMs: null, minMs: null };
  }
  const ordered = [...finite].sort((left, right) => left - right);
  const rank = Math.min(
    ordered.length - 1,
    Math.max(0, Math.ceil((95 / 100) * ordered.length) - 1),
  );
  const mean = finite.reduce((sum, value) => sum + value, 0) / finite.length;
  return {
    count: finite.length,
    meanMs: roundLatencyMs(mean),
    p95Ms: roundLatencyMs(ordered[rank]),
    maxMs: roundLatencyMs(ordered.at(-1)),
    minMs: roundLatencyMs(ordered[0]),
  };
}

function eventEpochMs(event) {
  return finiteMs(event?.epochMs);
}

function injectedInteractiveInputs(detail) {
  const resizeInputs = (detail.resizeEvents ?? []).map((event) => ({
    ...event,
    action: "resize",
  }));
  return [
    ...(detail.interactivePrelude?.events ?? []),
    ...(detail.interactiveKeyEvents ?? []),
    ...resizeInputs,
  ]
    .flatMap((event, sequence) => {
      const epochMs = eventEpochMs(event);
      return Number.isFinite(epochMs) ? [{ ...event, sequence, epochMs }] : [];
    })
    .sort(
      (left, right) =>
        left.epochMs - right.epochMs || left.sequence - right.sequence,
    );
}

function latencyEffectActions(input) {
  if (input.action === "click") return ["selection"];
  if (input.action === "doubleClick") return ["detailsOpen"];
  if (input.action === "resize") return ["windowResize"];
  if (input.action !== "key") return [];
  if (input.key === "Enter") return ["detailsOpen"];
  if (input.key === "Escape") return ["detailsClose"];
  if (/^Arrow/.test(input.key ?? "")) {
    return ["keyboardSelection", "keyboardDetailsNavigation"];
  }
  return [];
}

function rendererInputMatches(rendererInput, input) {
  if (input.action === "key") {
    return rendererInput.type === "keydown" && rendererInput.key === input.key;
  }
  if (input.action === "click" || input.action === "doubleClick") {
    return rendererInput.type === "click";
  }
  if (input.action === "resize") return rendererInput.type === "resize";
  return false;
}

function findRendererInput(rendererInputs, used, input) {
  for (let index = 0; index < rendererInputs.length; index += 1) {
    if (used.has(index)) continue;
    const candidate = rendererInputs[index];
    const receivedAt = finiteMs(candidate.receivedEpochMs);
    if (!Number.isFinite(receivedAt)) continue;
    if (receivedAt < input.epochMs - 50 || receivedAt > input.epochMs + 2000) {
      continue;
    }
    if (!rendererInputMatches(candidate, input)) continue;
    used.add(index);
    return candidate;
  }
  return null;
}

function findLatencyEffect(effects, used, input) {
  const actions = latencyEffectActions(input);
  if (actions.length === 0) return null;
  for (let index = 0; index < effects.length; index += 1) {
    if (used.has(index)) continue;
    const candidate = effects[index];
    if (!actions.includes(candidate.action)) continue;
    const observedAt = finiteMs(candidate.observedEpochMs);
    if (!Number.isFinite(observedAt)) continue;
    if (observedAt < input.epochMs - 30 || observedAt > input.epochMs + 1500) {
      continue;
    }
    used.add(index);
    return candidate;
  }
  return null;
}

function rendererObservedEpochMs(entry, timeOrigin) {
  if (Number.isFinite(entry?.epochMs)) return entry.epochMs;
  if (Number.isFinite(timeOrigin) && Number.isFinite(entry?.timeStamp)) {
    return timeOrigin + entry.timeStamp;
  }
  return null;
}

function scrollLatencyReport(detail) {
  const firstPost = (detail.xtest?.input?.events ?? []).find((event) =>
    Number.isFinite(event.epochMs),
  );
  const firstInputEpochMs =
    finiteMs(firstPost?.epochMs) ?? finiteMs(detail.firstInputEpochMs);
  const wheelTiming = detail.inputProbe?.wheelTiming ?? [];
  const firstWheel =
    wheelTiming.find((event) => event.trusted) ?? wheelTiming[0] ?? null;
  const firstScroll = detail.inputProbe?.firstScrollMovement ?? null;
  const timeOrigin = finiteMs(detail.inputProbe?.timeOrigin);
  const wheelEventEpochMs = rendererObservedEpochMs(firstWheel, timeOrigin);
  const wheelReceivedEpochMs = finiteMs(firstWheel?.receivedEpochMs);
  const scrollReceivedEpochMs = finiteMs(firstScroll?.receivedEpochMs);
  const scrollFrameCallbackEpochMs = finiteMs(
    firstScroll?.frameCallbackEpochMs,
  );
  const scrollNextFrameCallbackEpochMs = finiteMs(
    firstScroll?.nextFrameCallbackEpochMs,
  );
  const report = {
    complete: false,
    firstInputEpochMs,
    wheelEventEpochMs,
    wheelReceivedEpochMs,
    scrollReceivedEpochMs,
    scrollFrameCallbackEpochMs,
    scrollNextFrameCallbackEpochMs,
    inputToRendererMs:
      firstInputEpochMs !== null && wheelReceivedEpochMs !== null
        ? roundLatencyMs(wheelReceivedEpochMs - firstInputEpochMs)
        : null,
    wheelEventAgeMs:
      wheelEventEpochMs !== null && wheelReceivedEpochMs !== null
        ? roundLatencyMs(wheelReceivedEpochMs - wheelEventEpochMs)
        : null,
    inputToScrollEventMs:
      firstInputEpochMs !== null && scrollReceivedEpochMs !== null
        ? roundLatencyMs(scrollReceivedEpochMs - firstInputEpochMs)
        : null,
    inputToScrollFrameCallbackMs:
      firstInputEpochMs !== null && scrollFrameCallbackEpochMs !== null
        ? roundLatencyMs(scrollFrameCallbackEpochMs - firstInputEpochMs)
        : null,
    inputToScrollNextFrameCallbackMs:
      firstInputEpochMs !== null && scrollNextFrameCallbackEpochMs !== null
        ? roundLatencyMs(scrollNextFrameCallbackEpochMs - firstInputEpochMs)
        : null,
    scrollEventToFrameCallbackMs:
      scrollReceivedEpochMs !== null && scrollFrameCallbackEpochMs !== null
        ? roundLatencyMs(scrollFrameCallbackEpochMs - scrollReceivedEpochMs)
        : null,
    scrollEventToNextFrameCallbackMs:
      scrollReceivedEpochMs !== null && scrollNextFrameCallbackEpochMs !== null
        ? roundLatencyMs(scrollNextFrameCallbackEpochMs - scrollReceivedEpochMs)
        : null,
  };
  report.complete = Number.isFinite(report.inputToScrollNextFrameCallbackMs);
  return report;
}

function latencyGroups(events, field) {
  const grouped = {};
  for (const event of events) {
    if (!event.effectAction) continue;
    const key = `${event.action}${event.key ? `:${event.key}` : ""}->${event.effectAction}`;
    grouped[key] ??= [];
    grouped[key].push(event[field]);
  }
  return Object.fromEntries(
    Object.entries(grouped).map(([key, values]) => [
      key,
      latencyDistribution(values),
    ]),
  );
}

function interactionLatencyReport(detail = {}) {
  const inputs = injectedInteractiveInputs(detail);
  const rendererInputs = [...(detail.interaction?.inputEvents ?? [])]
    .filter((event) => Number.isFinite(event.receivedEpochMs))
    .sort((left, right) => left.receivedEpochMs - right.receivedEpochMs);
  const effects = [...(detail.interaction?.log ?? [])]
    .filter((event) => Number.isFinite(event.observedEpochMs))
    .sort((left, right) => left.observedEpochMs - right.observedEpochMs);
  const usedRendererInputs = new Set();
  const usedEffects = new Set();
  const events = inputs.map((input) => {
    const rendererInput = findRendererInput(
      rendererInputs,
      usedRendererInputs,
      input,
    );
    const effect = findLatencyEffect(effects, usedEffects, input);
    const inputEpochMs = input.epochMs;
    const rendererEventEpochMs = finiteMs(rendererInput?.epochMs);
    const rendererReceivedEpochMs = finiteMs(rendererInput?.receivedEpochMs);
    const effectObservedEpochMs = finiteMs(effect?.observedEpochMs);
    const effectFrameCallbackEpochMs = finiteMs(effect?.frameCallbackEpochMs);
    const effectNextFrameCallbackEpochMs = finiteMs(
      effect?.nextFrameCallbackEpochMs,
    );
    return {
      action: input.action,
      key: input.key ?? null,
      scheduledOffsetMs: input.scheduledOffsetMs ?? null,
      inputEpochMs,
      effectAction: effect?.action ?? null,
      rendererEventEpochMs,
      rendererReceivedEpochMs,
      effectObservedEpochMs,
      effectFrameCallbackEpochMs,
      effectNextFrameCallbackEpochMs,
      inputToRendererMs:
        rendererReceivedEpochMs !== null
          ? roundLatencyMs(rendererReceivedEpochMs - inputEpochMs)
          : null,
      rendererEventAgeMs:
        rendererEventEpochMs !== null && rendererReceivedEpochMs !== null
          ? roundLatencyMs(rendererReceivedEpochMs - rendererEventEpochMs)
          : null,
      inputToEffectMs:
        effectObservedEpochMs !== null
          ? roundLatencyMs(effectObservedEpochMs - inputEpochMs)
          : null,
      rendererToEffectMs:
        rendererReceivedEpochMs !== null && effectObservedEpochMs !== null
          ? roundLatencyMs(effectObservedEpochMs - rendererReceivedEpochMs)
          : null,
      inputToFrameCallbackMs:
        effectFrameCallbackEpochMs !== null
          ? roundLatencyMs(effectFrameCallbackEpochMs - inputEpochMs)
          : null,
      inputToNextFrameCallbackMs:
        effectNextFrameCallbackEpochMs !== null
          ? roundLatencyMs(effectNextFrameCallbackEpochMs - inputEpochMs)
          : null,
      effectToFrameCallbackMs:
        effectObservedEpochMs !== null && effectFrameCallbackEpochMs !== null
          ? roundLatencyMs(effectFrameCallbackEpochMs - effectObservedEpochMs)
          : null,
      effectToNextFrameCallbackMs:
        effectObservedEpochMs !== null &&
        effectNextFrameCallbackEpochMs !== null
          ? roundLatencyMs(
              effectNextFrameCallbackEpochMs - effectObservedEpochMs,
            )
          : null,
    };
  });
  const unmatchedInputs = events.flatMap((event) => {
    const missing = [];
    if (!Number.isFinite(event.rendererReceivedEpochMs))
      missing.push("renderer input");
    if (!event.effectAction) missing.push("visual effect");
    return missing.length
      ? [{ action: event.action, key: event.key, missing }]
      : [];
  });
  const inputToFrameEvents = events.filter((event) =>
    Number.isFinite(event.inputToNextFrameCallbackMs),
  );
  return {
    implementation:
      "renderer mutation/scroll/resize observation bracketed by requestAnimationFrame pre-paint callbacks; the following callback is a conservative rendered-frame proxy, not display input-to-photon latency",
    totalInputs: inputs.length,
    count: inputToFrameEvents.length,
    rendererInputCount: events.filter((event) =>
      Number.isFinite(event.rendererReceivedEpochMs),
    ).length,
    unmatchedInputs,
    inputToRendererMs: latencyDistribution(
      events.map((event) => event.inputToRendererMs),
    ),
    rendererEventAgeMs: latencyDistribution(
      events.map((event) => event.rendererEventAgeMs),
    ),
    inputToEffectMs: latencyDistribution(
      events.map((event) => event.inputToEffectMs),
    ),
    rendererToEffectMs: latencyDistribution(
      events.map((event) => event.rendererToEffectMs),
    ),
    inputToFrameCallbackMs: latencyDistribution(
      events.map((event) => event.inputToFrameCallbackMs),
    ),
    inputToNextFrameCallbackMs: latencyDistribution(
      events.map((event) => event.inputToNextFrameCallbackMs),
    ),
    effectToFrameCallbackMs: latencyDistribution(
      events.map((event) => event.effectToFrameCallbackMs),
    ),
    effectToNextFrameCallbackMs: latencyDistribution(
      events.map((event) => event.effectToNextFrameCallbackMs),
    ),
    byEffect: latencyGroups(events, "inputToNextFrameCallbackMs"),
    scroll: scrollLatencyReport(detail),
    events,
  };
}

function expectedInteractiveKeySequence() {
  return [
    ...INTERACTIVE_PRELUDE_KEY_SEQUENCE,
    ...INTERACTIVE_MEASURED_KEY_SCHEDULE.map((step) => step.key),
  ];
}

function expectedKeyEventPairs(keys) {
  return keys.flatMap((key) => [
    { type: "keydown", key },
    { type: "keyup", key },
  ]);
}

function keyEventLabel(event) {
  return `${event.type}:${event.key ?? "unknown"}`;
}

function keyEventDescription(event) {
  const trust =
    event.trusted === true
      ? "trusted"
      : event.trusted === false
        ? "untrusted"
        : "unknown trust";
  const surface = event.focus?.activeSurface ?? "unknown focus";
  return `${keyEventLabel(event)} (${trust}, ${surface})`;
}

function keySequenceDescription(events, limit = 8) {
  if (events.length === 0) return "none";
  const shown = events.slice(0, limit).map(keyEventLabel).join(", ");
  return events.length > limit
    ? `${shown}, +${events.length - limit} more`
    : shown;
}

function keySequenceMatches(events, keys) {
  const expected = expectedKeyEventPairs(keys);
  return (
    events.length === expected.length &&
    expected.every(
      (expectedEvent, index) =>
        events[index]?.type === expectedEvent.type &&
        events[index]?.key === expectedEvent.key,
    )
  );
}

function keyboardSurfaceOwnsKey(surface, detailsOpen) {
  if (detailsOpen) {
    return ["details", "collection", "body", "quick-preview", "inbox"].includes(
      surface,
    );
  }
  return surface === "collection";
}

function keyboardFocusOwnsKey(focus) {
  if (!focus) return false;
  const detailsOpen = Boolean(focus.detailsOpen);
  return (
    keyboardSurfaceOwnsKey(focus.activeSurface, detailsOpen) &&
    keyboardSurfaceOwnsKey(focus.targetSurface, detailsOpen)
  );
}

function keyEventsOnly(events) {
  return (events ?? []).filter(
    (event) => event.type === "keydown" || event.type === "keyup",
  );
}

function measuredInputContaminationWarnings(detail, interactive) {
  const warnings = [];
  const probe = detail.inputProbe;
  if (!probe) return warnings;
  const mouseEvents = probe.mouseButtonEvents;
  if (!Array.isArray(mouseEvents)) {
    warnings.push("mouse input contamination telemetry is missing");
  } else if (mouseEvents.length > 0) {
    const shown = mouseEvents
      .slice(0, 3)
      .map(
        (event) =>
          `${event.type} (${event.trusted ? "trusted" : "untrusted"}, ${event.targetSurface ?? "unknown surface"})`,
      )
      .join(", ");
    warnings.push(
      `measured browsing observed unexpected mouse button input: ${shown}`,
    );
  }
  if (interactive) return warnings;
  const keyEvents = probe.keyEvents;
  if (!Array.isArray(keyEvents)) {
    warnings.push("keyboard input contamination telemetry is missing");
  } else if (keyEvents.length > 0) {
    warnings.push(
      `measured browsing observed unexpected keyboard input: ${keyEvents
        .slice(0, 3)
        .map(keyEventDescription)
        .join(", ")}`,
    );
  }
  return warnings;
}

function interactiveKeyboardContaminationWarnings(detail) {
  const warnings = [];
  const inputEvents = detail.interaction?.inputEvents;
  if (!Array.isArray(inputEvents)) {
    warnings.push("interactive keyboard contamination telemetry is missing");
    return warnings;
  }
  const keyEvents = keyEventsOnly(inputEvents);
  const expectedKeys = expectedInteractiveKeySequence();
  if (!keySequenceMatches(keyEvents, expectedKeys)) {
    warnings.push(
      `interactive keyboard sequence was ${keySequenceDescription(keyEvents)} instead of ${keySequenceDescription(expectedKeyEventPairs(expectedKeys))}`,
    );
  }
  const keydowns = keyEvents.filter((event) => event.type === "keydown");
  if (
    keydowns.some((event) => event.trusted !== true && event.trusted !== false)
  ) {
    warnings.push("interactive keyboard trust telemetry is incomplete");
  }
  const untrusted = keyEvents.filter((event) => event.trusted === false);
  if (untrusted.length > 0) {
    warnings.push(
      `interactive keyboard input included untrusted key events: ${untrusted
        .slice(0, 3)
        .map(keyEventDescription)
        .join(", ")}`,
    );
  }
  if (keydowns.some((event) => !event.focus)) {
    warnings.push("interactive keyboard focus telemetry is incomplete");
  }
  const wrongSurface = keydowns.filter(
    (event) => event.focus && !keyboardFocusOwnsKey(event.focus),
  );
  if (wrongSurface.length > 0) {
    warnings.push(
      `interactive keyboard input reached a surface that did not own the key: ${wrongSurface
        .slice(0, 3)
        .map(keyEventDescription)
        .join(", ")}`,
    );
  }
  return warnings;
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
  const latency = detail.interactionLatency;
  if (!latency) {
    warnings.push(
      "interactive input-to-rendered-frame latency telemetry is missing",
    );
  } else {
    const expectedLatencyInputs =
      5 + INTERACTIVE_MEASURED_KEY_SCHEDULE.length + resizeEvents.length;
    if (latency.totalInputs !== expectedLatencyInputs) {
      warnings.push("interactive latency input epoch telemetry is incomplete");
    }
    if (
      latency.count !== expectedLatencyInputs ||
      latency.rendererInputCount !== expectedLatencyInputs
    ) {
      warnings.push(
        "interactive input-to-rendered-frame latency matching is incomplete",
      );
    }
    if (!latency.scroll?.complete) {
      warnings.push(
        "scrolling input-to-rendered-frame latency telemetry is incomplete",
      );
    }
  }
  warnings.push(...interactiveKeyboardContaminationWarnings(detail));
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
  const warmup = detail.paginationWarmup;
  if (warmup?.complete === false) {
    warnings.push("grid pagination did not finish warming before browsing");
  }
  if (warmup) {
    const end = warmup.end ?? {};
    const expectedResults = Number.isInteger(options.expectedResults)
      ? options.expectedResults
      : Number.isInteger(warmup.expectedCount)
        ? warmup.expectedCount
        : Number.isInteger(end.resultSetSize)
          ? end.resultSetSize
          : null;
    const loadedResults = Number.isFinite(warmup.maxResultPosition)
      ? warmup.maxResultPosition
      : end.maxResultPosition;
    if (expectedResults === null || expectedResults <= 0) {
      warnings.push(
        "grid pagination warm-up did not expose expected-result count telemetry",
      );
    } else if (!Number.isFinite(loadedResults) || loadedResults <= 0) {
      warnings.push(
        "grid pagination warm-up did not expose loaded-result position telemetry",
      );
    } else if (loadedResults < expectedResults) {
      warnings.push(
        `grid pagination warm-up materialized ${loadedResults} of ${expectedResults} results`,
      );
    }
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
  const decodeSettledVisible = detail.thumbnailDecodeSettle?.end?.visible;
  if (!decodeSettledVisible) {
    warnings.push("decode-settled thumbnail telemetry is missing");
  } else if ((decodeSettledVisible.cards ?? 0) === 0) {
    warnings.push(
      "decode-settled thumbnail telemetry observed no geometrically visible Library cards",
    );
  }
  warnings.push(
    ...measuredInputContaminationWarnings(detail, Boolean(options.interactive)),
  );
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
  interactionLatencyReport,
  interactionMetadata,
  interactiveResizeSchedule,
  parseBenchmarkInput,
  parseBrowsePattern,
  parseInteractive,
  trustedKeyCode,
};
