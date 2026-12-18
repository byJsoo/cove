#!/usr/bin/env node
import {
  existsSync,
  linkSync,
  mkdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
/** Build the read-only 5,000-image Pond Library corpus used by the native grid spike. */
import { createRequire } from "node:module";
import path from "node:path";

const require = createRequire(
  new URL("../../../apps/desktop/package.json", import.meta.url),
);
const sharp = require("sharp");

const option = (name, fallback) => {
  const found = process.argv.find((arg) => arg.startsWith(`--${name}=`));
  return found ? found.slice(name.length + 3) : fallback;
};

const output = path.resolve(option("output", "/tmp/native-grid-corpus.pond"));
const count = Number(option("count", "5000"));
const force = process.argv.includes("--force");

if (!Number.isInteger(count) || count < 1) {
  throw new Error(`--count must be a positive integer, got ${count}`);
}
if (existsSync(output)) {
  if (!force)
    throw new Error(`${output} already exists; pass --force to replace it`);
  rmSync(output, { recursive: true, force: true });
}

const palette = [
  ["#0f766e", "#99f6e4"],
  ["#b45309", "#fde68a"],
  ["#1e1b4b", "#818cf8"],
  ["#be123c", "#fecdd3"],
  ["#3f6212", "#d9f99d"],
  ["#0c4a6e", "#e0f2fe"],
];
const imageSizes = [
  [1600, 1000],
  [1000, 1400],
  [1200, 1200],
  [1600, 900],
];
const variants = 24;
const templateDir = path.join(output, ".templates");
mkdirSync(templateDir, { recursive: true });
mkdirSync(path.join(output, "items"), { recursive: true });
mkdirSync(path.join(output, "trash"), { recursive: true });

function sourceSvg(width, height, [from, to], index) {
  const radius = Math.min(width, height) / 3;
  return Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/><circle cx="${width * 0.62}" cy="${height * 0.42}" r="${radius}" fill="#fff" fill-opacity="0.18"/><circle cx="${width * 0.3}" cy="${height * 0.72}" r="${radius * 0.55}" fill="#000" fill-opacity="0.12"/><rect x="${width * 0.08}" y="${height * (0.08 + (index % 5) * 0.025)}" width="${width * 0.34}" height="${Math.max(12, height * 0.025)}" rx="8" fill="#fff" fill-opacity="0.16"/><rect x="${width * 0.08}" y="${height * 0.86}" width="${width * 0.52}" height="${Math.max(10, height * 0.018)}" rx="7" fill="#000" fill-opacity="0.12"/></svg>`,
  );
}

const templates = [];
for (let index = 0; index < variants; index += 1) {
  const [width, height] = imageSizes[index % imageSizes.length];
  const colors = palette[index % palette.length];
  const png = await sharp(sourceSvg(width, height, colors, index))
    .png()
    .toBuffer();
  const webp = await sharp(png)
    .rotate()
    .resize({
      width: 1024,
      height: 1024,
      fit: "inside",
      withoutEnlargement: true,
    })
    .webp({ quality: 80 })
    .toBuffer();
  const metadata = await sharp(webp).metadata();
  const pngPath = path.join(templateDir, `${index}.png`);
  const webpPath = path.join(templateDir, `${index}.webp`);
  writeFileSync(pngPath, png);
  writeFileSync(webpPath, webp);
  templates.push({
    index,
    width,
    height,
    thumbnailWidth: metadata.width,
    thumbnailHeight: metadata.height,
    pngPath,
    webpPath,
    pngSize: statSync(pngPath).size,
    webpSize: statSync(webpPath).size,
  });
}

const organization = {
  schemaVersion: 1,
  updatedAt: 1,
  data: { folders: [], views: [], quickAccess: [] },
};
writeFileSync(
  path.join(output, "organization.json"),
  JSON.stringify(organization, null, 2),
);
writeFileSync(
  path.join(output, "metadata.json"),
  JSON.stringify({ schemaVersion: 1 }, null, 2),
);
writeFileSync(path.join(output, "settings.json"), "{}\n");

const alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
function idFor(index) {
  let id = "01JGRIDSPIKE";
  let value = index;
  for (let position = 0; position < 14; position += 1) {
    id += alphabet[(value + position * 17) % alphabet.length];
    value = Math.floor(value / alphabet.length) + position;
  }
  return id;
}

for (let index = 0; index < count; index += 1) {
  const template = templates[index % templates.length];
  const id = idFor(index);
  const directory = path.join(output, "items", `${id}.info`);
  mkdirSync(directory, { recursive: true });
  linkSync(template.pngPath, path.join(directory, "image.png"));
  linkSync(template.webpPath, path.join(directory, "image.png_thumbnail.webp"));
  const day = (index % 28) + 1;
  const hour = index % 24;
  const minute = index % 60;
  const savedAt = `2024-06-${String(day).padStart(2, "0")}T${String(hour).padStart(2, "0")}:${String(minute).padStart(2, "0")}:00.000Z`;
  const info = {
    schema: 4,
    id,
    source: "local",
    sourceId: `native-grid-${id}`,
    url: "",
    title: `Benchmark ${String(index + 1).padStart(4, "0")}`,
    description: "Synthetic native grid benchmark image",
    author: "Cove Fixture",
    lang: "en",
    siteName: "example.com",
    tags: ["benchmark"],
    folderIds: [],
    mediaType: "image",
    coverIndex: 0,
    width: template.width,
    height: template.height,
    savedAt,
    createdAt: savedAt,
    files: [
      {
        kind: "image",
        path: "image.png",
        sha256: `native-grid-original-${template.index}`,
        size: template.pngSize,
        mimeType: "image/png",
        width: template.width,
        height: template.height,
      },
      {
        kind: "thumbnail",
        path: "image.png_thumbnail.webp",
        sha256: `native-grid-thumbnail-${template.index}`,
        size: template.webpSize,
        mimeType: "image/webp",
        width: template.thumbnailWidth,
        height: template.thumbnailHeight,
      },
    ],
  };
  writeFileSync(
    path.join(directory, "info.json"),
    `${JSON.stringify(info, null, 2)}\n`,
  );
}

console.log(
  JSON.stringify(
    {
      output,
      count,
      variants,
      thumbnailBytes: templates.map((template) => template.webpSize),
      thumbnailDimensions: templates.map((template) => [
        template.thumbnailWidth,
        template.thumbnailHeight,
      ]),
    },
    null,
    2,
  ),
);
