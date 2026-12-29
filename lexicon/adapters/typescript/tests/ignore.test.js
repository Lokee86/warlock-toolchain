const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const test = require("node:test");

const ADAPTER_ROOT = path.resolve(__dirname, "..");
const CLI = path.join(ADAPTER_ROOT, "dist", "cli.js");

function writeTree(root, files) {
  for (const [relativePath, content] of Object.entries(files)) {
    const full = path.join(root, relativePath);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, content, "utf8");
  }
}

function runCli(repo, extraEnv = {}) {
  return spawnSync(process.execPath, [CLI, "--repo", repo, "--output", "-"], {
    encoding: "utf8",
    env: { ...process.env, ...extraEnv },
  });
}

function parseFacts(stdout) {
  return stdout
    .trim()
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

test("excludes toolchain state and versioned Go caches without pruning source named by old state overrides", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-ts-ignore-"));
  try {
    const deepExpr = "var x = 1" + "+1".repeat(60000) + ";\n";
    writeTree(root, {
      "src/app.ts": "export function app(): number { return 1; }\n",
      "pkg/mod/own.ts": "export const own = 2;\n",
      ".devenv/state/go/pkg/mod/golang.org/x/pkgsite@v0.0.1/frontend/bundle.min.js": deepExpr,
      ".direnv/flake-inputs/cached.ts": "export const direnvOnly = 1;\n",
      ".gocache/mod/cached.ts": "export const gocacheOnly = 1;\n",
      ".gopath/pkg/mod/example.com/lib@v1.2.3/index.ts": "export const gopathOnly = 1;\n",
      "custom/pkg/mod/example.com/lib@v1.2.3/vendor.ts": "export const versionedMod = 1;\n",
    });

    const result = runCli(root, { LEXICON_STATE_DIR: "src" });
    assert.equal(result.status, 0, result.stderr);
    const facts = parseFacts(result.stdout);
    const filePaths = facts
      .filter((record) => record.record === "node" && record.kind === "file")
      .map((record) => record.path)
      .sort();
    assert.deepEqual(filePaths, ["pkg/mod/own.ts", "src/app.ts"]);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("honors .lexiconignore rules including comments, globs, negation, and ignored tsconfig", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-ts-lexiconignore-"));
  try {
    writeTree(root, {
      ".lexiconignore": [
        "# Repository exclusions",
        "local-cache/",
        "/root-only/",
        "generated/*.ts",
        "!generated/keep.ts",
        "**/*.gen.ts",
        "",
      ].join("\n"),
      "src/main.ts": "export const main = 1;\n",
      "src/root-only/kept.ts": "export const nestedRootOnly = 2;\n",
      "root-only/dropped.ts": "export const topRootOnly = 3;\n",
      "local-cache/tsconfig.json": "{ invalid json\n",
      "local-cache/ignored.ts": "export const cached = 4;\n",
      "generated/drop.ts": "export const drop = 5;\n",
      "generated/keep.ts": "export const keep = 6;\n",
      "src/nested/auto.gen.ts": "export const autoGen = 7;\n",
    });

    const result = runCli(root);
    assert.equal(result.status, 0, result.stderr);
    const facts = parseFacts(result.stdout);
    const filePaths = facts
      .filter((record) => record.record === "node" && record.kind === "file")
      .map((record) => record.path)
      .sort();
    assert.deepEqual(filePaths, [
      "generated/keep.ts",
      "src/main.ts",
      "src/root-only/kept.ts",
    ]);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("reports actionable diagnostic on stack overflow and succeeds once excluded in .lexiconignore", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-ts-overflow-"));
  try {
    const deepExpr = "var x = 1" + "+1".repeat(60000) + ";\n";
    writeTree(root, {
      "src/ok.ts": "export const ok = 1;\n",
      "src/overflow.js": deepExpr,
    });

    const failed = runCli(root);
    assert.equal(failed.status, 1);
    assert.match(failed.stderr, /TypeScript adapter stack overflow/);
    assert.match(failed.stderr, /src\/overflow\.js/);
    assert.match(failed.stderr, /\.lexiconignore/);

    fs.writeFileSync(path.join(root, ".lexiconignore"), "src/overflow.js\n", "utf8");
    const recovered = runCli(root);
    assert.equal(recovered.status, 0, recovered.stderr);
    const filePaths = parseFacts(recovered.stdout)
      .filter((record) => record.record === "node" && record.kind === "file")
      .map((record) => record.path);
    assert.deepEqual(filePaths, ["src/ok.ts"]);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
