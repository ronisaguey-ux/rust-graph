import * as assert from "node:assert/strict";
import * as path from "node:path";
import * as vscode from "vscode";

interface ExtensionApi {
  getStatus(): {
    state: string;
    root?: string;
    files?: number;
    symbols?: number;
    edges?: number;
    lastBuildMs?: number | null;
    error?: string | null;
  };
  getClientState(): number | undefined;
  getLspPath(): string | undefined;
  getGraphPath(): string | undefined;
  getDebugState(): Record<string, unknown>;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitFor<T>(
  label: string,
  probe: () => T | undefined | false | null | Promise<T | undefined | false | null>,
  timeoutMs = 30000
): Promise<NonNullable<T>> {
  const started = Date.now();
  let lastError: unknown;
  while (Date.now() - started < timeoutMs) {
    try {
      const value = await probe();
      if (value) {
        return value as NonNullable<T>;
      }
    } catch (error) {
      lastError = error;
    }
    await sleep(100);
  }
  throw new Error("timed out waiting for " + label + (lastError ? ": " + String(lastError) : ""));
}

function resultUris(result: unknown): string[] {
  const uris: string[] = [];
  for (const item of (Array.isArray(result) ? result : []) as Array<Record<string, any>>) {
    const uri = item.targetUri ?? item.uri ?? (item.location && item.location.uri);
    if (uri) {
      uris.push(typeof uri === "string" ? uri : String(uri));
    }
  }
  return uris;
}

export async function run(): Promise<void> {
  const extension = vscode.extensions.getExtension<ExtensionApi>("ronisaguey.rust-graph-vscode");
  assert.ok(extension, "extension ronisaguey.rust-graph-vscode is not installed in the test host");
  const api = await extension.activate();

  const folders = vscode.workspace.workspaceFolders;
  assert.ok(folders && folders.length > 0, "fixture workspace did not open");
  const root = folders[0].uri.fsPath;
  await waitFor("extension resolved binaries from workspace settings", () => {
    return api.getLspPath() && api.getGraphPath() ? true : undefined;
  }, 10000);
  assert.ok(api.getLspPath(), "lsp path should be resolved from workspace settings");
  assert.ok(api.getGraphPath(), "rust-graph path should be resolved from workspace settings");

  const ready = await waitFor("status ready", () => {
    const status = api.getStatus();
    return status.state === "ready" ? status : undefined;
  });
  assert.equal(ready.root ? path.resolve(ready.root) : "", path.resolve(root));
  assert.equal(ready.files, 2);
  assert.equal(ready.symbols, 3);
  assert.equal(ready.edges, 2);
  assert.equal(typeof ready.lastBuildMs, "number");
  assert.ok((ready.lastBuildMs ?? -1) >= 0);
  try {
    await waitFor("client Running after onReady", () => api.getClientState() === 2, 5000);
  } catch (error) {
    console.log("DEBUG_STATE", JSON.stringify(api.getDebugState()));
    throw error;
  }
  assert.equal(api.getClientState(), 2, "client should be Running after onReady");

  const aDoc = await vscode.workspace.openTextDocument(path.join(root, "a.py"));
  await vscode.window.showTextDocument(aDoc);
  const definition = await waitFor<string[]>("definition of thing -> b.py", async () => {
    const result = await vscode.commands.executeCommand(
      "vscode.executeDefinitionProvider",
      aDoc.uri,
      new vscode.Position(2, 11)
    );
    const uris = resultUris(result);
    return uris.some((u) => u.endsWith("/b.py")) ? uris : undefined;
  });
  assert.ok(definition.some((u) => u.endsWith("/b.py")));

  const bDoc = await vscode.workspace.openTextDocument(path.join(root, "b.py"));
  await vscode.window.showTextDocument(bDoc);
  const references = await waitFor<string[]>("references of thing -> a.py", async () => {
    const result = await vscode.commands.executeCommand(
      "vscode.executeReferenceProvider",
      bDoc.uri,
      new vscode.Position(0, 4)
    );
    const uris = resultUris(result);
    return uris.some((u) => u.endsWith("/a.py")) ? uris : undefined;
  });
  assert.ok(references.some((u) => u.endsWith("/a.py")));

  await vscode.commands.executeCommand("rustGraph.showStatus");
  await vscode.commands.executeCommand("rustGraph.rebuild");
  await sleep(300);

  await vscode.commands.executeCommand("rustGraph.restart");
  await waitFor("client running after restart", () => api.getClientState() === 2);
  await waitFor("status ready after restart", () => {
    const status = api.getStatus();
    return status.state === "ready" ? status : undefined;
  });
  const afterRestart = await waitFor<string[]>("definition after restart", async () => {
    const result = await vscode.commands.executeCommand(
      "vscode.executeDefinitionProvider",
      aDoc.uri,
      new vscode.Position(2, 11)
    );
    const uris = resultUris(result);
    return uris.some((u) => u.endsWith("/b.py")) ? uris : undefined;
  });
  assert.ok(afterRestart.some((u) => u.endsWith("/b.py")));
}
