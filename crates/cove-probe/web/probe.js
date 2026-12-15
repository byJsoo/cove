/* oxlint-disable anti-slop/no-runtime-typeof -- The probe measures optional runtime webview APIs. */
const ui = {
  run: document.querySelector("#run"),
  save: document.querySelector("#save"),
  status: document.querySelector("#status"),
  runtime: document.querySelector("#runtime-results"),
  protocol: document.querySelector("#protocol-results"),
  media: document.querySelector("#media-results"),
  storage: document.querySelector("#storage-results"),
  ipc: document.querySelector("#ipc-results"),
  clipboard: document.querySelector("#clipboard-results"),
  drop: document.querySelector("#drop-results"),
  report: document.querySelector("#report-json"),
  writeText: document.querySelector("#clipboard-write-text"),
  readText: document.querySelector("#clipboard-read-text"),
  writeImage: document.querySelector("#clipboard-write-image"),
  readClipboard: document.querySelector("#clipboard-read"),
  dropZone: document.querySelector("#drop-zone"),
};

let nativeDropListenersReady = false;
let report = emptyReport();

function emptyReport() {
  return {
    schemaVersion: 1,
    startedAt: null,
    completedAt: null,
    bootstrap: null,
    runtime: null,
    storage: null,
    serviceWorker: null,
    loopbackServiceWorker: null,
    customProtocol: null,
    codecs: null,
    media: null,
    ipc: null,
    clipboard: {
      api: navigator.clipboard !== undefined,
      clipboardItem: window.ClipboardItem !== undefined,
      manual: {},
    },
    fileDrop: {
      native: { listenerReady: nativeDropListenersReady, events: [] },
      dom: { enter: 0, over: 0, drop: 0, leave: 0, files: 0, types: [] },
    },
    errors: [],
  };
}

function applyTheme() {
  const dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}

applyTheme();
window
  .matchMedia("(prefers-color-scheme: dark)")
  .addEventListener("change", applyTheme);

function errorText(error) {
  if (!error) return "Unknown error";
  if (typeof error === "string") return error;
  return error.message || String(error);
}

function setStatus(text) {
  ui.status.textContent = text;
}

function invoke(command, args) {
  if (!window.__TAURI__?.core?.invoke) {
    throw new Error("The Tauri invoke API is unavailable.");
  }
  return window.__TAURI__.core.invoke(command, args);
}

function valueText(value) {
  if (typeof value === "string") return value;
  if (
    typeof value === "number" ||
    typeof value === "boolean" ||
    value === null ||
    value === undefined
  )
    return String(value);
  return JSON.stringify(value);
}

function rowsFrom(object) {
  if (!object) return [["Status", "No Data"]];
  return Object.entries(object).map(([name, value]) => [
    name,
    valueText(value),
  ]);
}

function renderRows(element, rows) {
  element.classList.remove("empty");
  element.textContent = "";
  for (const [name, value] of rows) {
    const row = document.createElement("div");
    row.className = "result-row";
    const label = document.createElement("div");
    label.className = "name";
    label.textContent = name;
    const result = document.createElement("div");
    result.className = "value";
    result.textContent = value;
    row.append(label, result);
    element.append(row);
  }
}

function renderReport() {
  ui.report.textContent = JSON.stringify(report, null, 2);
}

function recordError(area, error) {
  report.errors.push({ area, error: errorText(error) });
}

function delay(ms) {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

function withTimeout(promise, ms, label) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`${label} timed out`)), ms);
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}

function waitForEvent(target, resolveEvents, rejectEvents, ms, label) {
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      for (const name of resolveEvents)
        target.removeEventListener(name, onResolve);
      for (const name of rejectEvents)
        target.removeEventListener(name, onReject);
      clearTimeout(timer);
    };
    const onResolve = (event) => {
      cleanup();
      resolve(event);
    };
    const onReject = (event) => {
      cleanup();
      reject(new Error(`${label} failed`));
    };
    const timer = setTimeout(() => {
      cleanup();
      reject(new Error(`${label} timed out`));
    }, ms);
    for (const name of resolveEvents)
      target.addEventListener(name, onResolve, { once: true });
    for (const name of rejectEvents)
      target.addEventListener(name, onReject, { once: true });
  });
}

function idbRequest(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () =>
      reject(request.error || new Error("IndexedDB request failed"));
  });
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
}

function round(value, digits = 2) {
  return Number(value.toFixed(digits));
}

function encodeMediaName(name) {
  return name.split("/").map(encodeURIComponent).join("/");
}

function mediaUrl(prefix, name) {
  return `${prefix}/${encodeMediaName(name)}`;
}

async function probeWorker() {
  if (typeof Worker === "undefined") return { available: false };
  try {
    const source = "onmessage=(event)=>postMessage(event.data+1)";
    const url = URL.createObjectURL(
      new Blob([source], { type: "text/javascript" }),
    );
    const worker = new Worker(url);
    try {
      const response = new Promise((resolve, reject) => {
        worker.onmessage = (event) => resolve(event.data);
        worker.onerror = () => reject(new Error("Worker message failed"));
      });
      worker.postMessage(1);
      return {
        available: true,
        echo: await withTimeout(response, 2000, "Worker probe"),
      };
    } finally {
      worker.terminate();
      URL.revokeObjectURL(url);
    }
  } catch (error) {
    return { available: true, error: errorText(error) };
  }
}

async function probeWebGpuCompute(adapter) {
  const device = await adapter.requestDevice();
  try {
    const input = new Float32Array([1, 2, 3, 4]);
    const byteLength = input.byteLength;
    const shader = device.createShaderModule({
      code: `
        @group(0) @binding(0) var<storage, read> inputValues: array<f32>;
        @group(0) @binding(1) var<storage, read_write> outputValues: array<f32>;
        @compute @workgroup_size(4)
        fn main(@builtin(global_invocation_id) globalId: vec3<u32>) {
          outputValues[globalId.x] = inputValues[globalId.x] * 2.0;
        }
      `,
    });
    const pipeline = device.createComputePipeline({
      layout: "auto",
      compute: { module: shader, entryPoint: "main" },
    });
    const inputBuffer = device.createBuffer({
      size: byteLength,
      usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST,
    });
    const outputBuffer = device.createBuffer({
      size: byteLength,
      usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC,
    });
    const readbackBuffer = device.createBuffer({
      size: byteLength,
      usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST,
    });
    device.queue.writeBuffer(inputBuffer, 0, input);
    const bindGroup = device.createBindGroup({
      layout: pipeline.getBindGroupLayout(0),
      entries: [
        { binding: 0, resource: { buffer: inputBuffer } },
        { binding: 1, resource: { buffer: outputBuffer } },
      ],
    });
    const encoder = device.createCommandEncoder();
    const pass = encoder.beginComputePass();
    pass.setPipeline(pipeline);
    pass.setBindGroup(0, bindGroup);
    pass.dispatchWorkgroups(1);
    pass.end();
    encoder.copyBufferToBuffer(outputBuffer, 0, readbackBuffer, 0, byteLength);
    device.queue.submit([encoder.finish()]);
    await readbackBuffer.mapAsync(GPUMapMode.READ);
    const output = Array.from(
      new Float32Array(readbackBuffer.getMappedRange().slice(0)),
    );
    readbackBuffer.unmap();
    return {
      ok: output.join(",") === "2,4,6,8",
      output,
    };
  } finally {
    device.destroy?.();
  }
}

async function probeWebGpu() {
  if (!navigator.gpu) return { api: false };
  try {
    const adapter = await withTimeout(
      navigator.gpu.requestAdapter(),
      3000,
      "WebGPU adapter request",
    );
    const result = {
      api: true,
      adapter: Boolean(adapter),
      info: adapter?.info
        ? {
            architecture: adapter.info.architecture,
            device: adapter.info.device,
            vendor: adapter.info.vendor,
          }
        : null,
    };
    if (adapter) {
      try {
        result.compute = await withTimeout(
          probeWebGpuCompute(adapter),
          4000,
          "WebGPU compute probe",
        );
      } catch (error) {
        result.compute = { ok: false, error: errorText(error) };
      }
    }
    return result;
  } catch (error) {
    return { api: true, adapter: false, error: errorText(error) };
  }
}

function probeCanvasFeatures() {
  const webglCanvas = document.createElement("canvas");
  const webgl2Canvas = document.createElement("canvas");
  return {
    webgl: Boolean(webglCanvas.getContext("webgl")),
    webgl2: Boolean(webgl2Canvas.getContext("webgl2")),
    offscreenCanvas: typeof OffscreenCanvas !== "undefined",
    createImageBitmap: typeof createImageBitmap !== "undefined",
    imageDecoder: typeof ImageDecoder !== "undefined",
  };
}

async function probeIndexedDb() {
  if (!window.indexedDB) return { api: false };
  const name = "cove-probe-storage";
  try {
    const open = indexedDB.open(name, 1);
    open.onupgradeneeded = () => {
      open.result.createObjectStore("kv");
    };
    const db = await idbRequest(open);
    const write = db
      .transaction("kv", "readwrite")
      .objectStore("kv")
      .put("ok", "probe");
    await idbRequest(write);
    const read = db
      .transaction("kv", "readonly")
      .objectStore("kv")
      .get("probe");
    const value = await idbRequest(read);
    db.close();
    await idbRequest(indexedDB.deleteDatabase(name));
    return { api: true, writeRead: value === "ok" };
  } catch (error) {
    return { api: true, error: errorText(error) };
  }
}

function probeWebStorage(kind) {
  const storage = window[kind];
  if (!storage) return { api: false };
  try {
    storage.setItem("cove-probe", "ok");
    const value = storage.getItem("cove-probe");
    storage.removeItem("cove-probe");
    return { api: true, writeRead: value === "ok" };
  } catch (error) {
    return { api: true, error: errorText(error) };
  }
}

async function probeStorage() {
  return {
    localStorage: probeWebStorage("localStorage"),
    sessionStorage: probeWebStorage("sessionStorage"),
    indexedDb: await probeIndexedDb(),
    cookieEnabled: navigator.cookieEnabled,
  };
}

async function probeRuntime() {
  const [worker, webgpu, storage] = await Promise.all([
    probeWorker(),
    probeWebGpu(),
    probeStorage(),
  ]);
  return {
    href: window.location.href,
    origin: window.location.origin,
    protocol: window.location.protocol,
    userAgent: navigator.userAgent,
    platform: navigator.platform,
    language: navigator.language,
    hardwareConcurrency: navigator.hardwareConcurrency,
    deviceMemory: navigator.deviceMemory ?? null,
    serviceWorkerApi: "serviceWorker" in navigator,
    worker,
    webgpu,
    canvas: probeCanvasFeatures(),
    clipboardApi: navigator.clipboard !== undefined,
    clipboardItem: window.ClipboardItem !== undefined,
    storage,
  };
}

async function probeDirectServiceWorker() {
  if (!("serviceWorker" in navigator)) {
    return { api: false };
  }
  let frame;
  try {
    const registration = await navigator.serviceWorker.register("./sw.js");
    await navigator.serviceWorker.ready;
    frame = document.createElement("iframe");
    frame.className = "probe-frame";
    const loaded = waitForEvent(
      frame,
      ["load"],
      ["error"],
      5000,
      "direct service worker frame",
    );
    frame.src = "./sw-ping";
    document.body.append(frame);
    await loaded;
    let text = "";
    let frameReadError;
    try {
      text = frame.contentDocument?.body?.textContent?.trim() || "";
    } catch (error) {
      frameReadError = errorText(error);
    }
    return {
      api: true,
      registered: Boolean(registration),
      scope: registration.scope,
      controller: Boolean(navigator.serviceWorker.controller),
      controlledByServiceWorker: text === "direct service worker ok",
      text,
      frameReadError,
    };
  } catch (error) {
    return { api: true, error: errorText(error) };
  } finally {
    frame?.remove();
  }
}

function probeLoopbackServiceWorker(url) {
  return new Promise((resolve) => {
    const expectedOrigin = new URL(url).origin;
    const timer = setTimeout(() => {
      cleanup();
      resolve({ error: "Loopback probe timed out" });
    }, 8000);
    const onMessage = (event) => {
      if (
        event.origin !== expectedOrigin ||
        event.data?.type !== "cove-loopback-sw-result"
      )
        return;
      cleanup();
      resolve({ origin: event.origin, ...event.data.result });
    };
    const cleanup = () => {
      clearTimeout(timer);
      window.removeEventListener("message", onMessage);
      frame.remove();
    };
    window.addEventListener("message", onMessage);
    const frame = document.createElement("iframe");
    frame.className = "probe-frame";
    frame.src = url;
    document.body.append(frame);
  });
}

async function fetchProbe(url) {
  const result = { url };
  try {
    const response = await fetch(url, { cache: "no-store" });
    const bytes = await response.arrayBuffer();
    result.full = {
      status: response.status,
      ok: response.ok,
      bytes: bytes.byteLength,
      contentType: response.headers.get("content-type"),
      acceptRanges: response.headers.get("accept-ranges"),
      host: response.headers.get("x-cove-host"),
    };
  } catch (error) {
    result.full = { error: errorText(error) };
  }
  try {
    const response = await fetch(url, {
      cache: "no-store",
      headers: { range: "bytes=0-31" },
    });
    const bytes = await response.arrayBuffer();
    result.range = {
      status: response.status,
      ok: response.ok,
      bytes: bytes.byteLength,
      contentRange: response.headers.get("content-range"),
      contentLength: response.headers.get("content-length"),
    };
  } catch (error) {
    result.range = { error: errorText(error) };
  }
  return result;
}

async function probeCustomProtocol(bootstrap) {
  const fixture = bootstrap.fixtures.includes("image.png")
    ? "image.png"
    : bootstrap.fixtures[0];
  if (!fixture) return { error: "No fixture files are available" };
  const candidates = [
    ["saveHost", bootstrap.media.save_host_prefix],
    ["localhostHost", bootstrap.media.localhost_prefix],
  ];
  const results = {};
  for (const [name, prefix] of candidates) {
    results[name] = await fetchProbe(mediaUrl(prefix, fixture));
  }
  return results;
}

async function codecEntries() {
  const entries = [
    ["h264", "video", 'video/mp4; codecs="avc1.42E01E"'],
    ["hevc", "video", 'video/mp4; codecs="hvc1.1.6.L93.B0"'],
    ["vp9", "video", 'video/webm; codecs="vp9"'],
    ["av1", "video", 'video/webm; codecs="av01.0.04M.08"'],
    ["aac", "audio", 'audio/mp4; codecs="mp4a.40.2"'],
    ["mp3", "audio", "audio/mpeg"],
  ];
  const results = {};
  for (const [name, type, contentType] of entries) {
    const element = document.createElement(type);
    const result = { canPlayType: element.canPlayType(contentType) || "no" };
    if (navigator.mediaCapabilities) {
      try {
        const configuration =
          type === "video"
            ? {
                type: "file",
                video: {
                  contentType,
                  width: 160,
                  height: 90,
                  bitrate: 100_000,
                  framerate: 12,
                },
              }
            : {
                type: "file",
                audio: {
                  contentType,
                  channels: "2",
                  bitrate: 48_000,
                  samplerate: 44_100,
                },
              };
        const info =
          await navigator.mediaCapabilities.decodingInfo(configuration);
        result.mediaCapabilities = {
          supported: info.supported,
          smooth: info.smooth,
          powerEfficient: info.powerEfficient,
        };
      } catch (error) {
        result.mediaCapabilities = { error: errorText(error) };
      }
    } else {
      result.mediaCapabilities = { api: false };
    }
    results[name] = result;
  }
  return results;
}

function mediaCard(name, element) {
  const card = document.createElement("div");
  card.className = "media-card";
  const copy = document.createElement("div");
  copy.className = "media-copy";
  const title = document.createElement("strong");
  title.textContent = name;
  const detail = document.createElement("span");
  detail.textContent = "Loading";
  copy.append(title, detail);
  if (element) card.append(element);
  card.append(copy);
  ui.media.append(card);
  return detail;
}

function canvasTaintCheck(image) {
  try {
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, image.naturalWidth);
    canvas.height = Math.max(1, image.naturalHeight);
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0);
    context.getImageData(0, 0, 1, 1);
    return { tainted: false };
  } catch (error) {
    return { tainted: true, error: errorText(error) };
  }
}

async function probeImage(name, url) {
  const image = new Image();
  image.alt = name;
  const detail = mediaCard(name, image);
  const result = { kind: "image", name, url };
  image.src = url;
  try {
    await waitForEvent(image, ["load"], ["error"], 5000, `${name} image load`);
    result.loaded = true;
    result.width = image.naturalWidth;
    result.height = image.naturalHeight;
    if (image.decode !== undefined) {
      try {
        await image.decode();
        result.decode = true;
      } catch (error) {
        result.decode = false;
        result.decodeError = errorText(error);
      }
    }
    result.canvas = canvasTaintCheck(image);
    const corsImage = new Image();
    corsImage.crossOrigin = "anonymous";
    corsImage.src = url;
    try {
      await waitForEvent(
        corsImage,
        ["load"],
        ["error"],
        5000,
        `${name} CORS image load`,
      );
      result.corsCanvas = canvasTaintCheck(corsImage);
    } catch (error) {
      result.corsCanvas = { error: errorText(error) };
    }
    detail.textContent = `${result.width} × ${result.height}`;
  } catch (error) {
    result.loaded = false;
    result.error = errorText(error);
    detail.textContent = "Image Failed";
  }
  return result;
}

async function probeVideo(name, url) {
  const video = document.createElement("video");
  video.controls = true;
  video.muted = true;
  video.playsInline = true;
  video.preload = "metadata";
  const detail = mediaCard(name, video);
  const result = { kind: "video", name, url };
  video.src = url;
  try {
    await waitForEvent(
      video,
      ["loadedmetadata"],
      ["error"],
      6000,
      `${name} metadata`,
    );
    result.metadata = {
      duration: round(video.duration, 3),
      width: video.videoWidth,
      height: video.videoHeight,
    };
    if (Number.isFinite(video.duration) && video.duration > 0.1) {
      video.currentTime = Math.min(0.5, video.duration / 2);
      try {
        await waitForEvent(video, ["seeked"], ["error"], 4000, `${name} seek`);
        result.seek = { ok: true, position: round(video.currentTime, 3) };
      } catch (error) {
        result.seek = { ok: false, error: errorText(error) };
      }
    }
    try {
      await withTimeout(
        Promise.resolve(video.play()),
        2500,
        `${name} playback`,
      );
      const startPosition = video.currentTime;
      await delay(500);
      const position = video.currentTime;
      result.play = {
        ok: !video.paused,
        startPosition: round(startPosition, 3),
        position: round(position, 3),
        advanced: position > startPosition + 0.05,
      };
      video.pause();
    } catch (error) {
      result.play = { ok: false, error: errorText(error) };
    }
    detail.textContent = `${video.videoWidth} × ${video.videoHeight}, ${round(video.duration, 2)} s`;
  } catch (error) {
    result.error = errorText(error);
    detail.textContent = "Video Failed";
  }
  return result;
}

async function probeAudio(name, url) {
  const audio = document.createElement("audio");
  audio.controls = true;
  audio.muted = true;
  audio.preload = "metadata";
  const detail = mediaCard(name, audio);
  const result = { kind: "audio", name, url };
  audio.src = url;
  try {
    await waitForEvent(
      audio,
      ["loadedmetadata"],
      ["error"],
      5000,
      `${name} audio metadata`,
    );
    result.metadata = { duration: round(audio.duration, 3) };
    try {
      await withTimeout(
        Promise.resolve(audio.play()),
        2500,
        `${name} audio playback`,
      );
      const startPosition = audio.currentTime;
      await delay(500);
      const position = audio.currentTime;
      result.play = {
        ok: !audio.paused,
        startPosition: round(startPosition, 3),
        position: round(position, 3),
        advanced: position > startPosition + 0.05,
      };
      audio.pause();
    } catch (error) {
      result.play = { ok: false, error: errorText(error) };
    }
    detail.textContent = `${round(audio.duration, 2)} s`;
  } catch (error) {
    result.error = errorText(error);
    detail.textContent = "Audio Failed";
  }
  return result;
}

async function probeMedia(bootstrap) {
  ui.media.textContent = "";
  const prefix = bootstrap.media.save_host_prefix;
  const images = bootstrap.fixtures.filter((name) =>
    /\.(png|jpe?g|webp|gif|heic|avif)$/i.test(name),
  );
  const videos = bootstrap.fixtures.filter((name) =>
    /\.(mp4|webm|mov)$/i.test(name),
  );
  const audio = bootstrap.fixtures.filter((name) =>
    /\.(m4a|mp3|wav)$/i.test(name),
  );
  const results = [];
  for (const name of images)
    results.push(await probeImage(name, mediaUrl(prefix, name)));
  for (const name of videos)
    results.push(await probeVideo(name, mediaUrl(prefix, name)));
  for (const name of audio)
    results.push(await probeAudio(name, mediaUrl(prefix, name)));
  return {
    fixtureCount: bootstrap.fixtures.length,
    imageCount: images.length,
    videoCount: videos.length,
    audioCount: audio.length,
    results,
  };
}

const IPC_SAMPLE_COUNT = 7;

function ipcMeasurement(size, samples) {
  return {
    bytes: size,
    medianMs: round(median(samples), 3),
    minMs: round(Math.min(...samples), 3),
    maxMs: round(Math.max(...samples), 3),
    samplesMs: samples.map((sample) => round(sample, 3)),
  };
}

async function measureJsonIpc(size) {
  const payload = "x".repeat(size);
  await invoke("ipc_echo", { payload });
  const samples = [];
  for (let index = 0; index < IPC_SAMPLE_COUNT; index += 1) {
    const started = performance.now();
    const echoed = await invoke("ipc_echo", { payload });
    samples.push(performance.now() - started);
    if (echoed !== size)
      throw new Error("The JSON IPC echo length did not match");
  }
  return ipcMeasurement(size, samples);
}

async function measureRawIpc(size) {
  const payload = new Uint8Array(size).fill(1);
  await invoke("ipc_echo_raw", payload);
  const samples = [];
  for (let index = 0; index < IPC_SAMPLE_COUNT; index += 1) {
    const started = performance.now();
    const echoed = await invoke("ipc_echo_raw", payload);
    samples.push(performance.now() - started);
    if (echoed !== size)
      throw new Error("The raw IPC echo length did not match");
  }
  return ipcMeasurement(size, samples);
}

async function probeIpc() {
  const result = { json: [], raw: [] };
  const kib = 1024;
  const mib = 1024 * kib;
  for (const size of [kib, 64 * kib, mib]) {
    try {
      result.json.push(await measureJsonIpc(size));
    } catch (error) {
      result.json.push({ bytes: size, error: errorText(error) });
    }
  }
  for (const size of [kib, 64 * kib, mib, 8 * mib]) {
    try {
      result.raw.push(await measureRawIpc(size));
    } catch (error) {
      result.raw.push({ bytes: size, error: errorText(error) });
    }
  }
  return result;
}

function updateManualResults() {
  renderRows(ui.clipboard, rowsFrom(report.clipboard.manual));
  renderRows(ui.drop, [
    ["Native Listener", valueText(report.fileDrop.native.listenerReady)],
    ["Native Events", valueText(report.fileDrop.native.events)],
    [
      "DOM Counts",
      valueText({
        enter: report.fileDrop.dom.enter,
        over: report.fileDrop.dom.over,
        drop: report.fileDrop.dom.drop,
        leave: report.fileDrop.dom.leave,
        files: report.fileDrop.dom.files,
      }),
    ],
    ["DOM Types", valueText(report.fileDrop.dom.types)],
  ]);
  renderReport();
}

async function clipboardAction(name, action) {
  try {
    report.clipboard.manual[name] = await action();
  } catch (error) {
    report.clipboard.manual[name] = { error: errorText(error) };
  }
  updateManualResults();
}

function setupClipboardButtons() {
  ui.writeText.addEventListener("click", () => {
    void clipboardAction("writeText", async () => {
      const text = `Cove clipboard probe ${Date.now()}`;
      await navigator.clipboard.writeText(text);
      return { ok: true };
    });
  });
  ui.readText.addEventListener("click", () => {
    void clipboardAction("readText", async () => {
      const text = await navigator.clipboard.readText();
      return {
        ok: true,
        characters: text.length,
        probeValue: text.startsWith("Cove clipboard probe "),
      };
    });
  });
  ui.writeImage.addEventListener("click", () => {
    void clipboardAction("writeImage", async () => {
      if (typeof ClipboardItem === "undefined")
        throw new Error("ClipboardItem is unavailable");
      const canvas = document.createElement("canvas");
      canvas.width = 64;
      canvas.height = 64;
      const context = canvas.getContext("2d");
      context.fillStyle = "#2f5cff";
      context.fillRect(0, 0, 64, 64);
      context.fillStyle = "#ffffff";
      context.fillRect(16, 16, 32, 32);
      const blob = await new Promise((resolve) => {
        canvas.toBlob(resolve, "image/png");
      });
      await navigator.clipboard.write([
        new ClipboardItem({ "image/png": blob }),
      ]);
      return { ok: true, bytes: blob.size };
    });
  });
  ui.readClipboard.addEventListener("click", () => {
    void clipboardAction("read", async () => {
      const items = await navigator.clipboard.read();
      return {
        ok: true,
        count: items.length,
        types: items.map((item) => item.types),
      };
    });
  });
}

function dropPayloadSummary(payload) {
  const paths = Array.isArray(payload?.paths) ? payload.paths : [];
  return {
    keys: Object.keys(payload || {}),
    pathCount: paths.length,
    pathsPresent: paths.length > 0,
    positionPresent: Boolean(payload?.position),
  };
}

function setupDropZone() {
  const counts = report.fileDrop.dom;
  ui.dropZone.addEventListener("dragenter", (event) => {
    event.preventDefault();
    counts.enter += 1;
    ui.dropZone.dataset.active = "true";
    updateManualResults();
  });
  ui.dropZone.addEventListener("dragover", (event) => {
    event.preventDefault();
    counts.over += 1;
    updateManualResults();
  });
  ui.dropZone.addEventListener("dragleave", () => {
    counts.leave += 1;
    delete ui.dropZone.dataset.active;
    updateManualResults();
  });
  ui.dropZone.addEventListener("drop", (event) => {
    event.preventDefault();
    counts.drop += 1;
    counts.files += event.dataTransfer?.files.length || 0;
    counts.types = [...new Set(event.dataTransfer?.types || [])];
    delete ui.dropZone.dataset.active;
    updateManualResults();
  });
}

async function setupNativeDrop() {
  try {
    const eventApi = window.__TAURI__?.event;
    if (!eventApi?.listen)
      throw new Error("The Tauri event API is unavailable");
    for (const name of [
      "tauri://drag-enter",
      "tauri://drag-over",
      "tauri://drag-drop",
      "tauri://drag-leave",
    ]) {
      await eventApi.listen(name, (event) => {
        report.fileDrop.native.events.push({
          event: name,
          payload: dropPayloadSummary(event.payload),
        });
        updateManualResults();
      });
    }
    nativeDropListenersReady = true;
    report.fileDrop.native.listenerReady = true;
  } catch (error) {
    report.fileDrop.native.error = errorText(error);
  }
  updateManualResults();
}

async function runProbe() {
  report = emptyReport();
  report.startedAt = new Date().toISOString();
  ui.save.disabled = true;
  ui.run.disabled = true;
  ui.media.textContent = "";
  setStatus("Running Probe");
  renderReport();
  try {
    report.bootstrap = await invoke("bootstrap");
    renderRows(ui.runtime, rowsFrom({ bootstrap: report.bootstrap }));
    renderReport();

    report.runtime = await probeRuntime();
    report.storage = report.runtime.storage;
    renderRows(
      ui.runtime,
      rowsFrom({
        origin: report.runtime.origin,
        protocol: report.runtime.protocol,
        userAgent: report.runtime.userAgent,
        webgpu: report.runtime.webgpu,
        canvas: report.runtime.canvas,
        worker: report.runtime.worker,
      }),
    );
    renderRows(ui.storage, rowsFrom(report.storage));
    renderReport();

    report.serviceWorker = await probeDirectServiceWorker();
    report.loopbackServiceWorker = await probeLoopbackServiceWorker(
      report.bootstrap.loopback_probe_url,
    );
    renderRows(
      ui.storage,
      rowsFrom({
        ...report.storage,
        directServiceWorker: report.serviceWorker,
        loopbackServiceWorker: report.loopbackServiceWorker,
      }),
    );
    renderReport();

    report.customProtocol = await probeCustomProtocol(report.bootstrap);
    renderRows(ui.protocol, rowsFrom(report.customProtocol));
    renderReport();

    report.codecs = await codecEntries();
    renderReport();

    report.media = await probeMedia(report.bootstrap);
    renderReport();

    report.ipc = await probeIpc();
    renderRows(
      ui.ipc,
      rowsFrom({
        json: report.ipc.json,
        raw: report.ipc.raw,
      }),
    );
    renderReport();
  } catch (error) {
    recordError("probe", error);
  } finally {
    report.completedAt = new Date().toISOString();
    ui.save.disabled = false;
    ui.run.disabled = false;
    setStatus(
      report.errors.length ? "Probe Finished with Errors" : "Probe Finished",
    );
    renderReport();
  }
}

async function autorunProbe() {
  const bootstrap = await invoke("bootstrap");
  if (!bootstrap.autorun) return;
  try {
    await runProbe();
    const path = await invoke("save_report", {
      report: JSON.stringify(report, null, 2),
    });
    setStatus(`Autorun Report Saved to ${path}`);
  } finally {
    await invoke("exit_probe").catch(() => undefined);
  }
}

ui.run.addEventListener("click", () => {
  void runProbe();
});
ui.save.addEventListener("click", () => {
  void (async () => {
    try {
      const path = await invoke("save_report", {
        report: JSON.stringify(report, null, 2),
      });
      setStatus(`Report Saved to ${path}`);
    } catch (error) {
      setStatus(`Report Save Failed: ${errorText(error)}`);
    }
  })();
});

setupClipboardButtons();
setupDropZone();
void setupNativeDrop();
renderReport();
function handleAutorunError(error) {
  recordError("autorun", error);
  renderReport();
}

void autorunProbe().catch(handleAutorunError);
