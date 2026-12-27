import * as fs from "node:fs";
import * as path from "node:path";

export const IGNORE_FILE_NAME = ".lexiconignore";

export const EXCLUDED_DIRECTORIES = new Set([
  ".ddocs", ".demon-docs", ".blood", ".archivist",
  ".lexicon", ".arcana", ".grimoire", ".pitlord",
  ".cantrip", ".homunculus", ".incubus", ".ritual", ".warlock",
  ".git", ".hg", ".svn", ".worktrees", ".workingtrees",
  ".obsidian", ".vscode", ".idea", ".vs", ".zed", ".fleet",
  ".agents", ".agent", ".claude", ".cursor", ".codex", ".gemini",
  ".windsurf", ".aider", ".cline", ".roo", ".hermes", ".mercury",
  ".copilot", ".kilocode", ".continue", ".opencode",
  ".astro", "node_modules", "vendor", "target", "dist", "build",
  "coverage", "tmp", "log",
  ".cache", ".turbo", ".next", ".nuxt", ".parcel-cache", ".pytest_cache",
  ".devenv", ".direnv", ".gocache", ".gopath",
  ".venv", "venv", "__pycache__", "out",
]);

type IgnoreRule = {
  dirOnly: boolean;
  negated: boolean;
  regex: RegExp;
};

export type IgnorePolicy = {
  isIgnoredDirectChild(relativePath: string, name: string, isDirectory: boolean): boolean;
};

export function isGoModuleCacheEntry(relativePath: string): boolean {
  const parts = relativePath.split("/");
  const name = parts[parts.length - 1];
  const atVersion = name.lastIndexOf("@v");
  if (atVersion <= 0 || atVersion + 2 >= name.length) return false;
  const digit = name.charCodeAt(atVersion + 2);
  if (digit < 48 || digit > 57) return false;
  for (let index = 0; index + 2 < parts.length; index += 1) {
    if (parts[index] === "pkg" && parts[index + 1] === "mod") return true;
  }
  return false;
}

function stripTrailingSpaces(line: string): string {
  let end = line.length;
  while (end > 0 && line[end - 1] === " ") {
    let backslashes = 0;
    for (let cursor = end - 2; cursor >= 0 && line[cursor] === "\\"; cursor -= 1) {
      backslashes += 1;
    }
    if (backslashes % 2 === 1) break;
    end -= 1;
  }
  return line.slice(0, end);
}

function escapeRegex(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function globStar(pattern: string, index: number): [string, number] {
  if (pattern[index + 1] !== "*") return ["[^/]*", index];
  const atStart = index === 0 || pattern[index - 1] === "/";
  if (atStart && pattern[index + 2] === "/") return ["(?:.*/)?", index + 2];
  return [".*", index + 1];
}

function globCharClass(pattern: string, index: number): [string, number] {
  let close = index + 1;
  if (close < pattern.length && (pattern[close] === "!" || pattern[close] === "^")) close += 1;
  if (close < pattern.length && pattern[close] === "]") close += 1;
  while (close < pattern.length && pattern[close] !== "]") {
    if (pattern[close] === "\\" && close + 1 < pattern.length) close += 1;
    close += 1;
  }
  if (close >= pattern.length) return ["\\[", index];
  let body = pattern.slice(index + 1, close);
  if (body.startsWith("!")) body = "^" + body.slice(1);
  return [`[${body}]`, close];
}

function globToRegex(pattern: string, anchored: boolean): RegExp {
  let source = "";
  for (let index = 0; index < pattern.length; index += 1) {
    const ch = pattern[index];
    if (ch === "\\" && index + 1 < pattern.length) {
      source += escapeRegex(pattern[index + 1]);
      index += 1;
    } else if (ch === "*") {
      const [part, next] = globStar(pattern, index);
      source += part;
      index = next;
    } else if (ch === "?") {
      source += "[^/]";
    } else if (ch === "[") {
      const [part, next] = globCharClass(pattern, index);
      source += part;
      index = next;
    } else {
      source += escapeRegex(ch);
    }
  }
  return new RegExp(anchored ? `^${source}$` : `(?:^|/)${source}$`);
}

export function parseIgnoreRules(content: string): IgnoreRule[] {
  const rules: IgnoreRule[] = [];
  for (const raw of content.split(/\r?\n/)) {
    const line = stripTrailingSpaces(raw);
    if (!line || line.startsWith("#")) continue;
    let negated = false;
    let rest = line;
    if (rest.startsWith("!")) {
      negated = true;
      rest = rest.slice(1);
    }
    if (!rest) continue;
    const dirOnly = rest.endsWith("/");
    if (dirOnly) rest = rest.replace(/\/+$/, "");
    if (!rest) continue;
    let anchored = rest.startsWith("/");
    if (anchored) rest = rest.slice(1);
    if (!rest) continue;
    if (rest.includes("/")) anchored = true;
    rules.push({ dirOnly, negated, regex: globToRegex(rest, anchored) });
  }
  return rules;
}

function resolveCustomState(root: string): string | undefined {
  const envPath = process.env.LEXICON_STATE_DIR;
  if (!envPath) return undefined;
  try {
    const canonicalRoot = fs.realpathSync(root);
    const resolved = path.isAbsolute(envPath) ? envPath : path.resolve(root, envPath);
    if (!fs.existsSync(resolved)) return undefined;
    const canonicalState = fs.realpathSync(resolved);
    const relative = path.relative(canonicalRoot, canonicalState).split(path.sep).join("/");
    if (!relative || relative === "." || relative.startsWith("..")) return undefined;
    return relative;
  } catch {
    return undefined;
  }
}

export function loadIgnorePolicy(root: string): IgnorePolicy {
  const ignoreFile = path.join(root, IGNORE_FILE_NAME);
  let rules: IgnoreRule[] = [];
  if (fs.existsSync(ignoreFile) && fs.statSync(ignoreFile).isFile()) {
    rules = parseIgnoreRules(fs.readFileSync(ignoreFile, "utf8"));
  }
  const customState = resolveCustomState(root);
  return {
    isIgnoredDirectChild(relativePath: string, name: string, isDirectory: boolean): boolean {
      if (isDirectory) {
        if (
          EXCLUDED_DIRECTORIES.has(name)
          || customState === relativePath
          || isGoModuleCacheEntry(relativePath)
        ) {
          return true;
        }
      }
      let ignored = false;
      for (const rule of rules) {
        if (rule.dirOnly && !isDirectory) continue;
        if (rule.regex.test(relativePath)) ignored = !rule.negated;
      }
      return ignored;
    },
  };
}
