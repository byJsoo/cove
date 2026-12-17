#!/usr/bin/env node
/*
 * Generates a machine-readable inventory of Pond's typed window.pond query
 * contract and Cove Shell's implementation status. The upstream operation set
 * is derived from source, never maintained as a separate hand-written list.
 */
const fs = require("node:fs");
const path = require("node:path");

function findRepoRoot() {
  for (const start of [__dirname, process.cwd()]) {
    let current = path.resolve(start);
    while (true) {
      if (
        fs.existsSync(
          path.join(current, "apps/desktop/src/shared/query-contracts.ts"),
        )
      ) {
        return current;
      }
      const parent = path.dirname(current);
      if (parent === current) break;
      current = parent;
    }
  }
  throw new Error("could not locate the Cove repository root");
}

const REPO_ROOT = findRepoRoot();
const SHARED_DIR = path.join(REPO_ROOT, "apps/desktop/src/shared");
const ACCESS_FILE = path.join(
  REPO_ROOT,
  "apps/desktop/src/main/ipc/queries/agent-operation-access.ts",
);
const SHELL_MAIN_FILE = path.join(REPO_ROOT, "crates/cove-shell/src/main.rs");

function readText(file) {
  return fs.readFileSync(file, "utf8");
}

function compareStrings(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

function stripComments(source) {
  return source
    .replaceAll(/\/\*[\s\S]*?\*\//g, (match) => " ".repeat(match.length))
    .replaceAll(/(^|[^:])\/\/[^\n]*/g, "$1");
}

function findMatchingBrace(text, openIndex) {
  let depth = 0;
  let quote = null;
  let escaped = false;
  for (let index = openIndex; index < text.length; index += 1) {
    const char = text[index];
    if (quote) {
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === quote) quote = null;
      continue;
    }
    if (char === '"' || char === "'" || char === "`") {
      quote = char;
      continue;
    }
    if (char === "{") depth += 1;
    if (char === "}") {
      depth -= 1;
      if (depth === 0) return index;
    }
  }
  throw new Error("unbalanced braces while parsing TypeScript interface");
}

function topLevelStringKeys(body) {
  const keys = [];
  let depth = 1;
  let quote = null;
  let escaped = false;
  let lineStart = 0;
  let lineDepth = 1;
  for (let index = 0; index <= body.length; index += 1) {
    if (index === body.length || body[index] === "\n") {
      if (lineDepth === 1) {
        const line = body.slice(lineStart, index);
        const match = line.match(/^\s*"([^"]+)"\??\s*:/);
        if (match) keys.push(match[1]);
      }
      lineStart = index + 1;
      lineDepth = depth;
      continue;
    }
    const char = body[index];
    if (quote) {
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === quote) quote = null;
      continue;
    }
    if (char === '"' || char === "'" || char === "`") {
      quote = char;
      continue;
    }
    if (char === "{") depth += 1;
    if (char === "}") depth -= 1;
  }
  return keys;
}

function scanSharedInterfaces(sharedDir = SHARED_DIR) {
  const interfaces = new Map();
  const files = fs
    .readdirSync(sharedDir)
    .filter((name) => name.endsWith(".ts") && !name.endsWith(".test.ts"))
    .sort();

  for (const fileName of files) {
    const source = stripComments(readText(path.join(sharedDir, fileName)));
    const pattern = /export\s+interface\s+(\w+)([\s\S]*?)\{/g;
    let match;
    while ((match = pattern.exec(source))) {
      const [, name, header] = match;
      const openIndex = pattern.lastIndex - 1;
      const closeIndex = findMatchingBrace(source, openIndex);
      const body = source.slice(openIndex + 1, closeIndex);
      const extendsMatch = header.match(/extends([\s\S]*)$/);
      const inherited = extendsMatch
        ? extendsMatch[1]
            .split(",")
            .map((part) => part.trim())
            .filter(Boolean)
            .map((part) => part.replace(/<.*$/, "").trim())
        : [];
      interfaces.set(name, {
        name,
        file: `apps/desktop/src/shared/${fileName}`,
        inherited,
        keys: topLevelStringKeys(body),
      });
      pattern.lastIndex = closeIndex + 1;
    }
  }
  return interfaces;
}

function flattenInterface(interfaces, rootName) {
  function visit(name, stack) {
    if (stack.includes(name)) {
      throw new Error(
        `interface inheritance cycle: ${[...stack, name].join(" -> ")}`,
      );
    }
    const item = interfaces.get(name);
    if (!item) throw new Error(`missing TypeScript interface ${name}`);
    const rows = [];
    for (const parent of item.inherited) {
      rows.push(...visit(parent, [...stack, name]));
    }
    for (const key of item.keys) {
      rows.push({ name: key, interface: item.name, contractFile: item.file });
    }
    return rows;
  }

  const rows = visit(rootName, []);
  const byName = new Map();
  const duplicates = [];
  for (const row of rows) {
    if (byName.has(row.name)) {
      duplicates.push(row.name);
    } else {
      byName.set(row.name, row);
    }
  }
  return { rows, byName, duplicates };
}

function parseAccessMap(accessFile = ACCESS_FILE) {
  const access = new Map();
  const source = readText(accessFile);
  const pattern = /^\s*"([^"]+)":\s*"(read|review|hidden)",?\s*$/gm;
  let match;
  while ((match = pattern.exec(source))) {
    access.set(match[1], match[2]);
  }
  return access;
}

function parseCoveStatus(shellMainFile = SHELL_MAIN_FILE) {
  const source = readText(shellMainFile);
  const implemented = new Set();
  const stubbed = new Set();
  const adapted = new Set();

  const realBranch = source.match(
    /"saves\.listPage"[\s\S]*?"savedViews\.list"\s*=>\s*\{/,
  );
  if (realBranch) {
    for (const match of realBranch[0].matchAll(/"([a-zA-Z0-9]+\.[^"]+)"/g)) {
      implemented.add(match[1]);
    }
  }

  const systemBranch = source.match(
    /"settings\.get"(?:\s*\|\s*"[a-zA-Z0-9]+\.[^"]+")+\s*=>/,
  );
  if (systemBranch) {
    for (const match of systemBranch[0].matchAll(/"([a-zA-Z0-9]+\.[^"]+)"/g)) {
      implemented.add(match[1]);
    }
  }

  for (const name of ["library.info", "settings.getPrefs"])
    implemented.add(name);
  adapted.add("settings.setPrefs");

  const staticBranch = source.match(
    /"accounts\.list"[\s\S]*?"libraryHealth\.overview"\s*=>\s*Ok\(json!\(\{/,
  );
  if (staticBranch) {
    for (const match of staticBranch[0].matchAll(/"([a-zA-Z0-9]+\.[^"]+)"/g)) {
      const name = match[1];
      if (!implemented.has(name) && !adapted.has(name)) stubbed.add(name);
    }
  }
  // libraryHealth.overview is the start of the next branch and is captured by the
  // delimiter above even though it is a static structured response rather than a db read.
  stubbed.add("libraryHealth.overview");

  return { implemented, adapted, stubbed };
}

function accessKind(access) {
  if (access === "read") return "read";
  if (access === "review") return "write";
  return "internal-or-unclassified";
}

function buildInventory(options = {}) {
  const interfaces = scanSharedInterfaces(options.sharedDir);
  const inputs = flattenInterface(interfaces, "QueryInputs");
  const results = flattenInterface(interfaces, "QueryResults");
  const access = parseAccessMap(options.accessFile);
  const cove = parseCoveStatus(options.shellMainFile);

  const inputNames = new Set(inputs.byName.keys());
  const resultNames = new Set(results.byName.keys());
  const accessNames = new Set(access.keys());
  const allNames = [
    ...new Set([...inputNames, ...resultNames, ...accessNames]),
  ].sort(compareStrings);

  const operations = allNames.map((name) => {
    const input = inputs.byName.get(name);
    const output = results.byName.get(name);
    const upstreamAccess = access.get(name) ?? null;
    let coveStatus = "missing";
    if (cove.implemented.has(name)) coveStatus = "implemented";
    else if (cove.adapted.has(name)) coveStatus = "adapted-memory-only";
    else if (cove.stubbed.has(name)) coveStatus = "stubbed";
    return {
      name,
      group: name.includes(".") ? name.split(".")[0] : name,
      upstreamAccess,
      kind: upstreamAccess ? accessKind(upstreamAccess) : "unknown",
      inputContract: input
        ? { interface: input.interface, file: input.contractFile }
        : null,
      outputContract: output
        ? { interface: output.interface, file: output.contractFile }
        : null,
      coveStatus,
    };
  });

  const byGroup = {};
  const byAccess = { read: 0, review: 0, hidden: 0, missing: 0 };
  const byCoveStatus = {
    implemented: 0,
    "adapted-memory-only": 0,
    stubbed: 0,
    missing: 0,
  };
  for (const operation of operations) {
    byGroup[operation.group] = (byGroup[operation.group] ?? 0) + 1;
    byAccess[operation.upstreamAccess ?? "missing"] += 1;
    byCoveStatus[operation.coveStatus] += 1;
  }

  const inputOnly = [...inputNames]
    .filter((name) => !resultNames.has(name))
    .sort(compareStrings);
  const resultOnly = [...resultNames]
    .filter((name) => !inputNames.has(name))
    .sort(compareStrings);
  const missingAccess = [...inputNames]
    .filter((name) => !accessNames.has(name))
    .sort(compareStrings);
  const accessOnly = [...accessNames]
    .filter((name) => !inputNames.has(name))
    .sort(compareStrings);

  return {
    schemaVersion: "pond-operations-inventory/v1",
    source: {
      contracts: "apps/desktop/src/shared/query-contracts.ts",
      access: "apps/desktop/src/main/ipc/queries/agent-operation-access.ts",
      coveShell: "crates/cove-shell/src/main.rs",
    },
    operations,
    validation: {
      inputCount: inputNames.size,
      resultCount: resultNames.size,
      accessCount: accessNames.size,
      inputOnly,
      resultOnly,
      missingAccess,
      accessOnly,
      duplicateInputKeys: inputs.duplicates.sort(compareStrings),
      duplicateResultKeys: results.duplicates.sort(compareStrings),
    },
    summary: {
      total: operations.length,
      byGroup: Object.fromEntries(
        Object.entries(byGroup).sort(([left], [right]) =>
          compareStrings(left, right),
        ),
      ),
      byAccess,
      byCoveStatus,
    },
  };
}

function main() {
  const args = process.argv.slice(2);
  const outputIndex = args.indexOf("--json");
  const inventory = buildInventory();
  const json = `${JSON.stringify(inventory, null, 2)}\n`;
  if (outputIndex !== -1) {
    const output = args[outputIndex + 1];
    if (!output) throw new Error("--json requires a file path");
    fs.mkdirSync(path.dirname(output), { recursive: true });
    fs.writeFileSync(output, json);
    console.log(
      `wrote ${output}: ${inventory.summary.total} operations, ${inventory.summary.byCoveStatus.implemented} implemented, ${inventory.summary.byCoveStatus.stubbed} stubbed`,
    );
    return;
  }
  process.stdout.write(json);
}

if (require.main === module) main();

module.exports = {
  buildInventory,
  flattenInterface,
  parseAccessMap,
  parseCoveStatus,
  scanSharedInterfaces,
};
