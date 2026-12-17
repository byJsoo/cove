/* oxlint-disable anti-slop/no-runtime-typeof -- The adapter probes optional webview APIs before the renderer runs. */
/* oxlint-disable no-undef -- Rust substitutes the boot config placeholder before injection. */
(() => {
  const BOOT = __COVE_BOOT_CONFIG__;
  const tauri = window.__TAURI__;
  const invoke = tauri?.core?.invoke?.bind(tauri.core);
  const listeners = new Map();
  const reported = [];
  const ipcTrace = {
    fetchIpc: 0,
    postMessage: 0,
    fetchSchemes: {},
    fetchWrapperInstalled: false,
    postMessageWrapperInstalled: false,
    idleCallbackPolyfilled: false,
  };

  if (typeof window.requestIdleCallback !== "function") {
    ipcTrace.idleCallbackPolyfilled = true;
    window.requestIdleCallback = (callback) => {
      const started = performance.now();
      return setTimeout(() => {
        callback({
          didTimeout: false,
          timeRemaining: () => Math.max(0, 50 - (performance.now() - started)),
        });
      }, 1);
    };
    window.cancelIdleCallback = (id) => clearTimeout(id);
  }

  if (typeof window.fetch === "function") {
    const originalFetch = window.fetch.bind(window);
    window.fetch = (input, init) => {
      try {
        const url = typeof input === "string" ? input : input?.url;
        const scheme = url ? new URL(url).protocol : "";
        if (scheme) {
          ipcTrace.fetchSchemes[scheme] =
            (ipcTrace.fetchSchemes[scheme] ?? 0) + 1;
        }
        if (scheme === "ipc:") ipcTrace.fetchIpc += 1;
        ipcTrace.fetchWrapperInstalled = true;
      } catch {
        /* URL tracing must never change network behavior. */
      }
      return originalFetch(input, init);
    };
  }

  try {
    if (typeof window.ipc?.postMessage === "function") {
      const originalPostMessage = window.ipc.postMessage.bind(window.ipc);
      window.ipc.postMessage = (...args) => {
        ipcTrace.postMessage += 1;
        ipcTrace.postMessageWrapperInstalled = true;
        return originalPostMessage(...args);
      };
    }
  } catch {
    /* The trace is optional; the real IPC object wins. */
  }

  function report(kind, detail) {
    if (!invoke || reported.length >= 200) return;
    const entry = {
      kind,
      detail: String(detail ?? "").slice(0, 2000),
      at: Math.round(performance.now() * 10) / 10,
    };
    reported.push(entry);
    // oxlint-disable-next-line landmines/no-silent-catch -- the entry is already kept locally; a failed IPC report must not recurse.
    invoke("pond_report", { entry }).catch(() => undefined);
  }

  function subscription(name) {
    return (callback) => {
      if (typeof callback !== "function") return () => undefined;
      let callbacks = listeners.get(name);
      if (!callbacks) {
        callbacks = new Set();
        listeners.set(name, callbacks);
      }
      callbacks.add(callback);
      return () => callbacks.delete(callback);
    };
  }

  function emit(name, payload) {
    const callbacks = listeners.get(name);
    if (!callbacks) return false;
    // oxlint-disable-next-line unicorn/no-useless-spread -- copy the set because callbacks may unsubscribe during emission.
    for (const callback of [...callbacks]) callback(payload);
    return true;
  }

  function invokeMethod(name, args = []) {
    if (!invoke) {
      return Promise.reject(new Error("Tauri invoke is unavailable"));
    }
    return invoke("pond_method", { name, args });
  }

  function fireAndForget(name) {
    return (...args) => {
      invokeMethod(name, args).catch((error) => {
        report("method-error", `${name}: ${error?.message ?? error}`);
      });
    };
  }

  function unsupported(name) {
    return () =>
      Promise.reject(
        new Error(`cove-shell does not implement window.pond.${name} yet`),
      );
  }

  const WIRE_DATE_FIELDS = {
    "folders.list": ["createdAt"],
    "settings.get": ["updatedAt"],
    "tags.list": ["createdAt", "lastUsedAt"],
    "tagGroups.list": ["createdAt"],
    "savedViews.list": ["createdAt"],
  };

  function reviveWireDates(name, result) {
    const fields = WIRE_DATE_FIELDS[name];
    if (!fields || !result || typeof result !== "object") return result;
    const rows = Array.isArray(result) ? result : [result];
    for (const row of rows) {
      if (!row || typeof row !== "object") continue;
      for (const field of fields) {
        if (typeof row[field] === "number" && Number.isFinite(row[field])) {
          row[field] = new Date(row[field]);
        }
      }
    }
    return result;
  }

  /**
   * Electron structured-clones task objects whose object literal always owns
   * `interactive`; background tasks have the key with value undefined. Tauri
   * JSON cannot carry undefined, so Rust omits the key and the adapter restores
   * the upstream shape at the renderer boundary. True interactive flags survive
   * as booleans and are never overwritten.
   */
  function restoreWireUndefined(value) {
    if (Array.isArray(value)) {
      for (const item of value) restoreWireUndefined(item);
      return value;
    }
    if (!value || typeof value !== "object") return value;
    for (const item of Object.values(value)) restoreWireUndefined(item);
    if (
      typeof value.op === "string" &&
      typeof value.status === "string" &&
      typeof value.attempts === "number" &&
      typeof value.maxAttempts === "number" &&
      !Object.hasOwn(value, "interactive")
    ) {
      value.interactive = undefined;
    }
    return value;
  }

  function ipcError(error) {
    if (error instanceof Error) return error;
    return new Error(typeof error === "string" ? error : String(error));
  }

  function query(name, input) {
    if (!invoke) {
      return Promise.reject(new Error("Tauri invoke is unavailable"));
    }
    return invoke("pond_query", { name, input }).then(
      (result) => reviveWireDates(name, restoreWireUndefined(result)),
      (error) => {
        throw ipcError(error);
      },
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

  async function benchEvent(name, phase, detail = {}) {
    if (!invoke) throw new Error("Tauri invoke is unavailable");
    await invoke("pond_bench_event", { name, phase, detail });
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

  /**
   * Approximates the Electron harness's effective 120 px wheel steps. WebKitGTK
   * has no equivalent trusted sendInputEvent here, so movement is programmatic
   * and disclosed. Unlike a renderer-paced sleep(16) loop, the schedule is
   * wall-clock driven: rendering work must not silently reduce the input dose.
   */
  async function browseGrid(ms) {
    const scroller = findGridScroller();
    const startTop = scroller.scrollTop;
    const started = performance.now();
    const end = started + ms;
    const tickMs = 16;
    let turns = 0;
    let reversals = 0;
    let maximum = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
    let position = startTop;
    while (performance.now() < end) {
      const elapsed = Math.min(ms, performance.now() - started);
      const dueTurns = Math.floor(elapsed / tickMs) + 1;
      while (turns < dueTurns) {
        const phase = Math.floor(turns / 200);
        const direction = phase % 2 === 0 ? 120 : -120;
        dispatchBenchWheel(scroller, direction);
        maximum = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
        position = Math.max(0, Math.min(maximum, position + direction));
        scroller.scrollTop = position;
        turns += 1;
        if (turns % 200 === 0) reversals += 1;
      }
      await sleep(1);
    }
    return {
      startTop,
      endTop: scroller.scrollTop,
      maximum,
      clientWidth: scroller.clientWidth,
      clientHeight: scroller.clientHeight,
      windowWidth: window.innerWidth,
      windowHeight: window.innerHeight,
      scrollHeight: scroller.scrollHeight,
      steps: turns,
      reversals,
    };
  }

  async function previewCards(count) {
    const ids = [
      ...document.querySelectorAll("[data-library-card][data-save-id]"),
    ]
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

  async function navigateHome() {
    emit("onNavigate", "/");
    await sleep(100);
    await animationFrames(2);
  }

  async function benchScenario(name, work) {
    await benchEvent(name, "start");
    try {
      const result = await work();
      await benchEvent(
        name,
        "end",
        result && typeof result === "object" ? result : {},
      );
      return result;
    } catch (error) {
      await benchEvent(name, "error", {
        message: error?.message ?? String(error),
      }).catch(() => undefined);
      throw error;
    }
  }

  async function runBenchScenarios() {
    const config = BOOT.bench;
    await benchEvent("run", "start", {
      inputTrusted: false,
      inputMethod:
        "untrusted DOM mouse/keyboard/wheel events plus programmatic scrollTop movement",
      settleMs: config.settleMs,
      windowMs: config.windowMs,
      previews: config.previews,
    });
    await waitForSelector("[data-library-card][data-save-id]", 30_000);
    await animationFrames(2);
    await sleep(config.settleMs);
    await benchScenario("window-open", () => sleep(config.windowMs));
    await navigateHome();
    await benchScenario("browsing", () => browseGrid(config.windowMs));
    await navigateHome();
    await benchScenario("previews", () => previewCards(config.previews));
    await benchEvent("window-closed", "skipped", {
      reason:
        "cove-shell exits with the last window and has no tray or hide-instead-of-exit benchmark mode",
    });
    await benchEvent("run", "end");
  }

  const api = {
    systemLocale: BOOT.systemLocale,
    query,
    libraryId() {
      return BOOT.libraryId;
    },
    pathForFile() {
      return "";
    },
    appInfo() {
      return invokeMethod("appInfo");
    },
    machinePace() {
      return invokeMethod("machinePace");
    },
    rendererReady: fireAndForget("rendererReady"),
    sendMenuRecents: fireAndForget("sendMenuRecents"),
    performHaptic: fireAndForget("performHaptic"),
    releaseDecodedImages: fireAndForget("releaseDecodedImages"),
    tx: unsupported("tx"),
    batch: unsupported("batch"),
    undo: unsupported("undo"),
    redo: unsupported("redo"),
    undoStep: unsupported("undoStep"),
    redoStep: unsupported("redoStep"),
    openPreviewWindow: unsupported("openPreviewWindow"),
    configurePreviewWindow: unsupported("configurePreviewWindow"),
    navigatePreviewWindow: unsupported("navigatePreviewWindow"),
    closePreviewWindow: unsupported("closePreviewWindow"),
    openExternal: unsupported("openExternal"),
    revealSave: unsupported("revealSave"),
    openSaveFile: unsupported("openSaveFile"),
  };

  for (const name of [
    "onPrefsChanged",
    "onSyncAction",
    "onNavigate",
    "onOpenFiles",
    "onEditUndoRequested",
    "onEditRedoRequested",
    "onMenuAction",
    "onNavigationSwipe",
    "onShortcutAction",
    "onMenuOpenSave",
    "onEagleImportProgress",
    "onArenaLinkProgress",
    "onFullScreenChange",
    "onMachinePace",
    "onNoteLock",
    "onSyncStatus",
    "onStorageStatus",
    "onUpdateNotice",
    "onLibrarySwitch",
    "onNotifications",
    "onFish",
    "onFishOpen",
    "onAgentFilter",
    "onAgentCite",
    "onAgentOverlay",
    "onPreviewNeighborRequested",
    "onSessionImported",
    "onSessionImportFailed",
    "onReactScanToggle",
  ]) {
    api[name] = subscription(name);
  }

  window.addEventListener("error", (event) => {
    const stack = event.error?.stack ? `\n${event.error.stack}` : "";
    report("window-error", `${event.message ?? "unknown error"}${stack}`);
  });
  window.addEventListener("unhandledrejection", (event) => {
    const reason = event.reason;
    report(
      "unhandled-rejection",
      reason?.stack ?? reason?.message ?? String(reason),
    );
  });

  async function writeBootReport() {
    if (!invoke || !BOOT.reportPath || writeBootReport.done) return;
    writeBootReport.done = true;
    try {
      const report = await invoke("pond_boot_report");
      report.dom = {
        url: location.href,
        title: document.title,
        readyState: document.readyState,
        cardCount: document.querySelectorAll("[data-library-card]").length,
        detailsCount: document.querySelectorAll("[data-save-details]").length,
        rootChildren: document.getElementById("root")?.childElementCount ?? 0,
        bootState:
          document.getElementById("boot")?.getAttribute("data-state") ?? null,
        bodyText: document.body?.innerText?.slice(0, 4000) ?? "",
      };
      report.adapterReports = window.__covePondAdapter?.reported?.() ?? [];
      report.ipcTrace = {
        ...ipcTrace,
        fetchSchemes: { ...ipcTrace.fetchSchemes },
      };
      await invoke("pond_write_boot_report", { report });
      if (BOOT.exitAfterReport) await invoke("pond_exit");
    } catch (error) {
      report("boot-report-error", error?.stack ?? error?.message ?? error);
    }
  }

  async function runBenchAndReport() {
    try {
      await runBenchScenarios();
    } catch (error) {
      report("bench-error", error?.stack ?? error?.message ?? error);
      await benchEvent("run", "error", {
        message: error?.message ?? String(error),
      }).catch(() => undefined);
    }
    /** The external sampler polls the marker file; do not exit in the same tick as the final boundary. */
    await sleep(250);
    await writeBootReport();
  }

  if (BOOT.reportPath) {
    if (BOOT.bench) {
      // oxlint-disable-next-line typescript/use-unknown-in-catch-callback-variable -- plain JavaScript cannot annotate the rejection as unknown.
      runBenchAndReport().catch((error) => {
        report("bench-error", error?.message ?? error);
      });
    } else {
      setTimeout(() => {
        // oxlint-disable-next-line typescript/use-unknown-in-catch-callback-variable -- plain JavaScript cannot annotate the rejection as unknown.
        writeBootReport().catch((error) => {
          report("boot-report-error", error?.message ?? error);
        });
      }, BOOT.reportMs ?? 12_000);
    }
  }

  Object.defineProperty(window, "pond", { value: api });
  Object.defineProperty(window, "__pondShell", { value: BOOT.shellHint });
  Object.defineProperty(window, "__covePondAdapter", {
    value: {
      emit,
      boot: BOOT,
      reported: () => reported.map((entry) => ({ ...entry })),
    },
  });
})();
