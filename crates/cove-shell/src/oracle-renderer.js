/* oxlint-disable anti-slop/no-runtime-typeof -- Oracle serialization preserves runtime value types across IPC and JSON. */
/* oxlint-disable no-undef -- Rust substitutes the oracle config and format placeholders before injection. */
/**
 * Renderer-boundary oracle runner. Injected as a second webview initialization
 * script after adapter.js, so every scenario goes through the real
 * window.pond.query adapter path (Date revival and IPC error conversion included).
 * The shared upstream format module is embedded verbatim behind a CommonJS shim so
 * typed-value encoding cannot drift from the comparator's decoder.
 */
(() => {
  if (window.__pondOracleRenderer) return;
  window.__pondOracleRenderer = true;

  const CONFIG = __COVE_ORACLE_CONFIG__;

  const format = (() => {
    const module = { exports: {} };
    // oxlint-disable-next-line no-unused-vars, unicorn/consistent-function-scoping -- the injected format module calls require() only inside helpers the renderer never exercises.
    const require = () => ({});
    // oxlint-disable-next-line no-unused-expressions -- Rust substitutes the shared format module source at this line.
    __COVE_ORACLE_FORMAT__;
    return module.exports;
  })();

  const {
    containsOracleRef,
    encodeOracleValue,
    resolveOracleRefs,
    serializeError,
  } = format;

  const invoke = window.__TAURI__?.core?.invoke?.bind(window.__TAURI__.core);

  function sleep(ms) {
    return new Promise((resolve) => {
      setTimeout(resolve, ms);
    });
  }

  async function finish(report) {
    try {
      if (!invoke) throw new Error("Tauri invoke is unavailable");
      await invoke("pond_oracle_finish", { report });
    } catch (error) {
      // oxlint-disable-next-line no-console -- the finish IPC failing leaves stderr as the only reporting path; the Rust watchdog still bounds the run.
      console.error("cove renderer oracle could not report", error);
    }
  }

  async function waitForDocumentReady(ms) {
    const started = performance.now();
    while (
      document.readyState !== "complete" &&
      performance.now() - started < ms
    ) {
      await sleep(100);
    }
    return document.readyState;
  }

  async function readSurfaceSignature() {
    const probes = [
      ["saves.listPage", { limit: 500 }],
      ["saves.queryIds", {}],
      ["saves.sidebarCounts", {}],
      ["queue.summary", {}],
    ];
    const probe = {};
    for (const [operation, input] of probes) {
      try {
        probe[operation] = encodeOracleValue(
          await window.pond.query(operation, input),
        );
      } catch (error) {
        probe[operation] = { error: serializeError(error) };
      }
    }
    return JSON.stringify(probe);
  }

  async function waitForStableReadSurface(timeoutMs, pollMs) {
    if (
      !Number.isFinite(timeoutMs) ||
      timeoutMs < 0 ||
      !Number.isFinite(pollMs) ||
      pollMs <= 0
    ) {
      throw new Error(
        "oracle settle timeout must be non-negative and the poll interval positive",
      );
    }
    const started = Date.now();
    let previous = null;
    let consecutiveMatches = 0;
    let probes = 0;
    while (Date.now() - started <= timeoutMs) {
      const signature = await readSurfaceSignature();
      probes += 1;
      if (signature === previous) {
        consecutiveMatches += 1;
        if (consecutiveMatches >= 2) {
          return {
            settled: true,
            probes,
            elapsedMs: Date.now() - started,
            pollMs,
            timeoutMs,
          };
        }
      } else {
        consecutiveMatches = 0;
      }
      previous = signature;
      await sleep(pollMs);
    }
    return {
      settled: false,
      probes,
      elapsedMs: Date.now() - started,
      pollMs,
      timeoutMs,
    };
  }

  function scenarioRecord(scenario, inputPresent, inputTemplate) {
    return {
      id: scenario.id,
      operation: scenario.operation,
      inputTemplatePresent: inputPresent,
      inputTemplate: inputTemplate ?? null,
      inputTemplateUsesImplementationValues: inputPresent
        ? containsOracleRef(inputTemplate)
        : false,
      input: {
        presence: inputPresent ? "present" : "absent",
        value: null,
      },
      invoked: false,
      outcome: "not_run",
    };
  }

  async function runScenarioMatrix(matrix) {
    const outputs = new Map();
    const records = [];
    for (const scenario of matrix.scenarios) {
      const inputPresent = scenario.input !== undefined;
      const inputTemplate = inputPresent ? scenario.input : undefined;
      const record = scenarioRecord(scenario, inputPresent, inputTemplate);
      records.push(record);
      const resolved = inputPresent
        ? resolveOracleRefs(inputTemplate, outputs)
        : { ok: true, value: undefined };
      if (!resolved.ok) {
        record.outcome = "resolution_error";
        record.error = {
          name: "OracleResolutionError",
          message: resolved.reason,
        };
        continue;
      }
      if (inputPresent) record.input.value = encodeOracleValue(resolved.value);
      record.invoked = true;
      const repeat =
        Number.isInteger(scenario.repeat) && scenario.repeat > 0
          ? Math.min(scenario.repeat, 1000)
          : 1;
      if (repeat !== 1) record.repeat = repeat;
      const started = performance.now();
      try {
        let output;
        for (let index = 0; index < repeat; index += 1) {
          output = inputPresent
            ? await window.pond.query(scenario.operation, resolved.value)
            : await window.pond.query(scenario.operation);
        }
        record.outcome = "success";
        record.output = encodeOracleValue(output);
        outputs.set(scenario.id, { output });
      } catch (error) {
        record.outcome = "error";
        record.error = serializeError(error);
      }
      record.ms =
        Math.round(((performance.now() - started) / repeat) * 100) / 100;
    }
    return records;
  }

  async function main() {
    if (typeof window.pond?.query !== "function") {
      await finish({
        error:
          "window.pond.query is unavailable; the adapter initialization script did not run first",
      });
      return;
    }
    await waitForDocumentReady(CONFIG.documentReadyTimeoutMs ?? 30_000);
    const stabilization = await waitForStableReadSurface(
      CONFIG.settleTimeoutMs,
      CONFIG.settlePollMs,
    );
    const scenarios = await runScenarioMatrix(CONFIG.matrix);
    await finish({
      scenarios,
      stabilization,
      renderer: {
        url: location.href,
        title: document.title,
        readyState: document.readyState,
        userAgent: navigator.userAgent,
        cardCount: document.querySelectorAll("[data-library-card]").length,
        detailsCount: document.querySelectorAll("[data-save-details]").length,
      },
    });
  }

  // oxlint-disable-next-line typescript/use-unknown-in-catch-callback-variable -- plain JavaScript cannot annotate the rejection as unknown.
  main().catch((error) => {
    // oxlint-disable-next-line landmines/no-silent-catch -- finish already logged its failure; the watchdog still bounds the process.
    finish({ error: error?.stack ?? error?.message ?? String(error) }).catch(
      () => undefined,
    );
  });
})();
