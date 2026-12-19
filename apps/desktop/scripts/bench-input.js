(() => {
  const CARD_SELECTOR = "[data-library-card][data-save-id]";
  const INPUT_METHOD =
    "untrusted DOM mouse/keyboard/wheel events plus programmatic scrollTop movement";
  const INPUT_EVENT_TYPES = [
    "wheel",
    "keydown",
    "keyup",
    "mousedown",
    "mouseup",
    "mousemove",
    "click",
  ];

  function roundMs(value) {
    return Math.round(value * 10) / 10;
  }

  function epochNow() {
    return (performance.timeOrigin ?? 0) + performance.now();
  }

  function eventEpochMs(event) {
    return (
      (performance.timeOrigin ?? 0) + (event?.timeStamp ?? performance.now())
    );
  }

  function sleep(ms) {
    return new Promise((resolve) => {
      setTimeout(resolve, ms);
    });
  }

  function animationFrame() {
    return new Promise((resolve) => {
      requestAnimationFrame(() => resolve());
    });
  }

  async function animationFrames(count = 2) {
    for (let index = 0; index < count; index++) await animationFrame();
  }

  async function waitForSelector(selector, ms = 10_000) {
    const started = performance.now();
    while (performance.now() - started < ms) {
      const element = document.querySelector(selector);
      if (element) return element;
      await sleep(50);
    }
    throw new Error(`waitForSelector ${selector} timed out after ${ms} ms`);
  }

  function cardSelector(id) {
    const escaped = window.CSS?.escape ? window.CSS.escape(id) : id;
    return `[data-library-card][data-save-id="${escaped}"]`;
  }

  function clickElement(element) {
    element.scrollIntoView({ block: "nearest", inline: "nearest" });
    element.focus({ preventScroll: true });
    const rect = element.getBoundingClientRect();
    const init = {
      bubbles: true,
      cancelable: true,
      composed: true,
      clientX: Math.round(rect.left + rect.width / 2),
      clientY: Math.round(rect.top + rect.height / 2),
      button: 0,
    };
    for (const type of ["mousedown", "mouseup", "click"]) {
      element.dispatchEvent(new MouseEvent(type, init));
    }
    element.focus({ preventScroll: true });
  }

  function dispatchKey(key) {
    const target = document.activeElement ?? document.body;
    const init = {
      key,
      code: key,
      bubbles: true,
      cancelable: true,
      composed: true,
    };
    target.dispatchEvent(new KeyboardEvent("keydown", init));
    target.dispatchEvent(new KeyboardEvent("keyup", init));
  }

  async function selectCard(id) {
    const option = await waitForSelector(
      `${cardSelector(id)} [role="option"]`,
      10_000,
    );
    clickElement(option);
    await waitForSelector(`${cardSelector(id)}[data-selected="true"]`, 5000);
  }

  function findGridScroller() {
    let node =
      document.querySelector("[data-save-collection]")?.parentElement ?? null;
    while (node) {
      const overflowY = window.getComputedStyle(node).overflowY;
      if (["auto", "scroll", "overlay"].includes(overflowY)) return node;
      node = node.parentElement;
    }
    return document.scrollingElement ?? document.documentElement;
  }

  function dispatchBenchWheel(scroller, deltaY) {
    const x = Math.round(window.innerWidth / 2);
    const y = Math.round(window.innerHeight / 2);
    const target = document.elementFromPoint(x, y) ?? scroller;
    target.dispatchEvent(
      new WheelEvent("wheel", {
        bubbles: true,
        cancelable: true,
        composed: true,
        clientX: x,
        clientY: y,
        deltaX: 0,
        deltaY,
      }),
    );
  }

  function scrollerSnapshot(scroller) {
    if (!scroller) return null;
    return {
      top: scroller.scrollTop,
      maximum: Math.max(0, scroller.scrollHeight - scroller.clientHeight),
      clientWidth: scroller.clientWidth,
      clientHeight: scroller.clientHeight,
      windowWidth: window.innerWidth,
      windowHeight: window.innerHeight,
      scrollHeight: scroller.scrollHeight,
    };
  }

  function emptyEventCounts() {
    return {
      total: 0,
      wheel: 0,
      key: 0,
      mouse: 0,
      keydown: 0,
      keyup: 0,
      mousedown: 0,
      mouseup: 0,
      mousemove: 0,
      click: 0,
    };
  }

  function addInputEvent(counts, type) {
    counts.total += 1;
    if (Object.hasOwn(counts, type)) counts[type] += 1;
    if (type === "keydown" || type === "keyup") counts.key += 1;
    if (
      type === "mousedown" ||
      type === "mouseup" ||
      type === "mousemove" ||
      type === "click"
    ) {
      counts.mouse += 1;
    }
  }

  const KEYBOARD_OVERLAY_SELECTOR =
    "[role='dialog']:not([aria-modal='false']), [role='alertdialog'], [role='menu']";
  const EDITABLE_SELECTOR = "input, textarea, select, [contenteditable]";

  function describeElement(element) {
    if (!element || element.nodeType !== 1) return null;
    if (element === document.body) return "body";
    if (element === document.documentElement) return "document";
    const markers = [
      "data-save-collection",
      "data-save-details",
      "data-library-card",
      "data-save-inspector",
      "data-quick-preview",
      "data-inbox",
    ].filter((name) => element.hasAttribute(name));
    const role = element.getAttribute("role");
    const id = element.id ? `#${element.id}` : "";
    const roleText = role ? `[role=${role}]` : "";
    const markerText = markers.map((name) => `[${name}]`).join("");
    return `${element.tagName.toLowerCase()}${id}${roleText}${markerText}`;
  }

  function keyboardSurface(element) {
    if (!element || element.nodeType !== 1) return "none";
    if (element.isContentEditable || element.closest(EDITABLE_SELECTOR)) {
      return "editable";
    }
    if (element.closest(KEYBOARD_OVERLAY_SELECTOR)) return "overlay";
    if (element.closest("[data-save-details]")) return "details";
    if (element.closest("[data-save-collection]")) return "collection";
    if (element.closest("[data-quick-preview]")) return "quick-preview";
    if (element.closest("[data-inbox]")) return "inbox";
    if (element === document.body) return "body";
    if (element === document.documentElement) return "document";
    return "other";
  }

  function keyboardEventDetail(event) {
    const activeElement = document.activeElement;
    return {
      key: event.key ?? null,
      code: event.code ?? null,
      trusted: event.isTrusted,
      focus: {
        detailsOpen: Boolean(document.querySelector("[data-save-details]")),
        target: describeElement(event.target),
        targetSurface: keyboardSurface(event.target),
        activeElement: describeElement(activeElement),
        activeSurface: keyboardSurface(activeElement),
      },
    };
  }

  function mouseEventDetail(event) {
    return {
      trusted: event.isTrusted,
      button: event.button ?? null,
      clickCount: event.detail ?? null,
      x: event.clientX ?? null,
      y: event.clientY ?? null,
      target: describeElement(event.target),
      targetSurface: keyboardSurface(event.target),
    };
  }

  function startInputProbe(options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const events = emptyEventCounts();
    const trusted = emptyEventCounts();
    const untrusted = emptyEventCounts();
    const deltaY = {
      count: 0,
      trustedCount: 0,
      total: 0,
      absTotal: 0,
      positive: 0,
      negative: 0,
    };
    const wheelTiming = [];
    const keyEvents = [];
    const mouseButtonEvents = [];
    const probeStarted = performance.now();
    const timeOrigin = performance.timeOrigin ?? 0;
    let firstScrollMovement = null;
    const initial = scrollerSnapshot(scroller);
    const scroll = {
      events: 0,
      startTop: initial?.top ?? null,
      endTop: initial?.top ?? null,
      minTop: initial?.top ?? null,
      maxTop: initial?.top ?? null,
      movement: 0,
      maximum: initial?.maximum ?? null,
      clientWidth: initial?.clientWidth ?? null,
      clientHeight: initial?.clientHeight ?? null,
      windowWidth: initial?.windowWidth ?? null,
      windowHeight: initial?.windowHeight ?? null,
      scrollHeight: initial?.scrollHeight ?? null,
    };
    let lastTop = initial?.top ?? null;
    let stopped = false;
    let finalReport = null;

    const listener = (event) => {
      if (stopped) return;
      addInputEvent(events, event.type);
      addInputEvent(event.isTrusted ? trusted : untrusted, event.type);
      if (event.type === "keydown" || event.type === "keyup") {
        if (keyEvents.length < 100) {
          keyEvents.push({
            type: event.type,
            atMs: performance.now() - probeStarted,
            timeStamp: event.timeStamp,
            epochMs: eventEpochMs(event),
            receivedEpochMs: epochNow(),
            ...keyboardEventDetail(event),
          });
        }
        return;
      }
      if (
        event.type === "mousedown" ||
        event.type === "mouseup" ||
        event.type === "click"
      ) {
        if (mouseButtonEvents.length < 100) {
          mouseButtonEvents.push({
            type: event.type,
            atMs: performance.now() - probeStarted,
            timeStamp: event.timeStamp,
            epochMs: eventEpochMs(event),
            receivedEpochMs: epochNow(),
            ...mouseEventDetail(event),
          });
        }
        return;
      }
      if (event.type !== "wheel") return;
      const amount = event.deltaY ?? 0;
      deltaY.count += 1;
      if (event.isTrusted) deltaY.trustedCount += 1;
      deltaY.total += amount;
      deltaY.absTotal += Math.abs(amount);
      if (amount > 0) deltaY.positive += amount;
      if (amount < 0) deltaY.negative += amount;
      wheelTiming.push({
        atMs: performance.now() - probeStarted,
        timeStamp: event.timeStamp,
        epochMs: eventEpochMs(event),
        receivedEpochMs: epochNow(),
        trusted: event.isTrusted,
        deltaY: amount,
      });
    };

    const sampleScroll = () => {
      if (!scroller) return 0;
      const top = scroller.scrollTop;
      let movement = 0;
      if (lastTop !== null && top !== lastTop) {
        movement = top - lastTop;
        scroll.movement += Math.abs(movement);
      }
      scroll.endTop = top;
      scroll.minTop =
        scroll.minTop === null ? top : Math.min(scroll.minTop, top);
      scroll.maxTop =
        scroll.maxTop === null ? top : Math.max(scroll.maxTop, top);
      lastTop = top;
      return movement;
    };

    const scrollListener = (event) => {
      if (stopped) return;
      scroll.events += 1;
      const movement = sampleScroll();
      if (movement !== 0 && firstScrollMovement === null) {
        firstScrollMovement = {
          atMs: performance.now() - probeStarted,
          timeStamp: event?.timeStamp ?? null,
          epochMs: event ? eventEpochMs(event) : null,
          receivedEpochMs: epochNow(),
          top: scroller.scrollTop,
          movement,
        };
        requestAnimationFrame((frameTime) => {
          if (!firstScrollMovement) return;
          firstScrollMovement.frameEpochMs = timeOrigin + frameTime;
          firstScrollMovement.frameCallbackEpochMs = epochNow();
          requestAnimationFrame((nextFrameTime) => {
            if (!firstScrollMovement) return;
            firstScrollMovement.nextFrameEpochMs = timeOrigin + nextFrameTime;
            firstScrollMovement.nextFrameCallbackEpochMs = epochNow();
          });
        });
      }
    };

    for (const type of INPUT_EVENT_TYPES) {
      window.addEventListener(type, listener, {
        capture: true,
        passive: true,
      });
    }
    scroller?.addEventListener("scroll", scrollListener, { passive: true });

    return {
      counts() {
        return {
          events: { ...events },
          trusted: { ...trusted },
          untrusted: { ...untrusted },
          deltaY: { ...deltaY },
        };
      },
      stop() {
        if (finalReport) return finalReport;
        stopped = true;
        for (const type of INPUT_EVENT_TYPES) {
          window.removeEventListener(type, listener, true);
        }
        scroller?.removeEventListener("scroll", scrollListener);
        sampleScroll();
        const end = scrollerSnapshot(scroller);
        if (end) {
          scroll.maximum = end.maximum;
          scroll.clientWidth = end.clientWidth;
          scroll.clientHeight = end.clientHeight;
          scroll.windowWidth = end.windowWidth;
          scroll.windowHeight = end.windowHeight;
          scroll.scrollHeight = end.scrollHeight;
        }
        finalReport = {
          events,
          trusted,
          untrusted,
          deltaY,
          wheelTiming,
          keyEvents,
          mouseButtonEvents,
          scroll,
          timeOrigin,
          firstScrollMovement,
        };
        return finalReport;
      },
    };
  }

  function percentile(sorted, percent) {
    if (sorted.length === 0) return null;
    const index = Math.max(
      0,
      Math.min(
        sorted.length - 1,
        Math.ceil((percent / 100) * sorted.length) - 1,
      ),
    );
    return sorted[index];
  }

  function summarizeFrameIntervals(intervals) {
    const sorted = [...intervals].sort((left, right) => left - right);
    const total = intervals.reduce((sum, value) => sum + value, 0);
    return {
      count: intervals.length,
      meanMs: intervals.length ? roundMs(total / intervals.length) : null,
      p50Ms: percentile(sorted, 50),
      p95Ms: percentile(sorted, 95),
      p99Ms: percentile(sorted, 99),
      maxMs: sorted.length ? sorted.at(-1) : null,
      gapsOver32Ms: intervals.filter((value) => value > 32).length,
      gapsOver50Ms: intervals.filter((value) => value > 50).length,
    };
  }

  function startFrameStats(options = {}) {
    const intervals = [];
    const activeIntervals = [];
    let active = true;
    let last = null;
    let lastActive = null;
    let finalReport = null;
    const tick = (now) => {
      if (!active) return;
      const currentlyActive = options.active ? Boolean(options.active()) : null;
      if (last !== null) {
        const interval = now - last;
        intervals.push(interval);
        if (options.active && (currentlyActive || lastActive)) {
          activeIntervals.push(interval);
        }
      }
      last = now;
      lastActive = currentlyActive;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    return {
      stop() {
        if (finalReport) return finalReport;
        active = false;
        finalReport = summarizeFrameIntervals(intervals);
        if (activeIntervals.length > 0) {
          finalReport.active = summarizeFrameIntervals(activeIntervals);
        }
        return finalReport;
      },
    };
  }

  function thumbnailReport() {
    const cards = [...document.querySelectorAll("[data-library-card]")];
    const report = {
      cards: cards.length,
      images: 0,
      cardsWithoutImages: 0,
      incomplete: 0,
      naturalWidthZero: 0,
      blankOrIncomplete: 0,
    };
    for (const card of cards) {
      const images = [...card.querySelectorAll("img")];
      if (images.length === 0) report.cardsWithoutImages += 1;
      for (const image of images) {
        report.images += 1;
        const incomplete = !image.complete;
        const zeroWidth = image.naturalWidth === 0;
        if (incomplete) report.incomplete += 1;
        if (zeroWidth) report.naturalWidthZero += 1;
        if (incomplete || zeroWidth) report.blankOrIncomplete += 1;
      }
    }
    return report;
  }

  function gridGeometryReport(scroller) {
    const cards = [...document.querySelectorAll(CARD_SELECTOR)];
    const positionedOptions = [
      ...document.querySelectorAll(`${CARD_SELECTOR} [aria-posinset]`),
    ];
    let incompleteImages = 0;
    let zeroWidthImages = 0;
    let maxResultPosition = 0;
    let resultSetSize = 0;
    for (const card of cards) {
      for (const image of card.querySelectorAll("img")) {
        if (!image.complete) incompleteImages += 1;
        if (image.naturalWidth === 0) zeroWidthImages += 1;
      }
    }
    for (const option of positionedOptions) {
      const position = Number(option.getAttribute("aria-posinset"));
      const setSize = Number(option.getAttribute("aria-setsize"));
      if (Number.isFinite(position)) {
        maxResultPosition = Math.max(maxResultPosition, position);
      }
      if (Number.isFinite(setSize)) {
        resultSetSize = Math.max(resultSetSize, setSize);
      }
    }
    return {
      cards: cards.length,
      positionedCards: positionedOptions.length,
      maxResultPosition,
      resultSetSize,
      incompleteImages,
      zeroWidthImages,
      top: scroller.scrollTop,
      maximum: Math.max(0, scroller.scrollHeight - scroller.clientHeight),
      clientWidth: scroller.clientWidth,
      clientHeight: scroller.clientHeight,
      windowWidth: window.innerWidth,
      windowHeight: window.innerHeight,
      scrollHeight: scroller.scrollHeight,
    };
  }

  function geometrySignature(report) {
    return [
      report.cards,
      report.positionedCards,
      report.maxResultPosition,
      report.resultSetSize,
      report.incompleteImages,
      report.zeroWidthImages,
      report.maximum,
      report.clientWidth,
      report.clientHeight,
      report.windowWidth,
      report.windowHeight,
      report.scrollHeight,
    ].join(":");
  }

  function preventWheelDefault(event) {
    event.preventDefault();
  }

  /** Waits for masonry geometry and rendered-card image state to stop changing before a measured scroll. */
  async function settleGridGeometry(options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const stableMs = options.stableMs ?? 750;
    const timeoutMs = options.timeoutMs ?? 20_000;
    const sampleMs = options.sampleMs ?? 50;
    const started = performance.now();
    let lastSignature = null;
    let stableSince = started;
    let samples = 0;
    const first = gridGeometryReport(scroller);
    let latest = first;
    while (performance.now() - started < timeoutMs) {
      latest = gridGeometryReport(scroller);
      samples += 1;
      const signature = geometrySignature(latest);
      const now = performance.now();
      if (signature !== lastSignature) {
        lastSignature = signature;
        stableSince = now;
      } else if (now - stableSince >= stableMs) {
        return {
          stable: true,
          timedOut: false,
          elapsedMs: roundMs(now - started),
          stableMs,
          samples,
          start: first,
          end: latest,
        };
      }
      await sleep(sampleMs);
    }
    return {
      stable: false,
      timedOut: true,
      elapsedMs: roundMs(performance.now() - started),
      stableMs,
      samples,
      start: first,
      end: latest,
    };
  }

  async function settleGridScroll(options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const stableMs = options.stableMs ?? 100;
    const timeoutMs = options.timeoutMs ?? 1000;
    const sampleMs = options.sampleMs ?? 16;
    const started = performance.now();
    const startTop = scroller.scrollTop;
    let lastTop = startTop;
    let stableSince = started;
    let samples = 0;
    while (performance.now() - started < timeoutMs) {
      samples += 1;
      const top = scroller.scrollTop;
      const now = performance.now();
      if (top !== lastTop) {
        lastTop = top;
        stableSince = now;
      } else if (now - stableSince >= stableMs) {
        return {
          stable: true,
          timedOut: false,
          elapsedMs: roundMs(now - started),
          stableMs,
          samples,
          startTop,
          endTop: top,
          maximum: Math.max(0, scroller.scrollHeight - scroller.clientHeight),
        };
      }
      await sleep(sampleMs);
    }
    return {
      stable: false,
      timedOut: true,
      elapsedMs: roundMs(performance.now() - started),
      stableMs,
      samples,
      startTop,
      endTop: scroller.scrollTop,
      maximum: Math.max(0, scroller.scrollHeight - scroller.clientHeight),
    };
  }

  function paginationTargetCount(report, expectedCount) {
    if (Number.isFinite(expectedCount) && expectedCount > 0) {
      return expectedCount;
    }
    return report.resultSetSize;
  }

  function paginationCountComplete(report, expectedCount) {
    const target = paginationTargetCount(report, expectedCount);
    return target > 0 && report.maxResultPosition >= target;
  }

  /**
   * Scrolls the virtual grid through its lazy result pages before measurement.
   * The measured pass then starts from the same fully materialized scroll extent in every shell.
   * A stable extent alone is not enough: the final card's contiguous aria position must reach
   * the expected result count. Moving several viewports away before each bottom jump also
   * re-arms the grid's near-end pagination trigger instead of repeatedly parking inside it.
   */
  async function warmGridPagination(options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const stableMs = options.stableMs ?? 1000;
    const timeoutMs = options.timeoutMs ?? 60_000;
    const sampleMs = options.sampleMs ?? 100;
    const expectedCount = Number.isFinite(options.expectedCount)
      ? options.expectedCount
      : null;
    const started = performance.now();
    const start = gridGeometryReport(scroller);
    const priorScrollBehavior = scroller.style.scrollBehavior;
    scroller.style.scrollBehavior = "auto";
    let jumps = 0;
    let extentChanges = 0;
    let lastExtent = null;
    let stableSince = started;
    let latest = start;
    let complete = false;
    try {
      while (performance.now() - started < timeoutMs) {
        latest = gridGeometryReport(scroller);
        scroller.scrollTop = Math.max(
          0,
          latest.maximum - latest.clientHeight * 8,
        );
        jumps += 1;
        await animationFrames(2);
        latest = gridGeometryReport(scroller);
        scroller.scrollTop = latest.maximum;
        jumps += 1;
        await sleep(sampleMs);
        latest = gridGeometryReport(scroller);
        const extent = `${latest.maximum}:${latest.scrollHeight}`;
        const now = performance.now();
        if (extent !== lastExtent) {
          if (lastExtent !== null) extentChanges += 1;
          lastExtent = extent;
          stableSince = now;
        } else if (
          now - stableSince >= stableMs &&
          paginationCountComplete(latest, expectedCount)
        ) {
          complete = true;
          break;
        }
      }
      scroller.scrollTop = 0;
      await animationFrames(2);
    } finally {
      scroller.style.scrollBehavior = priorScrollBehavior;
    }
    return {
      complete,
      timedOut: !complete,
      countComplete: paginationCountComplete(latest, expectedCount),
      expectedCount,
      maxResultPosition: latest.maxResultPosition,
      resultSetSize: latest.resultSetSize,
      elapsedMs: roundMs(performance.now() - started),
      stableMs,
      jumps,
      extentChanges,
      start,
      end: latest,
    };
  }

  async function browseGrid(ms, options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const startTop = scroller.scrollTop;
    const initialMaximum = Math.max(
      0,
      scroller.scrollHeight - scroller.clientHeight,
    );
    const initialScrollHeight = scroller.scrollHeight;
    const started = performance.now();
    const end = started + ms;
    const tickMs = 16;
    const totalTurns = Math.ceil(ms / tickMs);
    let turns = 0;
    let reversals = 0;
    let position = startTop;
    let scrollMovement = 0;
    /** Synthetic wheel events can trigger browser-native smooth scrolling. Prevent that default so every shell performs the same commanded scrollTop work. */
    window.addEventListener("wheel", preventWheelDefault, {
      capture: true,
      passive: false,
    });
    /** CSS `scroll-behavior: smooth` otherwise turns each command into a timed animation whose unfinished tail depends on the engine. */
    const priorScrollBehavior = scroller.style.scrollBehavior;
    scroller.style.scrollBehavior = "auto";
    try {
      while (performance.now() < end + tickMs && turns < totalTurns) {
        const elapsed = Math.min(ms, performance.now() - started);
        const dueTurns = Math.min(totalTurns, Math.floor(elapsed / tickMs) + 1);
        while (turns < dueTurns) {
          const phase = Math.floor(turns / 200);
          const direction = phase % 2 === 0 ? 120 : -120;
          dispatchBenchWheel(scroller, direction);
          const nextPosition = Math.max(
            0,
            Math.min(initialMaximum, position + direction),
          );
          scrollMovement += Math.abs(nextPosition - position);
          position = nextPosition;
          scroller.scrollTop = position;
          turns += 1;
          if (turns % 200 === 0) reversals += 1;
        }
        await sleep(1);
      }
    } finally {
      scroller.style.scrollBehavior = priorScrollBehavior;
      window.removeEventListener("wheel", preventWheelDefault, true);
    }
    const finalMaximum = Math.max(
      0,
      scroller.scrollHeight - scroller.clientHeight,
    );
    return {
      startTop,
      endTop: scroller.scrollTop,
      expectedEndTop: position,
      maximum: initialMaximum,
      finalMaximum,
      initialMaximum,
      initialScrollHeight,
      clientWidth: scroller.clientWidth,
      clientHeight: scroller.clientHeight,
      windowWidth: window.innerWidth,
      windowHeight: window.innerHeight,
      scrollHeight: scroller.scrollHeight,
      steps: turns,
      events: turns,
      reversals,
      scrollMovement,
    };
  }

  function realisticExpectedSteps(ms, burstMs, pauseMs, tickMs) {
    const cycleMs = burstMs + pauseMs;
    let total = 0;
    for (let burstStart = 0; burstStart < ms; burstStart += cycleMs) {
      const activeMs = Math.min(burstMs, ms - burstStart);
      if (activeMs > 0) total += Math.floor(activeMs / tickMs) + 1;
    }
    return total;
  }

  /**
   * Scrolls in short skimming bursts with pauses between them. This is not a
   * claim about one universal user; it is a controlled ordinary-browsing
   * contrast to the sustained high-velocity stress pattern.
   */
  async function browseGridRealistic(ms, options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const activity = options.activity ?? { active: false };
    const startTop = scroller.scrollTop;
    const initialMaximum = Math.max(
      0,
      scroller.scrollHeight - scroller.clientHeight,
    );
    const initialScrollHeight = scroller.scrollHeight;
    const started = performance.now();
    const end = started + ms;
    const tickMs = options.tickMs ?? 32;
    const burstMs = options.burstMs ?? 1200;
    const pauseMs = options.pauseMs ?? 900;
    const cycleMs = burstMs + pauseMs;
    let turns = 0;
    let reversals = 0;
    let position = startTop;
    let scrollMovement = 0;
    let activeMs = 0;
    let activeSince = null;
    let currentBurst = null;
    let burstTurns = 0;
    let previousDirection = null;
    let burstCount = 0;

    window.addEventListener("wheel", preventWheelDefault, {
      capture: true,
      passive: false,
    });
    const priorScrollBehavior = scroller.style.scrollBehavior;
    scroller.style.scrollBehavior = "auto";
    try {
      while (performance.now() < end) {
        const now = performance.now();
        const elapsed = Math.min(ms, now - started);
        const burstIndex = Math.floor(elapsed / cycleMs);
        const burstElapsed = elapsed % cycleMs;
        const inBurst = burstElapsed < burstMs;
        if (inBurst) {
          if (currentBurst !== burstIndex) {
            currentBurst = burstIndex;
            burstTurns = 0;
            burstCount += 1;
          }
          if (activeSince === null) activeSince = now;
          activity.active = true;
          const direction = burstIndex % 3 === 2 ? -120 : 120;
          if (previousDirection !== null && direction !== previousDirection) {
            reversals += 1;
          }
          previousDirection = direction;
          const dueTurns = Math.floor(burstElapsed / tickMs) + 1;
          while (burstTurns < dueTurns) {
            dispatchBenchWheel(scroller, direction);
            const nextPosition = Math.max(
              0,
              Math.min(initialMaximum, position + direction),
            );
            scrollMovement += Math.abs(nextPosition - position);
            position = nextPosition;
            scroller.scrollTop = position;
            turns += 1;
            burstTurns += 1;
          }
          await sleep(1);
        } else {
          if (activeSince !== null) {
            activeMs += now - activeSince;
            activeSince = null;
          }
          activity.active = false;
          await sleep(Math.min(25, Math.max(1, end - now)));
        }
      }
    } finally {
      const now = performance.now();
      if (activeSince !== null) activeMs += now - activeSince;
      activity.active = false;
      scroller.style.scrollBehavior = priorScrollBehavior;
      window.removeEventListener("wheel", preventWheelDefault, true);
    }
    const finalMaximum = Math.max(
      0,
      scroller.scrollHeight - scroller.clientHeight,
    );
    return {
      pattern: "realistic",
      startTop,
      endTop: scroller.scrollTop,
      expectedEndTop: position,
      maximum: initialMaximum,
      finalMaximum,
      initialMaximum,
      initialScrollHeight,
      clientWidth: scroller.clientWidth,
      clientHeight: scroller.clientHeight,
      windowWidth: window.innerWidth,
      windowHeight: window.innerHeight,
      scrollHeight: scroller.scrollHeight,
      steps: turns,
      expectedSteps: realisticExpectedSteps(ms, burstMs, pauseMs, tickMs),
      events: turns,
      reversals,
      scrollMovement,
      burstCount,
      burstMs,
      pauseMs,
      eventIntervalMs: tickMs,
      activeMs: roundMs(activeMs),
    };
  }

  async function browseGridWithTelemetry(ms, options = {}) {
    const scroller = findGridScroller();
    const inputProbe = startInputProbe({ scroller });
    const activity = { active: false };
    const realistic = options.pattern === "realistic";
    const frameStats = startFrameStats(
      realistic ? { active: () => activity.active } : {},
    );
    try {
      const result = realistic
        ? await browseGridRealistic(ms, { scroller, activity })
        : await browseGrid(ms, { scroller });
      return {
        ...result,
        inputProbe: inputProbe.stop(),
        frameStats: frameStats.stop(),
        thumbnails: thumbnailReport(),
      };
    } catch (error) {
      inputProbe.stop();
      frameStats.stop();
      throw error;
    }
  }

  /**
   * Measures browsing while an OS-level driver supplies the actual input.
   * The renderer waits for the commanded wheel dose so late input cannot silently vanish.
   */
  async function browseGridExternal(ms, options = {}) {
    const scroller = options.scroller ?? findGridScroller();
    const expectedSteps = options.steps ?? Math.ceil(ms / 16);
    const graceMs = options.graceMs ?? 2000;
    const realistic = options.pattern === "realistic";
    const burstMs = options.burstMs ?? 1200;
    const pauseMs = options.pauseMs ?? 900;
    const activeTailMs = options.activeTailMs ?? 200;
    let inputStarted = null;
    const startTop = scroller.scrollTop;
    const initialMaximum = Math.max(
      0,
      scroller.scrollHeight - scroller.clientHeight,
    );
    const initialScrollHeight = scroller.scrollHeight;
    const inputProbe = startInputProbe({ scroller });
    const frameStats = startFrameStats(
      realistic
        ? {
            active: () => {
              if (inputStarted === null) return false;
              const elapsed = performance.now() - inputStarted;
              return elapsed % (burstMs + pauseMs) < burstMs + activeTailMs;
            },
          }
        : {},
    );
    const waitingStarted = performance.now();
    let started;
    try {
      while (
        inputProbe.counts().events.wheel === 0 &&
        performance.now() - waitingStarted < graceMs
      ) {
        await sleep(5);
      }
      started = performance.now();
      inputStarted = started;
      const minimumEnd = started + ms;
      /**
       * Trusted wheel input may be coalesced by the engine, so the dose length is
       * wall-clock controlled here rather than inferred from renderer event count.
       */
      while (performance.now() < minimumEnd) {
        await sleep(10);
      }
    } catch (error) {
      inputProbe.stop();
      frameStats.stop();
      throw error;
    }
    const probeReport = inputProbe.stop();
    const finalMaximum = Math.max(
      0,
      scroller.scrollHeight - scroller.clientHeight,
    );
    return {
      startTop,
      endTop: scroller.scrollTop,
      maximum: initialMaximum,
      finalMaximum,
      initialMaximum,
      initialScrollHeight,
      clientWidth: scroller.clientWidth,
      clientHeight: scroller.clientHeight,
      windowWidth: window.innerWidth,
      windowHeight: window.innerHeight,
      scrollHeight: scroller.scrollHeight,
      steps: expectedSteps,
      expectedSteps,
      events: probeReport.events.wheel,
      reversals: Math.floor(expectedSteps / 200),
      scrollMovement: probeReport.scroll.movement,
      inputProbe: probeReport,
      frameStats: frameStats.stop(),
      thumbnails: thumbnailReport(),
      externalInput: {
        expectedSteps,
        graceMs,
        elapsedMs: roundMs(performance.now() - started),
        inputWaitMs: roundMs(started - waitingStarted),
      },
    };
  }

  const selectedInteractionCard = () =>
    document.querySelector(`${CARD_SELECTOR}[data-selected="true"]`);
  const cursorInteractionCard = () =>
    document.querySelector(`${CARD_SELECTOR}[data-cursor]`);
  function startInteractionProbe() {
    const started = performance.now();
    let selectionId = selectedInteractionCard()?.dataset.saveId ?? null;
    let cursorId = cursorInteractionCard()?.dataset.saveId ?? null;
    let detailsOpen = Boolean(document.querySelector("[data-save-details]"));
    let detailsLabel =
      document
        .querySelector("[data-save-details]")
        ?.getAttribute("aria-label") ?? null;
    let stopped = false;
    let finalReport = null;
    const pendingNavigationKeys = [];
    const timeOrigin = performance.timeOrigin ?? 0;
    const report = {
      selectionEvents: 0,
      selectionChanges: 0,
      cursorEvents: 0,
      keyboardSelectionEvents: 0,
      detailsOpened: 0,
      detailsClosed: 0,
      resizeEvents: 0,
      inputEvents: [],
      log: [],
    };

    const recordInputEvent = (type, event, detail = {}) => {
      if (report.inputEvents.length >= 200) return null;
      const entry = {
        type,
        atMs: roundMs(performance.now() - started),
        timeStamp: event?.timeStamp ?? null,
        epochMs: event ? eventEpochMs(event) : null,
        receivedEpochMs: epochNow(),
        ...detail,
      };
      report.inputEvents.push(entry);
      return entry;
    };

    const log = (action, detail = {}) => {
      if (report.log.length >= 200) return;
      const entry = {
        action,
        atMs: roundMs(performance.now() - started),
        observedEpochMs: epochNow(),
        ...detail,
      };
      report.log.push(entry);
      requestAnimationFrame((frameTime) => {
        entry.frameEpochMs = timeOrigin + frameTime;
        entry.frameCallbackEpochMs = epochNow();
        requestAnimationFrame((nextFrameTime) => {
          entry.nextFrameEpochMs = timeOrigin + nextFrameTime;
          entry.nextFrameCallbackEpochMs = epochNow();
        });
      });
    };

    const consumePendingNavigationKey = () => {
      const now = performance.now() - started;
      const pending = pendingNavigationKeys.find(
        (entry) => !entry.counted && now - entry.atMs <= 1500,
      );
      if (!pending) return null;
      pending.counted = true;
      return pending;
    };

    const scan = () => {
      if (stopped) return;
      let keyboardEffect = null;
      const nextSelectionId = selectedInteractionCard()?.dataset.saveId ?? null;
      if (nextSelectionId && nextSelectionId !== selectionId) {
        selectionId = nextSelectionId;
        report.selectionChanges += 1;
        log("selection", { id: selectionId });
      }

      const nextCursorId = cursorInteractionCard()?.dataset.saveId ?? null;
      if (nextCursorId && nextCursorId !== cursorId) {
        cursorId = nextCursorId;
        report.cursorEvents += 1;
        keyboardEffect = consumePendingNavigationKey();
        if (keyboardEffect) {
          log("keyboardSelection", { id: cursorId, key: keyboardEffect.key });
        } else {
          log("cursor", { id: cursorId });
        }
      }

      const page = document.querySelector("[data-save-details]");
      const nextDetailsLabel = page?.getAttribute("aria-label") ?? null;
      if (nextDetailsLabel && nextDetailsLabel !== detailsLabel) {
        detailsLabel = nextDetailsLabel;
        keyboardEffect ??= consumePendingNavigationKey();
        log(keyboardEffect ? "keyboardDetailsNavigation" : "detailsTarget", {
          label: detailsLabel,
          key: keyboardEffect?.key,
        });
      }

      const nextDetailsOpen = Boolean(page);
      if (nextDetailsOpen !== detailsOpen) {
        detailsOpen = nextDetailsOpen;
        if (detailsOpen) report.detailsOpened += 1;
        else report.detailsClosed += 1;
        log(detailsOpen ? "detailsOpen" : "detailsClose");
      }
      if (keyboardEffect) report.keyboardSelectionEvents += 1;
    };

    const keyListener = (event) => {
      recordInputEvent(event.type, event, keyboardEventDetail(event));
      const navigationKeys = [
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
      ];
      if (event.type !== "keydown" || !navigationKeys.includes(event.key)) {
        return;
      }
      pendingNavigationKeys.push({
        key: event.key,
        atMs: performance.now() - started,
        counted: false,
      });
    };
    const clickListener = (event) => {
      recordInputEvent("click", event, { clickCount: event.detail });
      const card = event.target?.closest?.(CARD_SELECTOR);
      if (!card) return;
      report.selectionEvents += 1;
      log("clickSelection", {
        id: card.dataset.saveId,
        clickCount: event.detail,
      });
    };
    const resizeListener = (event) => {
      recordInputEvent("resize", event, {
        width: window.innerWidth,
        height: window.innerHeight,
      });
      report.resizeEvents += 1;
      log("windowResize", {
        width: window.innerWidth,
        height: window.innerHeight,
      });
    };
    const mutationObserver = new MutationObserver(scan);
    mutationObserver.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: [
        "aria-activedescendant",
        "aria-label",
        "data-cursor",
        "data-selected",
      ],
    });
    const interval = setInterval(scan, 25);
    for (const type of ["keydown", "keyup"]) {
      window.addEventListener(type, keyListener, {
        capture: true,
        passive: true,
      });
    }
    window.addEventListener("resize", resizeListener, { passive: true });
    window.addEventListener("click", clickListener, {
      capture: true,
      passive: true,
    });

    return {
      stop() {
        if (finalReport) return finalReport;
        scan();
        stopped = true;
        clearInterval(interval);
        mutationObserver.disconnect();
        for (const type of ["keydown", "keyup"]) {
          window.removeEventListener(type, keyListener, true);
        }
        window.removeEventListener("resize", resizeListener);
        window.removeEventListener("click", clickListener, true);
        finalReport = {
          ...report,
          log: [...report.log],
          selectionIdAtEnd: selectionId,
          cursorIdAtEnd: cursorId,
          detailsOpenAtEnd: Boolean(
            document.querySelector("[data-save-details]"),
          ),
          unmatchedNavigationKeys: pendingNavigationKeys.flatMap(
            ({ key, atMs, counted }) =>
              counted ? [] : [{ key, atMs: roundMs(atMs) }],
          ),
        };
        return finalReport;
      },
    };
  }

  function configureInputMode(mode, method) {
    const api = window.__pondBenchInput;
    if (!api) return;
    api.inputMode = mode;
    if (method) api.inputMethod = method;
  }

  async function previewCards(count) {
    const ids = [...document.querySelectorAll(CARD_SELECTOR)]
      .slice(0, count)
      .flatMap((element) =>
        element.dataset.saveId ? [element.dataset.saveId] : [],
      );
    if (ids.length === 0) throw new Error("The grid shows no cards to preview");
    for (const id of ids) {
      await selectCard(id);
      dispatchKey("Enter");
      await waitForSelector("[data-save-details]", 10_000);
      await sleep(800);
      dispatchKey("Escape");
      await waitForSelector(cardSelector(id), 10_000);
    }
    return { count: ids.length, ids };
  }

  function observeFirstCard(options = {}) {
    const timeoutMs = options.timeoutMs ?? 30_000;
    return new Promise((resolve, reject) => {
      let observer = null;
      const timer = setTimeout(() => {
        observer?.disconnect();
        reject(
          new Error(
            `first Library card was not observed within ${timeoutMs} ms`,
          ),
        );
      }, timeoutMs);
      const finish = (alreadyPresent) => {
        clearTimeout(timer);
        observer?.disconnect();
        resolve({
          atMs: roundMs(performance.now()),
          timeOrigin: performance.timeOrigin ?? null,
          alreadyPresent,
        });
      };
      if (document.querySelector(CARD_SELECTOR)) {
        finish(true);
        return;
      }
      observer = new MutationObserver(() => {
        if (document.querySelector(CARD_SELECTOR)) finish(false);
      });
      observer.observe(document, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["data-save-id"],
      });
    });
  }

  Object.defineProperty(window, "__pondBenchInput", {
    configurable: true,
    value: {
      inputMode: "untrusted",
      inputMethod: INPUT_METHOD,
      sleep,
      animationFrame,
      animationFrames,
      waitForSelector,
      cardSelector,
      clickElement,
      dispatchKey,
      selectCard,
      findGridScroller,
      dispatchBenchWheel,
      browseGrid,
      browseGridRealistic,
      browseGridWithTelemetry,
      browseGridExternal,
      configureInputMode,
      previewCards,
      startInputProbe,
      startFrameStats,
      startInteractionProbe,
      thumbnailReport,
      settleGridGeometry,
      settleGridScroll,
      warmGridPagination,
      observeFirstCard,
    },
  });
})();
