#!/usr/bin/env node
/**
 * Publishes the browser assets that a deployment serves from its web folder
 * (JUSTOBOX_WEB_DIR). Pages and styles are copied as-is, the first-party
 * TypeScript sources are compiled with the pinned toolchain, vendor scripts and
 * their notices are carried over, and manifest.json routes every served URL to
 * its file. Node.js remains a build-time tool: nothing it installs ships in the
 * deployed image or the release archive.
 *
 * Usage: node scripts/export-web.mjs [output-directory]
 *
 * export-web.mjs is the committed compiled output of this source, following the
 * same TypeScript-source-plus-committed-output convention as the web scripts.
 * Regenerate it with: cd tests/ui && npm run build
 */
import { spawnSync } from "node:child_process";
import { access, copyFile, mkdir, readdir, stat, writeFile } from "node:fs/promises";
import process from "node:process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const root = resolve(scriptDir, "..");
const sources = join(root, "crates/server/web");
const toolchain = join(root, "tests/ui/node_modules/typescript");

const PAGES_AND_STYLES = ["index.html", "setup.html", "inbox.css"];
const ASSETS = [
  { url: "/", file: "index.html", contentType: "text/html; charset=utf-8" },
  { url: "/setup", file: "setup.html", contentType: "text/html; charset=utf-8" },
  { url: "/assets/setup.js", file: "setup.js", contentType: "text/javascript; charset=utf-8" },
  { url: "/assets/inbox.js", file: "inbox.js", contentType: "text/javascript; charset=utf-8" },
  { url: "/assets/inbox.css", file: "inbox.css", contentType: "text/css; charset=utf-8" },
  { url: "/assets/alpine.js", file: "vendor/alpine.js", contentType: "text/javascript; charset=utf-8" },
] as const;

function fail(message: string): never {
  console.error(`export-web.mts: ${message}`);
  process.exit(1);
}

async function exists(path: string): Promise<boolean> {
  return access(path).then(
    () => true,
    () => false,
  );
}

async function requireSources(): Promise<void> {
  for (const name of [...PAGES_AND_STYLES, "inbox.ts", "setup.ts", "vendor/alpine.js"]) {
    if (!(await exists(join(sources, name)))) {
      fail(`missing source ${name} under crates/server/web`);
    }
  }
}

async function copyTree(source: string, target: string): Promise<void> {
  await mkdir(target, { recursive: true });
  for (const entry of await readdir(source, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      await copyTree(join(source, entry.name), join(target, entry.name));
    } else if (entry.isFile()) {
      await copyFile(join(source, entry.name), join(target, entry.name));
    }
  }
}

async function compileScripts(out: string): Promise<void> {
  const tsc = join(toolchain, "bin/tsc");
  if (!(await exists(tsc))) {
    fail(
      "the pinned TypeScript toolchain is missing; run: " +
        "npm ci --prefix tests/ui --ignore-scripts --omit=optional",
    );
  }
  const result = spawnSync(process.execPath, [tsc, "-p", sources, "--outDir", out], {
    stdio: "inherit",
  });
  if (result.status !== 0) {
    fail("the pinned TypeScript compiler rejected the web sources");
  }
}

async function publish(out: string): Promise<void> {
  await mkdir(out, { recursive: true });
  for (const name of PAGES_AND_STYLES) {
    await copyFile(join(sources, name), join(out, name));
  }
  await copyTree(join(sources, "vendor"), join(out, "vendor"));
  await compileScripts(out);
  await writeFile(
    join(out, "manifest.json"),
    `${JSON.stringify({ assets: ASSETS }, null, 2)}\n`,
  );
}

async function verify(out: string): Promise<void> {
  for (const asset of ASSETS) {
    const info = await stat(join(out, asset.file)).catch(() => undefined);
    if (info === undefined || info.size === 0) {
      fail(`the export is missing ${asset.file}`);
    }
  }
}

async function main(): Promise<void> {
  const [major] = (process.versions.node ?? "0").split(".");
  if (Number(major ?? 0) < 18) {
    fail("Node.js 18+ is required");
  }
  const out = resolve(process.argv[2] ?? "target/web-export");
  await requireSources();
  await publish(out);
  await verify(out);
  console.log(`export-web.mts published the browser assets to ${out}`);
}

await main();
