/**
 * Records the exact window.pond operations a fresh Library-grid boot and image preview request.
 * Runs the built Electron app in a throwaway sandbox, seeds six synthetic image Saves,
 * reloads with an empty inventory, opens the first preview, and writes the operations used.
 */
const { app } = require("electron");
const { mkdirSync, writeFileSync } = require("node:fs");
const nodePath = require("node:path");
const { setTimeout: sleep } = require("node:timers/promises");
const {
  createSandbox,
  driver,
  keepOffscreen,
  keepPainting,
  openLibrary,
  seedLibrary,
} = require("./harness/driver.cjs");
const { select } = require("./harness/steps.cjs");

process.env.POND_WINDOW_INVENTORY = "1";

const SETTLE_MS = Number(process.env.POND_INVENTORY_SETTLE_MS ?? 5000);
const WINDOW_SIZE = { width: 1440, height: 1000 };
const output = process.argv
  .find((arg) => arg.startsWith("--output="))
  ?.slice("--output=".length);

keepPainting();
app.on("browser-window-created", (_, win) => keepOffscreen(win));

let step = "launch";
const onStep = (name) => {
  step = name;
};
const deadline = setTimeout(
  () => fail(new Error("timed out")),
  Number(process.env.POND_INVENTORY_TIMEOUT_MS ?? 240_000),
);

function fail(error) {
  clearTimeout(deadline);
  console.error(`WINDOW_POND_INVENTORY_FAILED at ${step}`);
  console.error(error?.stack ?? error);
  app.exit(1);
}

function uniqueNames(events, type) {
  return [
    ...new Set(
      events.filter((event) => event.type === type).map((event) => event.name),
    ),
  ].sort((left, right) => left.localeCompare(right));
}

async function until(check, ms, what) {
  const started = Date.now();
  while (Date.now() - started < ms) {
    const value = await check();
    if (value) return value;
    await sleep(500);
  }
  throw new Error(`${what} timed out after ${ms} ms`);
}

async function main() {
  const sandbox = createSandbox("pond-window-inventory-");
  const win = await openLibrary(sandbox, { size: WINDOW_SIZE, onStep });
  const ctx = driver(win, { sandbox, onStep });

  onStep("seed library");
  await seedLibrary(ctx);
  await until(
    async () => {
      const rows = await ctx.query("saves.getMany", { ids: ctx.seed.saves });
      return rows.every((save) => save?.status === "complete");
    },
    120_000,
    "synthetic image processing",
  );

  onStep("reset inventory");
  const hasInventory = await ctx.eval(
    `Boolean(window.__pondInventory?.reset && window.__pondInventory?.snapshot)`,
  );
  if (!hasInventory) {
    throw new Error("window.__pondInventory was not exposed by the preload");
  }
  await ctx.eval(`window.__pondInventory.reset()`);

  onStep("fresh library boot");
  const loaded = new Promise((resolve) => {
    win.webContents.once("did-finish-load", resolve);
  });
  win.webContents.reload();
  await loaded;
  await ctx.waitFor("[data-library-card][data-save-id]", 30_000);
  await sleep(SETTLE_MS);

  onStep("collect boot inventory");
  const events = await ctx.eval(`window.__pondInventory.snapshot()`);
  const cardCount = await ctx.eval(
    `document.querySelectorAll('[data-library-card][data-save-id]').length`,
  );
  if (!Array.isArray(events)) {
    throw new Error(
      "window.__pondInventory.snapshot() did not return an array",
    );
  }

  onStep("open preview");
  await ctx.eval(`window.__pondInventory.reset()`);
  const firstSaveId = await ctx.eval(
    `document.querySelector('[data-library-card][data-save-id]')?.dataset.saveId`,
  );
  if (!firstSaveId) throw new Error("The grid has no card to preview");
  await select(ctx, firstSaveId);
  await ctx.key("Enter");
  await ctx.waitFor("[data-save-details]", 30_000);
  await sleep(1500);
  const previewEvents = await ctx.eval(`window.__pondInventory.snapshot()`);
  if (!Array.isArray(previewEvents)) {
    throw new Error("preview inventory snapshot did not return an array");
  }

  const result = {
    schemaVersion: 1,
    capturedAt: new Date().toISOString(),
    platform: process.platform,
    arch: process.arch,
    electron: process.versions.electron,
    scope:
      "fresh Electron Library-grid boot after seeding six synthetic image Saves and reloading, then opening the first image preview",
    seed: {
      saves: ctx.seed.saves.length,
      folders: ctx.seed.folders.length,
      quickAccessFolders: 2,
    },
    window: WINDOW_SIZE,
    settleMs: SETTLE_MS,
    visibleCards: cardCount,
    summary: {
      events: events.length,
      queries: uniqueNames(events, "query"),
      methods: uniqueNames(events, "method"),
      previewEvents: previewEvents.length,
      previewQueries: uniqueNames(previewEvents, "query"),
      previewMethods: uniqueNames(previewEvents, "method"),
    },
    events,
    previewEvents,
  };
  const json = `${JSON.stringify(result, null, 2)}\n`;
  if (output) {
    mkdirSync(nodePath.dirname(output), { recursive: true });
    writeFileSync(output, json);
  }
  console.log(
    `WINDOW_POND_INVENTORY ${events.length} boot events (${result.summary.queries.length} queries, ${result.summary.methods.length} methods), ${previewEvents.length} preview events`,
  );
  if (!output) console.log(json);
  clearTimeout(deadline);
  app.exit(0);
}

import("../out/main/index.js").catch(fail);
main().catch(fail);
