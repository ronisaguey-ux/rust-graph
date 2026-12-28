import * as path from "path";
import * as vscode from "vscode";
import {
  CloseAction,
  ErrorAction,
  ErrorHandler,
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  State,
  StateChangeEvent,
  Trace,
  TransportKind,
} from "vscode-languageclient/node";
import { resolveBinaryPath, BinaryResolution } from "./binary";
import {
  buildDocumentSelector,
  matchesExtension,
  parseConfig,
  RustGraphConfig,
} from "./config";
import { GraphStatus, StatusBar } from "./status";

const MAX_RESTARTS = 3;

let client: LanguageClient | undefined;
let contextRef: vscode.ExtensionContext | undefined;
let statusBar: StatusBar | undefined;
let currentConfig: RustGraphConfig;
let currentLspPath: string | undefined;
let currentGraphPath: string | undefined;
let lastStatus: GraphStatus = { state: "off" };
let stopping = false;
let restartAttempts = 0;
let restartTimer: NodeJS.Timeout | undefined;
let stabilityTimer: NodeJS.Timeout | undefined;
let failureBurstToastShown = false;
let missingBinaryToastShown = false;
let binaryMissingAction: (() => Promise<void>) | undefined;
let statusDisposable: vscode.Disposable | undefined;
let activation: Promise<ExtensionApi> | undefined;
const logLines: string[] = [];

export interface ExtensionApi {
  getStatus(): GraphStatus;
  getClientState(): State | undefined;
  getLspPath(): string | undefined;
  getGraphPath(): string | undefined;
  getDebugState(): Record<string, unknown>;
}

function readConfig(): RustGraphConfig {
  const c = vscode.workspace.getConfiguration("rustGraph");
  return parseConfig({
    lspPath: c.get<string>("lspPath", ""),
    binaryPath: c.get<string>("binaryPath", ""),
    rebuildOnSave: c.get<boolean>("rebuildOnSave", true),
    enabledLanguages: c.get<string[]>("enabledLanguages", []),
    trace: c.get<"off" | "messages" | "verbose">("trace", "off"),
  });
}

function traceValue(level: RustGraphConfig["trace"]): Trace {
  if (level === "verbose") {
    return Trace.Verbose;
  }
  if (level === "messages") {
    return Trace.Messages;
  }
  return Trace.Off;
}

function log(line: string): void {
  logLines.push(new Date().toISOString() + " " + line);
  if (logLines.length > 200) {
    logLines.splice(0, logLines.length - 200);
  }
  statusBar?.append(line);
}

function readmePath(): string {
  const base = contextRef?.extensionPath ?? __dirname;
  return path.join(base, "README.md");
}

async function openInstallHelp(): Promise<void> {
  try {
    const doc = await vscode.workspace.openTextDocument(vscode.Uri.file(readmePath()));
    await vscode.window.showTextDocument(doc, { preview: true });
  } catch {
    await vscode.env.openExternal(vscode.Uri.parse("https://github.com/ronisaguey-ux/rust-graph"));
  }
}

function reportMissingBinary(name: string, resolution: BinaryResolution): void {
  statusBar?.setStatus({ state: "error", error: name + " not found" });
  log("[error] " + name + " binary not found; checked: " + resolution.checked.join(", "));
  if (binaryMissingAction) {
    return;
  }
  const message =
    "rust-graph: " + name + " binary not found. Set rustGraph." +
    (name === "rust-graph-lsp" ? "lspPath" : "binaryPath") +
    " or put " + name + " on PATH.";
  void vscode.window.showErrorMessage(message, "Configure Path", "Install").then(async (choice) => {
    if (choice === "Configure Path") {
      await vscode.commands.executeCommand(
        "workbench.action.openSettings",
        name === "rust-graph-lsp" ? "rustGraph.lspPath" : "rustGraph.binaryPath"
      );
    } else if (choice === "Install") {
      await openInstallHelp();
    }
  });
  binaryMissingAction = async () => {
    binaryMissingAction = undefined;
  };
}

function cancelRestartTimer(): void {
  if (restartTimer) {
    clearTimeout(restartTimer);
    restartTimer = undefined;
  }
  if (stabilityTimer) {
    clearTimeout(stabilityTimer);
    stabilityTimer = undefined;
  }
}

function handleStatus(status: GraphStatus): void {
  lastStatus = status;
  statusBar?.setStatus(status);
  log(
    "[status] state=" + status.state +
    " files=" + (status.files ?? 0) +
    " symbols=" + (status.symbols ?? 0) +
    " edges=" + (status.edges ?? 0) +
    " lastBuildMs=" + (status.lastBuildMs ?? "n/a") +
    (status.error ? " error=" + status.error : "")
  );
  if (status.state === "ready") {
    failureBurstToastShown = false;
    missingBinaryToastShown = false;
  } else if (status.state === "error" && status.error && !failureBurstToastShown) {
    failureBurstToastShown = true;
    void vscode.window.showWarningMessage("rust-graph: graph build failed: " + status.error);
  }
}

function scheduleRestart(): void {
  if (stopping || !contextRef || restartTimer) {
    return;
  }
  if (restartAttempts >= MAX_RESTARTS) {
    statusBar?.setStatus({ state: "error", error: "language server crashed repeatedly" });
    log("[restart] LSP crashed " + MAX_RESTARTS + " times; giving up");
    void vscode.window
      .showErrorMessage("rust-graph: language server stopped unexpectedly.", "Restart LSP")
      .then(async (choice) => {
        if (choice === "Restart LSP") {
          await vscode.commands.executeCommand("rustGraph.restart");
        }
      });
    return;
  }
  restartAttempts += 1;
  const delay = 1000 * Math.pow(2, restartAttempts - 1);
  log("[restart] LSP stopped unexpectedly; retry " + restartAttempts + "/" + MAX_RESTARTS + " in " + delay + "ms");
  statusBar?.setStatus({ state: "starting" });
  cancelRestartTimer();
  const ctx = contextRef;
  restartTimer = setTimeout(() => {
    restartTimer = undefined;
    if (!stopping) {
      void startClient(ctx);
    }
  }, delay);
}

function errorHandler(): ErrorHandler {
  return {
    error: (_error, _message, _count) => ({ action: ErrorAction.Continue, handled: true }),
    closed: () => ({ action: CloseAction.DoNotRestart, handled: true }),
  };
}

async function stopClient(): Promise<void> {
  cancelRestartTimer();
  stopping = true;
  const active = client;
  client = undefined;
  if (active) {
    try {
      await active.stop();
    } catch (error) {
      log("[stop] client stop failed: " + String(error));
    }
  }
  stopping = false;
}

async function startClient(ctx: vscode.ExtensionContext): Promise<void> {
  const folders = vscode.workspace.workspaceFolders;
  if (!folders || folders.length === 0) {
    currentConfig = readConfig();
    statusBar?.setStatus({ state: "off" });
    log("[config] no workspace folder open; client not started");
    return;
  }
  const root = folders[0].uri.fsPath;
  const config = readConfig();
  currentConfig = config;

  const lspResolution = resolveBinaryPath(config.lspPath, "rust-graph-lsp", ctx.extensionPath, {
    workspaceRoot: root,
  });
  if (!lspResolution.path) {
    currentLspPath = undefined;
    reportMissingBinary("rust-graph-lsp", lspResolution);
    return;
  }
  const lspPath = lspResolution.path;
  currentLspPath = lspPath;

  const graphResolution = resolveBinaryPath(config.binaryPath, "rust-graph", ctx.extensionPath, {
    workspaceRoot: root,
  });
  if (config.binaryPath && !graphResolution.path) {
    log("[warn] configured rustGraph.binaryPath not executable: " + config.binaryPath);
  }
  currentGraphPath = graphResolution.path;

  const args = ["--root", root];
  if (config.rebuildOnSave) {
    args.push("--rebuild-on-save");
  }
  const env: NodeJS.ProcessEnv = { ...process.env };
  if (graphResolution.path) {
    env.RUST_GRAPH_BIN = graphResolution.path;
  }
  const serverOptions: ServerOptions = {
    run: { command: lspPath, args, transport: TransportKind.stdio, options: { env, cwd: root } },
    debug: { command: lspPath, args, transport: TransportKind.stdio, options: { env, cwd: root } },
  };
  const clientOptions: LanguageClientOptions = {
    documentSelector: buildDocumentSelector(config.enabledLanguages),
    outputChannel: statusBar?.output,
    diagnosticCollectionName: "rust-graph",
    initializationOptions: { completion: true, rename: true },
    errorHandler: errorHandler(),
  };

  const next = new LanguageClient("rustGraph", "rust-graph", serverOptions, clientOptions);
  next.onNotification("rustGraph/status", (status: GraphStatus) => handleStatus(status));
  next.onDidChangeState((event: StateChangeEvent) => {
    log("[client] state " + State[event.oldState] + " -> " + State[event.newState]);
    if (event.newState === State.Stopped && !stopping && client === next) {
      client = undefined;
      scheduleRestart();
    }
  });

  client = next;
  statusBar?.setStatus({ state: "starting" });
  log("[start] root=" + root + " lsp=" + lspPath + " graph=" + (graphResolution.path ?? "auto"));
  try {
    await next.start();
    await next.setTrace(traceValue(config.trace));
    if (stabilityTimer) {
      clearTimeout(stabilityTimer);
    }
    stabilityTimer = setTimeout(() => {
      stabilityTimer = undefined;
      restartAttempts = 0;
    }, 10000);
  } catch (error) {
    log("[error] client start failed: " + String(error));
    if (client === next) {
      client = undefined;
    }
    statusBar?.setStatus({ state: "error", error: String(error) });
    scheduleRestart();
  }
}

async function restartClient(): Promise<void> {
  if (!contextRef) {
    return;
  }
  restartAttempts = 0;
  failureBurstToastShown = false;
  await stopClient();
  await startClient(contextRef);
}

async function rebuildGraph(): Promise<void> {
  const active = client;
  if (!active) {
    void vscode.window.showWarningMessage("rust-graph: language server is not running.");
    return;
  }
  try {
    await active.sendRequest("workspace/executeCommand", {
      command: "rustGraph.serverRebuild",
      arguments: [],
    });
    void vscode.window.showInformationMessage("rust-graph: rebuild triggered.");
  } catch (error) {
    void vscode.window.showErrorMessage("rust-graph: rebuild failed: " + String(error));
  }
}

function showStatus(): void {
  statusBar?.showDetails({
    ...lastStatus,
    root: lastStatus.root ?? vscode.workspace.workspaceFolders?.[0]?.uri.fsPath,
    lspBinary: currentLspPath,
    graphBinary: currentGraphPath ?? "auto",
    rebuildOnSave: currentConfig?.rebuildOnSave,
  });
}

export function activate(context: vscode.ExtensionContext): Promise<ExtensionApi> {
  if (!activation) {
    activation = activateOnce(context);
  }
  return activation;
}

async function activateOnce(context: vscode.ExtensionContext): Promise<ExtensionApi> {
  contextRef = context;
  currentConfig = readConfig();
  statusBar = new StatusBar();
  context.subscriptions.push({ dispose: () => statusBar?.dispose() });

  context.subscriptions.push(
    vscode.commands.registerCommand("rustGraph.restart", async () => {
      await restartClient();
    }),
    vscode.commands.registerCommand("rustGraph.rebuild", async () => {
      await rebuildGraph();
    }),
    vscode.commands.registerCommand("rustGraph.showStatus", () => {
      showStatus();
    }),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (!currentConfig.rebuildOnSave || !matchesExtension(doc.uri.fsPath, currentConfig.enabledLanguages)) {
        return;
      }
      const active = client;
      if (!active) {
        return;
      }
      void active
        .sendNotification("workspace/didChangeWatchedFiles", {
          changes: [{ uri: doc.uri.toString(), type: 2 }],
        })
        .catch((error) => log("[save] notify failed: " + String(error)));
    }),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (!event.affectsConfiguration("rustGraph")) {
        return;
      }
      const nextConfig = readConfig();
      if (JSON.stringify(nextConfig) === JSON.stringify(currentConfig)) {
        return;
      }
      log("[config] rustGraph settings changed; restarting client");
      void restartClient();
    })
  );

  await startClient(context);

  return {
    getStatus: () => lastStatus,
    getClientState: () => client?.state,
    getLspPath: () => currentLspPath,
    getGraphPath: () => currentGraphPath,
    getDebugState: () => ({
      hasClient: client !== undefined,
      state: client?.state,
      stopping,
      restartAttempts,
      lastStatus,
      logLines: logLines.slice(-40),
    }),
  };
}

export async function deactivate(): Promise<void> {
  activation = undefined;
  stopping = true;
  await stopClient();
  statusDisposable?.dispose();
  statusBar?.dispose();
  statusBar = undefined;
  contextRef = undefined;
}
