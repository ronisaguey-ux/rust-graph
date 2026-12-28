import { test } from "node:test";
import * as assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import {
  DEFAULT_LANGUAGES,
  buildDocumentSelector,
  matchesExtension,
  normalizeExtensions,
  parseConfig,
} from "../src/config";
import {
  bundledCandidates,
  isExecutable,
  pathCandidates,
  platformDir,
  resolveBinaryPath,
} from "../src/binary";

function tempDir(tag: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "rg-ext-" + tag + "-"));
  return dir;
}

function makeExecutable(file: string): void {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, "#!/bin/sh\nexit 0\n");
  fs.chmodSync(file, 0o755);
}

test("DEFAULT_LANGUAGES has all 91 extensions across 43 languages", () => {
  assert.equal(DEFAULT_LANGUAGES.length, 91);
  assert.equal(new Set(DEFAULT_LANGUAGES).size, 91);
  for (const ext of [".py", ".ts", ".rs", ".go", ".c", ".cpp", ".zig", ".sh", ".lua"]) {
    assert.ok(DEFAULT_LANGUAGES.includes(ext), "missing " + ext);
  }
});

test("parseConfig defaults", () => {
  const cfg = parseConfig(undefined);
  assert.equal(cfg.lspPath, "");
  assert.equal(cfg.binaryPath, "");
  assert.equal(cfg.rebuildOnSave, true);
  assert.equal(cfg.trace, "off");
  assert.deepEqual(cfg.enabledLanguages, DEFAULT_LANGUAGES);
});

test("parseConfig validates and normalizes", () => {
  const cfg = parseConfig({
    lspPath: "  /opt/rust-graph-lsp  ",
    binaryPath: "/opt/rust-graph",
    rebuildOnSave: false,
    enabledLanguages: ["py", ".TS", " .py ", ""],
    trace: "verbose",
  });
  assert.equal(cfg.lspPath, "/opt/rust-graph-lsp");
  assert.equal(cfg.binaryPath, "/opt/rust-graph");
  assert.equal(cfg.rebuildOnSave, false);
  assert.deepEqual(cfg.enabledLanguages, [".py", ".ts"]);
  assert.equal(cfg.trace, "verbose");
});

test("parseConfig falls back on bad values", () => {
  const cfg = parseConfig({
    enabledLanguages: [],
    trace: "bogus" as unknown as "off",
  });
  assert.deepEqual(cfg.enabledLanguages, DEFAULT_LANGUAGES);
  assert.equal(cfg.trace, "off");
});

test("normalizeExtensions dedupes and lowercases", () => {
  assert.deepEqual(normalizeExtensions(["RS", ".rs", ".py", " ", ".RS"]), [".rs", ".py"]);
});

test("buildDocumentSelector builds VS Code document filters", () => {
  assert.deepEqual(buildDocumentSelector([]), []);
  assert.deepEqual(buildDocumentSelector([".rs"]), [{ scheme: "file", pattern: "**/*.rs" }]);
  const multi = buildDocumentSelector([".py", ".ts"]);
  assert.equal(multi.length, 1);
  assert.equal(multi[0].scheme, "file");
  assert.equal(multi[0].pattern, "**/*{.py,.ts}");
  const all = buildDocumentSelector(DEFAULT_LANGUAGES);
  assert.equal(all.length, 1);
  assert.ok(all[0].pattern.startsWith("**/*{"));
  assert.ok(all[0].pattern.includes(".py"));
  assert.ok(all[0].pattern.endsWith("}"));
});

test("matchesExtension is case-insensitive and extension aware", () => {
  assert.equal(matchesExtension("/w/App.PY", [".py"]), true);
  assert.equal(matchesExtension("/w/app.py", [".py", ".rs"]), true);
  assert.equal(matchesExtension("/w/app.pyi", [".py"]), false);
  assert.equal(matchesExtension("/w/app.pyi", [".pyi"]), true);
  assert.equal(matchesExtension("/w/app.txt", [".py"]), false);
});

test("resolveBinaryPath finds configured binary and fails if misconfigured", () => {
  const root = tempDir("cfg");
  const bin = path.join(root, "bin", "rust-graph-lsp");
  makeExecutable(bin);
  const ok = resolveBinaryPath("bin/rust-graph-lsp", "rust-graph-lsp", "/nonexistent", {
    workspaceRoot: root,
    searchPath: "",
  });
  assert.equal(ok.path, bin);
  assert.equal(ok.source, "config");

  const bad = resolveBinaryPath("/no/such/lsp", "rust-graph-lsp", "/nonexistent", {
    workspaceRoot: root,
    searchPath: "",
  });
  assert.equal(bad.source, "none");
  assert.equal(bad.path, undefined);
  assert.ok(bad.checked.some((p) => p.includes("no/such/lsp")));
});

test("resolveBinaryPath searches PATH before bundled bin", () => {
  const root = tempDir("path");
  const extDir = tempDir("ext");
  const pathDir = path.join(root, "pathbin");
  makeExecutable(path.join(pathDir, "rust-graph-lsp"));
  makeExecutable(path.join(extDir, "bin", platformDir(), "rust-graph-lsp"));

  const fromPath = resolveBinaryPath("", "rust-graph-lsp", extDir, {
    searchPath: pathDir,
  });
  assert.equal(fromPath.source, "path");
  assert.equal(fromPath.path, path.join(pathDir, "rust-graph-lsp"));

  const fromBundled = resolveBinaryPath("", "rust-graph-lsp", extDir, {
    searchPath: path.join(root, "empty"),
  });
  assert.equal(fromBundled.source, "bundled");
  assert.equal(fromBundled.path, path.join(extDir, "bin", platformDir(), "rust-graph-lsp"));
});

test("resolveBinaryPath falls back to flat bin/ and reports none", () => {
  const extDir = tempDir("flat");
  const flat = path.join(extDir, "bin", "rust-graph-lsp");
  makeExecutable(flat);
  const res = resolveBinaryPath("", "rust-graph-lsp", extDir, { searchPath: "" });
  assert.equal(res.path, flat);
  assert.equal(res.source, "bundled");

  const none = resolveBinaryPath("", "rust-graph", extDir, { searchPath: "" });
  assert.equal(none.source, "none");
  assert.equal(none.path, undefined);
  assert.ok(none.checked.length >= 2);
});

test("pathCandidates and bundledCandidates use platform conventions", () => {
  assert.deepEqual(pathCandidates("rust-graph-lsp", "/a:/b"), [
    path.join("/a", "rust-graph-lsp"),
    path.join("/b", "rust-graph-lsp"),
  ]);
  const win = pathCandidates("rust-graph-lsp", "C:\\bin", "win32");
  assert.ok(win[0].endsWith("rust-graph-lsp.exe"));
  const bundled = bundledCandidates("rust-graph-lsp", "/ext", "linux", "x64");
  assert.deepEqual(bundled, [
    path.join("/ext", "bin", "linux-x64", "rust-graph-lsp"),
    path.join("/ext", "bin", "rust-graph-lsp"),
  ]);
});

test("isExecutable rejects missing files and directories", () => {
  const dir = tempDir("exec");
  assert.equal(isExecutable(dir), false);
  const file = path.join(dir, "plain");
  fs.writeFileSync(file, "x");
  fs.chmodSync(file, 0o644);
  if (process.platform !== "win32") {
    assert.equal(isExecutable(file), false);
  }
  makeExecutable(path.join(dir, "run"));
  assert.equal(isExecutable(path.join(dir, "run")), true);
});
