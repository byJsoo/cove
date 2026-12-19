const assert = require("node:assert/strict");
const { test } = require("node:test");
const vm = require("node:vm");
const {
  benchInputSource,
  browsePatternMetadata,
  browsingInputWarnings,
  inputMetadata,
  interactionLatencyReport,
  interactionMetadata,
  parseBenchmarkInput,
  parseBrowsePattern,
  parseInteractive,
  realisticDose,
  trustedKeyCode,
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
  assert.equal(parseBenchmarkInput(["--input=xtest"], {}), "xtest");
  assert.equal(
    parseBenchmarkInput(["--input=agent-screen"], {}),
    "agent-screen",
  );
});

void test("parseBenchmarkInput rejects invalid and repeated input modes", () => {
  assert.throws(
    () => parseBenchmarkInput([], { POND_BENCH_INPUT: "dom" }),
    /trusted, untrusted, xtest, or agent-screen/,
  );
  assert.throws(() => parseBenchmarkInput(["--input"], {}), /--input=trusted/);
  assert.throws(
    () => parseBenchmarkInput(["--input=trusted", "--input=untrusted"], {}),
    /passed twice/,
  );
});

void test("parseInteractive defaults off and accepts CLI and environment booleans", () => {
  assert.equal(parseInteractive([], {}), false);
  assert.equal(parseInteractive(["--interactive"], {}), true);
  assert.equal(parseInteractive(["--interactive=false"], {}), false);
  assert.equal(parseInteractive([], { POND_BENCH_INTERACTIVE: "1" }), true);
  assert.equal(
    parseInteractive(["--interactive=false"], {
      POND_BENCH_INTERACTIVE: "true",
    }),
    false,
  );
});

void test("parseInteractive rejects invalid and repeated booleans", () => {
  assert.throws(
    () => parseInteractive([], { POND_BENCH_INTERACTIVE: "often" }),
    /true or false/,
  );
  assert.throws(
    () => parseInteractive(["--interactive=sometimes"], {}),
    /true or false/,
  );
  assert.throws(
    () => parseInteractive(["--interactive", "--interactive=false"], {}),
    /passed twice/,
  );
});

void test("trustedKeyCode translates DOM arrow names for Electron input", () => {
  assert.equal(trustedKeyCode("ArrowRight"), "Right");
  assert.equal(trustedKeyCode("ArrowDown"), "Down");
  assert.equal(trustedKeyCode("Enter"), "Enter");
});

void test("interactionMetadata records the product-adapted interactive workload", () => {
  assert.equal(interactionMetadata(false).enabled, false);
  const metadata = interactionMetadata(true, { width: 1440, height: 1000 });
  assert.equal(metadata.enabled, true);
  assert.equal(metadata.prelude.keyboardNavigationEvents, 2);
  assert.deepEqual(metadata.prelude.navigationKeys, [
    "ArrowRight",
    "ArrowRight",
  ]);
  assert.deepEqual(
    metadata.measuredKeySchedule.map((step) => step.key),
    ["Enter", "ArrowRight", "ArrowRight", "Escape"],
  );
  assert.equal(metadata.resizeSchedule.length, 4);
  assert.match(metadata.productAdaptation, /horizontal Save-viewer stepping/);
});

void test("parseBrowsePattern defaults to stress and accepts the realistic control", () => {
  assert.equal(parseBrowsePattern([], {}), "stress");
  assert.equal(
    parseBrowsePattern([], { POND_BENCH_BROWSE_PATTERN: "realistic" }),
    "realistic",
  );
  assert.equal(
    parseBrowsePattern(["--browse-pattern=realistic"], {
      POND_BENCH_BROWSE_PATTERN: "stress",
    }),
    "realistic",
  );
  assert.deepEqual(browsePatternMetadata("realistic"), {
    pattern: "realistic",
    description:
      "burst-skimming control: 1.2-second wheel bursts separated by 0.9-second rendering pauses",
    burstMs: 1200,
    pauseMs: 900,
    eventIntervalMs: 32,
  });
});

void test("parseBrowsePattern rejects invalid and repeated patterns", () => {
  assert.throws(
    () => parseBrowsePattern([], { POND_BENCH_BROWSE_PATTERN: "casual" }),
    /stress or realistic/,
  );
  assert.throws(
    () => parseBrowsePattern(["--browse-pattern"], {}),
    /--browse-pattern=stress/,
  );
  assert.throws(
    () =>
      parseBrowsePattern(
        ["--browse-pattern=stress", "--browse-pattern=realistic"],
        {},
      ),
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
  const xtest = inputMetadata("xtest");
  assert.equal(xtest.mode, "xtest");
  assert.equal(xtest.trusted, true);
  assert.match(xtest.method, /XTest/);
  assert.match(xtest.implementation, /xdotool/);
  const agentScreen = inputMetadata("agent-screen");
  assert.equal(agentScreen.mode, "agent-screen");
  assert.equal(agentScreen.trusted, true);
  assert.match(agentScreen.method, /Agent Screen/);
  assert.match(agentScreen.implementation, /control socket/);
  assert.match(
    inputMetadata("agent-screen", "direct").implementation,
    /CoreGraphics\/SkyLight/,
  );
});

function validThumbnailDecodeSettle() {
  return {
    end: {
      visible: {
        cards: 1,
        images: 1,
      },
    },
  };
}

function browsingDetail({ trustedWheel = 0, untrustedWheel = 188 } = {}) {
  return {
    steps: 188,
    events: 188,
    maximum: 2742,
    scrollMovement: 2742,
    inputProbe: {
      events: { wheel: 188 },
      trusted: { wheel: trustedWheel },
      untrusted: { wheel: untrustedWheel },
      keyEvents: [],
      mouseButtonEvents: [],
    },
    frameStats: { count: 20 },
    thumbnails: { cards: 10 },
    thumbnailDecodeSettle: validThumbnailDecodeSettle(),
  };
}

void test("browsingInputWarnings accepts matching trusted and untrusted input telemetry", () => {
  assert.deepEqual(
    browsingInputWarnings(
      browsingDetail({ trustedWheel: 0, untrustedWheel: 188 }),
      { windowMs: 3000, expectedTrusted: false },
    ),
    [],
  );
  assert.deepEqual(
    browsingInputWarnings(
      browsingDetail({ trustedWheel: 188, untrustedWheel: 0 }),
      { windowMs: 3000, expectedTrusted: true },
    ),
    [],
  );
});

void test("browsingInputWarnings uses a pattern-specific controlled dose", () => {
  const detail = {
    ...browsingDetail(),
    steps: 226,
    events: 226,
    expectedSteps: 226,
  };
  detail.inputProbe.events.wheel = 226;
  detail.inputProbe.untrusted.wheel = 226;
  assert.deepEqual(
    browsingInputWarnings(detail, { windowMs: 3000, expectedTrusted: false }),
    [],
  );
});

void test("browsingInputWarnings permits renderer wheel coalescing under OS input", () => {
  const detail = {
    ...browsingDetail({ trustedWheel: 110, untrustedWheel: 0 }),
    events: 110,
    xtest: { steps: 188, events: 188 },
  };
  detail.inputProbe.events.wheel = 110;
  assert.deepEqual(
    browsingInputWarnings(detail, { windowMs: 3000, expectedTrusted: true }),
    [],
  );
  detail.inputProbe.events.wheel = 0;
  detail.inputProbe.trusted.wheel = 0;
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: true,
    }).some((warning) => /produced no renderer wheel events/.test(warning)),
  );
});

void test("browsingInputWarnings reports loose Agent Screen dispatch and acknowledgement timing", () => {
  const detail = {
    ...browsingDetail({ trustedWheel: 188, untrustedWheel: 0 }),
    agentScreen: {
      input: {
        meanLatenessMs: 1,
        p95LatenessMs: 2,
        maxLatenessMs: 3,
        meanAckLatenessMs: 1,
        p95AckLatenessMs: 11,
        maxAckLatenessMs: 12,
      },
    },
  };
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: true,
    }).some((warning) => /Agent Screen input timing/.test(warning)),
  );
});

void test("realisticDose calculates the signed wheel dose", () => {
  assert.deepEqual(realisticDose(15_000, 1200, 900, 32), {
    steps: 276,
    positive: 24_000,
    negative: -9120,
    total: 14_880,
    absTotal: 33_120,
  });
});

void test("browsingInputWarnings validates the realistic signed wheel dose", () => {
  const detail = browsingDetail({ trustedWheel: 67, untrustedWheel: 0 });
  detail.steps = 67;
  detail.events = 67;
  detail.expectedSteps = 67;
  detail.inputProbe.events.wheel = 67;
  detail.inputProbe.deltaY = {
    count: 67,
    trustedCount: 67,
    total: 8040,
    absTotal: 8040,
    positive: 8040,
    negative: 0,
  };
  const options = {
    windowMs: 3000,
    expectedTrusted: true,
    browsePattern: "realistic",
    burstMs: 1200,
    pauseMs: 900,
    eventIntervalMs: 32,
  };
  assert.deepEqual(browsingInputWarnings(detail, options), []);
  detail.inputProbe.deltaY.total -= 120;
  assert.ok(
    browsingInputWarnings(detail, options).some((warning) =>
      /realistic browsing input dose/.test(warning),
    ),
  );
});

void test("browsingInputWarnings reports loose XTest dispatch timing", () => {
  const detail = {
    ...browsingDetail({ trustedWheel: 188, untrustedWheel: 0 }),
    xtest: {
      input: {
        meanLatenessMs: 6,
        p95LatenessMs: 8,
        maxLatenessMs: 9,
      },
    },
  };
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: true,
    }).some((warning) => /XTest input timing/.test(warning)),
  );
});

void test("browsingInputWarnings validates settled OS-input scrolling instead of the cutoff", () => {
  const detail = {
    ...browsingDetail({ trustedWheel: 188, untrustedWheel: 0 }),
    events: 188,
    expectedEndTop: 14_880,
    endTop: 14_658,
    scrollSettle: {
      stable: true,
      timedOut: false,
      endTop: 14_880,
    },
    agentScreen: {
      input: {
        meanLatenessMs: 1,
        p95LatenessMs: 2,
        maxLatenessMs: 3,
        meanAckLatenessMs: 1,
        p95AckLatenessMs: 2,
        maxAckLatenessMs: 3,
      },
    },
  };
  detail.inputProbe.events.wheel = 188;
  detail.inputProbe.trusted.wheel = 188;
  detail.inputProbe.untrusted.wheel = 0;
  assert.deepEqual(
    browsingInputWarnings(detail, { windowMs: 3000, expectedTrusted: true }),
    [],
  );
  detail.scrollSettle.endTop = 14_740;
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: true,
    }).some((warning) => /instead of the commanded/.test(warning)),
  );
  detail.scrollSettle.endTop = 14_880;
  detail.scrollSettle.stable = false;
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: true,
    }).some((warning) => /did not settle/.test(warning)),
  );
});

void test("browsingInputWarnings reports broken dose, trust, frame, scroll, and thumbnail telemetry", () => {
  const broken = {
    steps: 10,
    events: 9,
    maximum: 100,
    scrollMovement: 0,
    inputProbe: {
      events: { wheel: 8 },
      trusted: { wheel: 1 },
      untrusted: { wheel: 7 },
    },
    frameStats: { count: 1 },
    thumbnails: { cards: 0 },
  };
  const warnings = browsingInputWarnings(broken, {
    windowMs: 3000,
    expectedTrusted: false,
  });
  for (const pattern of [
    /10 wheel steps/,
    /9 wheel events across 10 steps/,
    /observed 8 wheel events/,
    /1 trusted wheel events instead of 0/,
    /7 untrusted wheel events instead of 9/,
    /fewer than two frame intervals/,
    /no commanded scroll movement/,
    /no rendered Library cards/,
    /decode-settled thumbnail telemetry is missing/,
  ]) {
    assert.ok(
      warnings.some((warning) => pattern.test(warning)),
      `missing ${pattern} in ${warnings.join("; ")}`,
    );
  }
  assert.ok(
    browsingInputWarnings({}, { windowMs: 3000 }).some((warning) =>
      /input-probe telemetry is missing/.test(warning),
    ),
  );
});

function keyboardPair(key, surface, detailsOpen) {
  return ["keydown", "keyup"].map((type) => ({
    type,
    key,
    trusted: true,
    focus: {
      detailsOpen,
      targetSurface: surface,
      activeSurface: surface,
    },
  }));
}

function validInteractionKeyEvents() {
  return [
    ...keyboardPair("ArrowRight", "details", true),
    ...keyboardPair("ArrowRight", "details", true),
    ...keyboardPair("Escape", "details", true),
    ...keyboardPair("Enter", "collection", false),
    ...keyboardPair("ArrowRight", "details", true),
    ...keyboardPair("ArrowRight", "details", true),
    ...keyboardPair("Escape", "details", true),
  ];
}

function measuredInteractiveKeyEvents() {
  return validInteractionKeyEvents().slice(6);
}

function interactiveDetail() {
  return {
    steps: 226,
    events: 226,
    expectedSteps: 226,
    maximum: 2742,
    endTop: 1,
    expectedEndTop: 999,
    scrollMovement: 2742,
    inputProbe: {
      events: { wheel: 226, keydown: 4 },
      trusted: { wheel: 226 },
      untrusted: { wheel: 0 },
      keyEvents: measuredInteractiveKeyEvents(),
      mouseButtonEvents: [],
    },
    frameStats: { count: 20 },
    thumbnails: { cards: 10 },
    thumbnailDecodeSettle: validThumbnailDecodeSettle(),
    interactivePrelude: {
      selectionClicks: 2,
      keyboardNavigationEvents: 2,
      detailsOpenCloseCycles: 1,
      events: [1, 2, 3, 4, 5].map((index) => ({ index })),
    },
    interactiveKeyEvents: [
      { key: "Enter" },
      { key: "ArrowRight" },
      { key: "ArrowRight" },
      { key: "Escape" },
    ],
    interaction: {
      selectionEvents: 2,
      selectionChanges: 1,
      keyboardSelectionEvents: 4,
      detailsOpened: 2,
      detailsClosed: 2,
      detailsOpenAtEnd: false,
      inputEvents: validInteractionKeyEvents(),
    },
    resizeEvents: [1, 2, 3, 4].map((index) => ({
      index,
      settled: true,
    })),
    interactionLatency: {
      totalInputs: 13,
      count: 13,
      rendererInputCount: 13,
      scroll: { complete: true },
    },
  };
}

function latencyDetail() {
  const start = 1_000_000;
  const input = (action, key, offset) => ({
    action,
    key,
    epochMs: start + offset,
  });
  const rendererInput = (type, key, offset) => ({
    type,
    key,
    epochMs: start + offset + 2,
    receivedEpochMs: start + offset + 3,
  });
  const effect = (action, offset) => ({
    action,
    observedEpochMs: start + offset + 8,
    frameCallbackEpochMs: start + offset + 14,
    nextFrameCallbackEpochMs: start + offset + 30,
  });
  return {
    interactivePrelude: {
      events: [
        input("click", null, 0),
        input("doubleClick", null, 100),
        input("key", "ArrowRight", 200),
      ],
    },
    interactiveKeyEvents: [
      input("key", "Enter", 1000),
      input("key", "Escape", 1100),
    ],
    resizeEvents: [{ epochMs: start + 1200, settled: true }],
    interaction: {
      inputEvents: [
        rendererInput("click", null, 0),
        rendererInput("click", null, 100),
        rendererInput("keydown", "ArrowRight", 200),
        rendererInput("keydown", "Enter", 1000),
        rendererInput("keydown", "Escape", 1100),
        rendererInput("resize", null, 1200),
      ],
      log: [
        effect("selection", 0),
        effect("detailsOpen", 100),
        effect("keyboardSelection", 200),
        effect("detailsOpen", 1000),
        effect("detailsClose", 1100),
        effect("windowResize", 1200),
      ],
    },
    inputProbe: {
      timeOrigin: 900_000,
      wheelTiming: [
        {
          trusted: true,
          epochMs: start,
          receivedEpochMs: start + 2,
        },
      ],
      firstScrollMovement: {
        receivedEpochMs: start + 8,
        frameCallbackEpochMs: start + 14,
        nextFrameCallbackEpochMs: start + 30,
      },
    },
    xtest: { input: { events: [{ epochMs: start }] } },
  };
}

void test("interactionLatencyReport matches inputs to renderer events and visual effects", () => {
  const report = interactionLatencyReport(latencyDetail());
  assert.equal(report.totalInputs, 6);
  assert.equal(report.count, 6);
  assert.equal(report.rendererInputCount, 6);
  assert.deepEqual(report.unmatchedInputs, []);
  assert.equal(report.inputToRendererMs.meanMs, 3);
  assert.equal(report.inputToEffectMs.meanMs, 8);
  assert.equal(report.inputToFrameCallbackMs.meanMs, 14);
  assert.equal(report.inputToNextFrameCallbackMs.meanMs, 30);
  assert.deepEqual(
    report.events.map((event) => event.effectAction),
    [
      "selection",
      "detailsOpen",
      "keyboardSelection",
      "detailsOpen",
      "detailsClose",
      "windowResize",
    ],
  );
  assert.equal(report.scroll.inputToScrollFrameCallbackMs, 14);
  assert.equal(report.scroll.inputToScrollNextFrameCallbackMs, 30);
  assert.equal(report.scroll.complete, true);
});

void test("interactionLatencyReport reports unmatched renderer input and visual effects", () => {
  const detail = latencyDetail();
  detail.interaction.inputEvents = detail.interaction.inputEvents.filter(
    (event) => event.key !== "Escape",
  );
  detail.interaction.log = detail.interaction.log.filter(
    (event, index) => !(event.action === "detailsClose" && index > 0),
  );
  const report = interactionLatencyReport(detail);
  assert.equal(report.count, 5);
  assert.equal(report.rendererInputCount, 5);
  assert.deepEqual(report.unmatchedInputs, [
    {
      action: "key",
      key: "Escape",
      missing: ["renderer input", "visual effect"],
    },
  ]);
});

void test("browsingInputWarnings validates interactive effects rather than exact scroll position", () => {
  assert.deepEqual(
    browsingInputWarnings(interactiveDetail(), {
      windowMs: 3000,
      expectedTrusted: true,
      interactive: true,
    }),
    [],
  );
});

void test("browsingInputWarnings reports missing interactive effects", () => {
  const detail = interactiveDetail();
  detail.inputProbe.events.keydown = 1;
  detail.interaction.selectionEvents = 0;
  detail.interaction.selectionChanges = 0;
  detail.interaction.keyboardSelectionEvents = 2;
  detail.interaction.detailsClosed = 1;
  detail.interaction.detailsOpenAtEnd = true;
  detail.resizeEvents[2].settled = false;
  detail.interactionLatency.count = 8;
  const warnings = browsingInputWarnings(detail, {
    windowMs: 3000,
    expectedTrusted: true,
    interactive: true,
  });
  for (const pattern of [
    /click selection was not observed/,
    /click selection did not change the grid selection/,
    /keyboard navigation was not observed/,
    /details open\/close cycles were not observed/,
    /details were still open/,
    /resize steps did not settle/,
    /keyboard input did not reach the renderer probe/,
    /latency matching is incomplete/,
  ]) {
    assert.ok(
      warnings.some((warning) => pattern.test(warning)),
      `missing ${pattern} in ${warnings.join("; ")}`,
    );
  }
  assert.ok(
    !warnings.some((warning) => /instead of the commanded/.test(warning)),
    `interactive validation compared scroll positions: ${warnings.join("; ")}`,
  );
});

void test("browsingInputWarnings reports unexpected measured keyboard and mouse input", () => {
  const detail = browsingDetail();
  detail.inputProbe.keyEvents = [
    {
      type: "keyup",
      key: "Shift",
      trusted: true,
      focus: {
        detailsOpen: false,
        targetSurface: "body",
        activeSurface: "body",
      },
    },
  ];
  detail.inputProbe.mouseButtonEvents = [
    { type: "click", trusted: true, targetSurface: "collection" },
  ];
  const warnings = browsingInputWarnings(detail, {
    windowMs: 3000,
    expectedTrusted: true,
  });
  assert.ok(
    warnings.some((warning) =>
      /unexpected keyboard input: keyup:Shift \(trusted, body\)/.test(warning),
    ),
    `missing keyboard contamination warning in ${warnings.join("; ")}`,
  );
  assert.ok(
    warnings.some((warning) =>
      /unexpected mouse button input: click \(trusted, collection\)/.test(
        warning,
      ),
    ),
    `missing mouse contamination warning in ${warnings.join("; ")}`,
  );
});

void test("browsingInputWarnings validates the interactive keyboard sequence, trust, and focus", () => {
  const sequenced = interactiveDetail();
  sequenced.interaction.inputEvents.push({
    type: "keydown",
    key: "x",
    trusted: true,
    focus: {
      detailsOpen: false,
      targetSurface: "collection",
      activeSurface: "collection",
    },
  });
  assert.ok(
    browsingInputWarnings(sequenced, {
      windowMs: 3000,
      expectedTrusted: true,
      interactive: true,
    }).some((warning) => /interactive keyboard sequence was/.test(warning)),
  );

  const untrusted = interactiveDetail();
  untrusted.interaction.inputEvents[0].trusted = false;
  assert.ok(
    browsingInputWarnings(untrusted, {
      windowMs: 3000,
      expectedTrusted: true,
      interactive: true,
    }).some((warning) => /included untrusted key events/.test(warning)),
  );

  const wrongFocus = interactiveDetail();
  const enter = wrongFocus.interaction.inputEvents.find(
    (event) => event.type === "keydown" && event.key === "Enter",
  );
  enter.focus = {
    detailsOpen: false,
    targetSurface: "body",
    activeSurface: "body",
  };
  assert.ok(
    browsingInputWarnings(wrongFocus, {
      windowMs: 3000,
      expectedTrusted: true,
      interactive: true,
    }).some((warning) => /surface that did not own the key/.test(warning)),
  );

  const missing = interactiveDetail();
  delete missing.interaction.inputEvents;
  assert.ok(
    browsingInputWarnings(missing, {
      windowMs: 3000,
      expectedTrusted: true,
      interactive: true,
    }).some((warning) =>
      /interactive keyboard contamination telemetry is missing/.test(warning),
    ),
  );
});

void test("browsingInputWarnings requires pagination loaded-result proof", () => {
  const detail = browsingDetail();
  detail.paginationWarmup = {
    complete: true,
    expectedCount: 5000,
    maxResultPosition: 5000,
    end: { maxResultPosition: 5000, resultSetSize: 5000 },
  };
  assert.deepEqual(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: false,
      expectedResults: 5000,
    }),
    [],
  );

  detail.paginationWarmup.maxResultPosition = 1200;
  detail.paginationWarmup.end.maxResultPosition = 1200;
  const warnings = browsingInputWarnings(detail, {
    windowMs: 3000,
    expectedTrusted: false,
    expectedResults: 5000,
  });
  assert.ok(
    warnings.some((warning) =>
      /materialized 1200 of 5000 results/.test(warning),
    ),
    `missing loaded-count warning in ${warnings.join("; ")}`,
  );

  delete detail.paginationWarmup.maxResultPosition;
  delete detail.paginationWarmup.end.maxResultPosition;
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: false,
      expectedResults: 5000,
    }).some((warning) => /position telemetry/.test(warning)),
  );

  detail.paginationWarmup = { complete: true, end: {} };
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: false,
    }).some((warning) => /expected-result count telemetry/.test(warning)),
  );
});

void test("browsingInputWarnings reports empty decode-settled visible coverage", () => {
  const detail = browsingDetail();
  detail.thumbnailDecodeSettle.end.visible.cards = 0;
  assert.ok(
    browsingInputWarnings(detail, {
      windowMs: 3000,
      expectedTrusted: false,
    }).some((warning) =>
      /no geometrically visible Library cards/.test(warning),
    ),
  );
});

void test("browsingInputWarnings reports unstable geometry and commanded-position drift", () => {
  const detail = {
    ...browsingDetail(),
    endTop: 1900,
    expectedEndTop: 2000,
    finalMaximum: 2800,
    geometry: { stable: false },
    paginationWarmup: { complete: false },
  };
  const warnings = browsingInputWarnings(detail, {
    windowMs: 3000,
    expectedTrusted: false,
  });
  for (const pattern of [
    /pagination did not finish warming before browsing/,
    /did not stabilize before browsing/,
    /changed during browsing \(2742px maximum before, 2800px after\)/,
    /ended at scrollTop 1900 instead of the commanded 2000/,
  ]) {
    assert.ok(
      warnings.some((warning) => pattern.test(warning)),
      `missing ${pattern} in ${warnings.join("; ")}`,
    );
  }
});

function fakeBenchRect({ top = 0, left = 0, width = 100, height = 100 } = {}) {
  return {
    top,
    left,
    width,
    height,
    right: left + width,
    bottom: top + height,
  };
}

function fakeBenchImage({
  complete = true,
  naturalWidth = 256,
  naturalHeight = 256,
  width = 128,
  height = 128,
  dataLoaded = "true",
  requestedWidth = 256,
  decode,
} = {}) {
  const src = `pond://save-1/file.png?tw=${requestedWidth}&tv=1`;
  return {
    complete,
    naturalWidth,
    naturalHeight,
    src,
    currentSrc: src,
    decode,
    getAttribute(name) {
      return name === "data-loaded" ? dataLoaded : null;
    },
    getBoundingClientRect() {
      return fakeBenchRect({ width, height });
    },
  };
}

function fakeBenchCard({
  id,
  top = 0,
  height = 200,
  images = [],
  paintHidden = false,
  position = 1,
}) {
  const attributes = {
    "data-library-card": "",
    "data-save-id": id,
  };
  if (paintHidden) attributes["data-paint-hidden"] = "";
  const option = {
    getAttribute(name) {
      if (name === "aria-posinset") return String(position);
      return null;
    },
  };
  return {
    dataset: { saveId: id },
    hasAttribute(name) {
      return Object.hasOwn(attributes, name);
    },
    getAttribute(name) {
      return attributes[name] ?? null;
    },
    querySelector(selector) {
      return selector === "[aria-posinset]" ? option : null;
    },
    querySelectorAll(selector) {
      if (selector === "img") return images;
      if (selector === "img[data-loaded]") {
        return images.filter(
          (image) => image.getAttribute("data-loaded") !== null,
        );
      }
      return [];
    },
    getBoundingClientRect() {
      return fakeBenchRect({ top, height, width: 180 });
    },
  };
}

function fakeThumbnailDom(cards) {
  const scroller = {
    getBoundingClientRect() {
      return fakeBenchRect({ width: 1000, height: 1000 });
    },
  };
  const document = {
    querySelectorAll(selector) {
      return selector === "[data-library-card]" ? cards : [];
    },
  };
  const window = {
    innerWidth: 1000,
    innerHeight: 1000,
    devicePixelRatio: 2,
    location: { href: "http://localhost/" },
    getComputedStyle() {
      return { objectFit: "contain", overflowY: "auto" };
    },
  };
  return { document, window, scroller };
}

function evaluateBenchInput(document, window) {
  const script = new vm.Script(benchInputSource(), {
    filename: "bench-input.js",
  });
  const context = vm.createContext({
    document,
    window,
    performance,
    setTimeout,
    clearTimeout,
    URL,
    requestAnimationFrame(callback) {
      return setTimeout(() => callback(performance.now()), 0);
    },
  });
  script.runInContext(context);
  return context.window.__pondBenchInput;
}

void test("thumbnailReport separates visible primary-media quality from mounted images", () => {
  const visibleImage = fakeBenchImage({
    naturalWidth: 256,
    naturalHeight: 256,
    width: 256,
    height: 256,
  });
  const offscreenImage = fakeBenchImage({
    complete: false,
    naturalWidth: 0,
    naturalHeight: 0,
    dataLoaded: "false",
  });
  const cards = [
    fakeBenchCard({ id: "visible", images: [visibleImage], paintHidden: true }),
    fakeBenchCard({ id: "offscreen", top: 1200, images: [offscreenImage] }),
  ];
  const { document, window, scroller } = fakeThumbnailDom(cards);
  const api = evaluateBenchInput(document, window);
  const report = api.thumbnailReport({ scroller });

  assert.equal(report.cards, 2);
  assert.equal(report.images, 2);
  assert.equal(report.incomplete, 1);
  assert.equal(report.media.images, 2);
  assert.equal(report.media.decodePending, 1);
  assert.equal(report.media.undersampled, 1);
  assert.equal(report.visible.cards, 1);
  assert.equal(report.visible.paintHiddenCards, 1);
  assert.equal(report.visible.images, 1);
  assert.equal(report.visible.decodePending, 0);
  assert.equal(report.visible.undersampled, 1);
  assert.equal(report.visible.minDisplayScale, 2);
  assert.equal(report.visible.meanDisplayScale, 2);
  assert.deepEqual(Array.from(report.defects[0].reasons), [
    "undersampled",
    "paint-hidden-visible",
  ]);
});

void test("settleCardThumbnails waits for stable visible media and verifies decode", async () => {
  let decodeCalls = 0;
  const image = fakeBenchImage({
    decode() {
      decodeCalls += 1;
      return Promise.resolve();
    },
  });
  const cards = [fakeBenchCard({ id: "visible", images: [image] })];
  const { document, window, scroller } = fakeThumbnailDom(cards);
  const api = evaluateBenchInput(document, window);
  const result = await api.settleCardThumbnails({
    scroller,
    stableMs: 1,
    timeoutMs: 100,
    sampleMs: 1,
    decodeTimeoutMs: 20,
  });

  assert.equal(result.passiveSettled, true);
  assert.equal(result.settled, true);
  assert.equal(result.decode.attempted, 1);
  assert.equal(result.decode.failed, 0);
  assert.equal(decodeCalls, 1);
  assert.equal(result.end.visible.cards, 1);
  assert.equal(result.end.visible.decodePending, 0);
});

void test("settleCardThumbnails reports persistent decode-pending media", async () => {
  const image = fakeBenchImage({
    dataLoaded: "false",
    decode() {
      return Promise.resolve();
    },
  });
  const cards = [fakeBenchCard({ id: "visible", images: [image] })];
  const { document, window, scroller } = fakeThumbnailDom(cards);
  const api = evaluateBenchInput(document, window);
  const result = await api.settleCardThumbnails({
    scroller,
    stableMs: 1,
    timeoutMs: 25,
    sampleMs: 1,
    decodeTimeoutMs: 20,
  });

  assert.equal(result.passiveSettled, false);
  assert.equal(result.passiveTimedOut, true);
  assert.equal(result.timedOut, true);
  assert.equal(result.settled, false);
  assert.equal(result.decode.failed, 0);
  assert.equal(result.end.visible.decodePending, 1);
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
    "browseGridRealistic",
    "browseGridWithTelemetry",
    "browseGridExternal",
    "configureInputMode",
    "previewCards",
    "observeFirstCard",
    "waitForSelector",
    "startInputProbe",
    "startFrameStats",
    "startInteractionProbe",
    "thumbnailReport",
    "settleCardThumbnails",
    "settleGridGeometry",
    "warmGridPagination",
    "findGridScroller",
    "dispatchBenchWheel",
  ]) {
    assert.match(
      Object.prototype.toString.call(api[name]),
      /^\[object (?:Async)?Function\]$/,
    );
  }
});
