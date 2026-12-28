export type TraceLevel = "off" | "messages" | "verbose";

export interface RustGraphConfig {
  lspPath: string;
  binaryPath: string;
  rebuildOnSave: boolean;
  enabledLanguages: string[];
  trace: TraceLevel;
}

export const DEFAULT_LANGUAGES: string[] = [
  ".awk", ".bas", ".bash", ".c", ".cbl", ".cc", ".cjs", ".clj", ".cljc", ".cljs", ".cls",
  ".cob", ".cpp", ".cpy", ".cr", ".cs", ".cts", ".cxx", ".d", ".dart", ".ddl", ".dpr",
  ".eex", ".elm", ".erl", ".ex", ".exs", ".f", ".f03", ".f08", ".f90", ".f95", ".for",
  ".fs", ".fsx", ".gemspec", ".go", ".gradle", ".groovy", ".h", ".heex", ".hh", ".hpp",
  ".hrl", ".hs", ".hxx", ".ipp", ".java", ".jl", ".js", ".jsx", ".ksh", ".kt", ".kts",
  ".lhs", ".lua", ".m", ".mjs", ".ml", ".mli", ".mm", ".mts", ".nim", ".pas", ".php",
  ".phtml", ".pl", ".pm", ".pp", ".ps1", ".psm1", ".py", ".pyi", ".r", ".rake", ".rb",
  ".rmd", ".rs", ".sc", ".scala", ".sh", ".sol", ".sql", ".swift", ".tcl", ".ts", ".tsx",
  ".vb", ".vbs", ".zig", ".zsh"
];

const TRACE_LEVELS: TraceLevel[] = ["off", "messages", "verbose"];

export function normalizeExtensions(values: readonly string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of values) {
    if (typeof raw !== "string") {
      continue;
    }
    const trimmed = raw.trim().toLowerCase();
    if (!trimmed) {
      continue;
    }
    const ext = trimmed.startsWith(".") ? trimmed : "." + trimmed;
    if (!seen.has(ext)) {
      seen.add(ext);
      out.push(ext);
    }
  }
  return out;
}

export function parseConfig(raw: Partial<RustGraphConfig> | undefined): RustGraphConfig {
  const input = raw ?? {};
  const enabled = Array.isArray(input.enabledLanguages)
    ? normalizeExtensions(input.enabledLanguages)
    : [];
  const trace = TRACE_LEVELS.includes(input.trace as TraceLevel)
    ? (input.trace as TraceLevel)
    : "off";
  return {
    lspPath: typeof input.lspPath === "string" ? input.lspPath.trim() : "",
    binaryPath: typeof input.binaryPath === "string" ? input.binaryPath.trim() : "",
    rebuildOnSave: typeof input.rebuildOnSave === "boolean" ? input.rebuildOnSave : true,
    enabledLanguages: enabled.length > 0 ? enabled : [...DEFAULT_LANGUAGES],
    trace,
  };
}

export interface DocumentFilterLike {
  scheme: string;
  pattern: string;
}

export function buildDocumentSelector(extensions: readonly string[]): DocumentFilterLike[] {
  const exts = normalizeExtensions(extensions);
  if (exts.length === 0) {
    return [];
  }
  if (exts.length === 1) {
    return [{ scheme: "file", pattern: "**/*" + exts[0] }];
  }
  return [{ scheme: "file", pattern: "**/*{" + exts.join(",") + "}" }];
}

export function matchesExtension(filePath: string, extensions: readonly string[]): boolean {
  const lower = filePath.toLowerCase();
  return normalizeExtensions(extensions).some((ext) => lower.endsWith(ext));
}
