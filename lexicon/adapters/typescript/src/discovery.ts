import * as fs from "node:fs";
import * as path from "node:path";
import * as ts from "typescript";
import { EXCLUDED_DIRECTORIES, loadIgnorePolicy, type IgnorePolicy } from "./ignore";
import { createSvelteCompilerHost } from "./svelte";

export { EXCLUDED_DIRECTORIES };

export function normalizeRelative(root: string, absolutePath: string): string {
  return path.relative(root, absolutePath).split(path.sep).join("/") || ".";
}

export function moduleKeyFor(relativePath: string): string {
  return relativePath.replace(/(?:\.svelte|(?:\.d)?\.(?:[cm]?[jt]sx?))$/i, "");
}

export type RepositoryFiles = { directories: string[]; files: string[] };

export type PathMapping = {
  baseUrl: string;
  pattern: string;
  scope: string;
  targets: string[];
};

export type TypeScriptProgram = {
  checker: ts.TypeChecker;
  program: ts.Program;
};

function largestFileSummary(root: string, files: string[]): string {
  let largestPath = "";
  let largestBytes = -1;
  for (const relativePath of files) {
    try {
      const size = fs.statSync(path.join(root, relativePath.split("/").join(path.sep))).size;
      if (size > largestBytes) {
        largestBytes = size;
        largestPath = relativePath;
      }
    } catch {
      // Ignore stat errors while formatting a diagnostic.
    }
  }
  return largestPath ? `; largest: ${largestPath} (${largestBytes} bytes)` : "";
}

export function wrapStackOverflowError(
  error: unknown,
  root: string,
  files: string[],
  phase: string,
  currentFile?: string,
): never {
  if (error instanceof RangeError) {
    const location = currentFile ? ` on ${currentFile}` : "";
    const detail = currentFile ? "" : largestFileSummary(root, files);
    throw new Error(
      `TypeScript adapter stack overflow during ${phase}${location} `
      + `(${files.length} files in program${detail}): ${error.message}. `
      + "Exclude generated, vendored, or cache directories in .lexiconignore.",
    );
  }
  throw error;
}

export function createTypeScriptProgram(root: string, files: string[]): TypeScriptProgram {
  const configPath = ["tsconfig.json", "jsconfig.json"]
    .map((name) => path.join(root, name))
    .find((candidate) => fs.existsSync(candidate) && fs.statSync(candidate).isFile());
  let options: ts.CompilerOptions = {
    allowArbitraryExtensions: true,
    allowJs: true,
    allowNonTsExtensions: true,
    checkJs: true,
    jsx: ts.JsxEmit.Preserve,
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Node10,
    noEmit: true,
    skipLibCheck: true,
    target: ts.ScriptTarget.ESNext,
  };
  if (configPath) {
    const config = ts.readConfigFile(configPath, ts.sys.readFile);
    if (!config.error) {
      const parsed = ts.parseJsonConfigFileContent(config.config, ts.sys, path.dirname(configPath), { noEmit: true, skipLibCheck: true }, configPath);
      options = {
        ...parsed.options,
        allowArbitraryExtensions: true,
        allowJs: true,
        allowNonTsExtensions: true,
        checkJs: true,
        jsx: parsed.options.jsx ?? ts.JsxEmit.Preserve,
        noEmit: true,
        skipLibCheck: true,
      };
    }
  }
  const rootNames = files.map((relativePath) => path.join(root, relativePath.split("/").join(path.sep)));
  const host = createSvelteCompilerHost(root, options);
  try {
    const program = ts.createProgram({ rootNames, options, host });
    return { checker: program.getTypeChecker(), program };
  } catch (error) {
    wrapStackOverflowError(error, root, files, "program creation");
  }
}

export function readPathMappings(root: string, policy: IgnorePolicy = loadIgnorePolicy(root)): PathMapping[] {
  const mappings: PathMapping[] = [];
  for (const configPath of projectConfigPaths(root, policy)) {
    const parsed = ts.parseConfigFileTextToJson(configPath, fs.readFileSync(configPath, "utf8"));
    const compilerOptions = parsed.config?.compilerOptions;
    const paths = compilerOptions?.paths;
    if (!paths || typeof paths !== "object" || Array.isArray(paths)) continue;
    const configDirectory = path.dirname(configPath);
    const scope = normalizeRelative(root, configDirectory);
    const baseUrl = normalizeRelative(
      root,
      path.resolve(configDirectory, typeof compilerOptions.baseUrl === "string" ? compilerOptions.baseUrl : "."),
    );
    for (const [pattern, rawTargets] of Object.entries(paths as Record<string, unknown>)) {
      const wildcardCount = (pattern.match(/\*/g) ?? []).length;
      if (wildcardCount > 1 || !Array.isArray(rawTargets)) continue;
      const targets = rawTargets.filter(
        (target): target is string => typeof target === "string" && (target.match(/\*/g) ?? []).length <= 1,
      );
      if (targets.length > 0) mappings.push({ baseUrl, pattern, scope, targets });
    }
  }
  return mappings.sort((left, right) =>
    left.scope.localeCompare(right.scope)
    || left.pattern.localeCompare(right.pattern)
    || left.baseUrl.localeCompare(right.baseUrl));
}

function projectConfigPaths(root: string, policy: IgnorePolicy): string[] {
  const configs: string[] = [];
  const walk = (directory: string): void => {
    const entries = fs.readdirSync(directory, { withFileTypes: true }).sort((left, right) => left.name.localeCompare(right.name));
    const names = new Set(entries.filter((entry) => entry.isFile()).map((entry) => entry.name));
    if (names.has("tsconfig.json")) configs.push(path.join(directory, "tsconfig.json"));
    else if (names.has("jsconfig.json")) configs.push(path.join(directory, "jsconfig.json"));
    for (const entry of entries) {
      if (!entry.isDirectory()) continue;
      const absolute = path.join(directory, entry.name);
      const relative = normalizeRelative(root, absolute);
      if (policy.isIgnoredDirectChild(relative, entry.name, true)) continue;
      walk(absolute);
    }
  };
  walk(root);
  return configs;
}

export function scanRepository(root: string, policy: IgnorePolicy = loadIgnorePolicy(root)): RepositoryFiles {
  const directories = ["."];
  const files: string[] = [];
  const walk = (directory: string): void => {
    const entries = fs.readdirSync(directory, { withFileTypes: true }).sort((left, right) => left.name.localeCompare(right.name));
    for (const entry of entries) {
      const absolute = path.join(directory, entry.name);
      const relative = normalizeRelative(root, absolute);
      if (entry.isDirectory()) {
        if (policy.isIgnoredDirectChild(relative, entry.name, true)) continue;
        directories.push(relative);
        walk(absolute);
      } else if (entry.isFile() && /\.(?:[cm]?[jt]sx?|svelte)$/i.test(entry.name)) {
        if (policy.isIgnoredDirectChild(relative, entry.name, false)) continue;
        files.push(relative);
      }
    }
  };
  walk(root);
  directories.sort();
  files.sort();
  return { directories, files };
}
