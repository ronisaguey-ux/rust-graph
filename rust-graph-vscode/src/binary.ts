import * as fs from "fs";
import * as path from "path";

export interface BinaryResolution {
  path?: string;
  source: "config" | "path" | "bundled" | "none";
  checked: string[];
}

export function isExecutable(candidate: string): boolean {
  try {
    const stat = fs.statSync(candidate);
    if (!stat.isFile()) {
      return false;
    }
    if (process.platform === "win32") {
      return true;
    }
    fs.accessSync(candidate, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

export function platformDir(): string {
  const os = process.platform === "win32" ? "win32" : process.platform;
  return os + "-" + process.arch;
}

export function pathCandidates(commandName: string, searchPath: string | undefined, platform: string = process.platform): string[] {
  const dirs = (searchPath ?? "").split(path.delimiter).filter((d) => d.length > 0);
  const names = platform === "win32"
    ? [commandName + ".exe", commandName + ".cmd", commandName]
    : [commandName];
  const out: string[] = [];
  for (const dir of dirs) {
    for (const name of names) {
      out.push(path.join(dir, name));
    }
  }
  return out;
}

export function bundledCandidates(commandName: string, extensionPath: string, platform: string = process.platform, arch: string = process.arch): string[] {
  const os = platform === "win32" ? "win32" : platform;
  const exe = platform === "win32" ? commandName + ".exe" : commandName;
  return [
    path.join(extensionPath, "bin", os + "-" + arch, exe),
    path.join(extensionPath, "bin", exe),
  ];
}

export function resolveBinaryPath(
  configured: string,
  commandName: string,
  extensionPath: string,
  options: { workspaceRoot?: string; searchPath?: string; platform?: string; arch?: string } = {}
): BinaryResolution {
  const platform = options.platform ?? process.platform;
  const arch = options.arch ?? process.arch;
  const checked: string[] = [];

  if (configured && configured.trim().length > 0) {
    const raw = configured.trim();
    const candidate = path.isAbsolute(raw) || !options.workspaceRoot
      ? raw
      : path.resolve(options.workspaceRoot, raw);
    checked.push(candidate);
    if (isExecutable(candidate)) {
      return { path: candidate, source: "config", checked };
    }
    return { source: "none", checked };
  }

  const searchPath = options.searchPath ?? process.env.PATH;
  for (const candidate of pathCandidates(commandName, searchPath, platform)) {
    checked.push(candidate);
    if (isExecutable(candidate)) {
      return { path: candidate, source: "path", checked };
    }
  }

  for (const candidate of bundledCandidates(commandName, extensionPath, platform, arch)) {
    checked.push(candidate);
    if (isExecutable(candidate)) {
      return { path: candidate, source: "bundled", checked };
    }
  }

  return { source: "none", checked };
}
