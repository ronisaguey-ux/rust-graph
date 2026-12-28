import * as vscode from "vscode";

export type GraphState = "off" | "starting" | "ready" | "error";

export interface GraphStatus {
  state: GraphState;
  version?: string;
  root?: string;
  files?: number;
  symbols?: number;
  edges?: number;
  lastBuildMs?: number | null;
  error?: string | null;
}

export interface StatusDetails extends GraphStatus {
  lspBinary?: string;
  graphBinary?: string;
  rebuildOnSave?: boolean;
}

export function statusLabel(status: GraphStatus): string {
  switch (status.state) {
    case "off":
      return "off";
    case "starting":
      return "loading";
    case "ready": {
      const count = typeof status.symbols === "number" ? " (" + status.symbols + " symbols)" : "";
      return "ready" + count;
    }
    case "error":
      return "error";
  }
}

export function formatDetails(status: StatusDetails): string {
  const lines = [
    "rust-graph status",
    "-----------------",
    "state: " + status.state,
    "version: " + (status.version ?? "unknown"),
    "lsp binary: " + (status.lspBinary ?? "unknown"),
    "rust-graph binary: " + (status.graphBinary ?? "auto"),
    "workspace root: " + (status.root ?? "none"),
    "files: " + (status.files ?? 0),
    "symbols: " + (status.symbols ?? 0),
    "edges: " + (status.edges ?? 0),
    "last build: " + (typeof status.lastBuildMs === "number" ? status.lastBuildMs + " ms" : "n/a"),
    "rebuild on save: " + (status.rebuildOnSave ? "on" : "off"),
  ];
  if (status.error) {
    lines.push("error: " + status.error);
  }
  return lines.join("\n");
}

export class StatusBar {
  private readonly item: vscode.StatusBarItem;
  readonly output: vscode.OutputChannel;

  constructor() {
    this.item = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 100);
    this.item.name = "rust-graph";
    this.item.command = "rustGraph.showStatus";
    this.output = vscode.window.createOutputChannel("rust-graph");
    this.setStatus({ state: "off" });
  }

  setStatus(status: GraphStatus): void {
    const label = statusLabel(status);
    this.item.text = "$(database) rust-graph: " + label;
    this.item.tooltip = status.error
      ? "rust-graph: " + label + " — " + status.error
      : "rust-graph: " + label + " (click for details)";
    this.item.show();
  }

  append(line: string): void {
    this.output.appendLine(line);
  }

  showDetails(details: StatusDetails): void {
    this.output.show(true);
    this.append(formatDetails(details));
  }

  dispose(): void {
    this.item.dispose();
    this.output.dispose();
  }
}
