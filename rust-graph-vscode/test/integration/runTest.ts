import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { runTests } from "@vscode/test-electron";

function pickBinary(envName: string, extensionPath: string, name: string): string {
  const fromEnv = process.env[envName];
  if (fromEnv) {
    return path.resolve(fromEnv);
  }
  const worktree = path.resolve(extensionPath, "..");
  const candidates = [
    path.join(worktree, "target", "x86_64-unknown-linux-musl", "debug", name),
    path.join(worktree, "target", "debug", name),
    path.join(worktree, "target", "x86_64-unknown-linux-musl", "release", name),
    path.join(worktree, "target", "release", name),
  ];
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  throw new Error(
    "Cannot find " + name + ". Build it first or set " + envName + ". Checked: " + candidates.join(", ")
  );
}

function makeFixture(extensionPath: string, lspBin: string, graphBin: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "rg-ext-fixture-"));
  fs.writeFileSync(
    path.join(dir, "a.py"),
    "from b import thing\ndef foo():\n    return thing()\n\ndef lonely():\n    thing()\n"
  );
  fs.writeFileSync(path.join(dir, "b.py"), "def thing():\n    return 1\n");
  fs.mkdirSync(path.join(dir, ".vscode"), { recursive: true });
  fs.writeFileSync(
    path.join(dir, ".vscode", "settings.json"),
    JSON.stringify(
      {
        "rustGraph.lspPath": lspBin,
        "rustGraph.binaryPath": graphBin,
        "rustGraph.rebuildOnSave": true,
      },
      null,
      2
    )
  );
  return dir;
}

async function main(): Promise<void> {
  const extensionPath = path.resolve(__dirname, "../../..");
  const lspBin = pickBinary("RG_LSP_BIN", extensionPath, "rust-graph-lsp");
  const graphBin = pickBinary("RG_GRAPH_BIN", extensionPath, "rust-graph");
  const fixture = makeFixture(extensionPath, lspBin, graphBin);
  console.log("extension=" + extensionPath);
  console.log("fixture=" + fixture);
  console.log("lsp=" + lspBin);
  console.log("rust-graph=" + graphBin);
  try {
    await runTests({
      version: process.env.VSCODE_TEST_VERSION || "1.85.2",
      extensionDevelopmentPath: extensionPath,
      extensionTestsPath: path.resolve(__dirname, "suite", "index.js"),
      launchArgs: [
        fixture,
        "--disable-gpu",
        "--no-sandbox",
        "--disable-workspace-trust",
        "--skip-welcome",
        "--skip-release-notes",
      ],
    });
  } finally {
    fs.rmSync(fixture, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
