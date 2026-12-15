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

  function query(name, input = {}) {
    if (!invoke) {
      return Promise.reject(new Error("Tauri invoke is unavailable"));
    }
    return invoke("pond_query", { name, input });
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

  if (BOOT.reportPath) {
    setTimeout(() => {
      // oxlint-disable-next-line typescript/use-unknown-in-catch-callback-variable -- plain JavaScript cannot annotate the rejection as unknown.
      writeBootReport().catch((error) => {
        report("boot-report-error", error?.message ?? error);
      });
    }, BOOT.reportMs ?? 12_000);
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
