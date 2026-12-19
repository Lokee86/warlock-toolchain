const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { buildFacts } = require("../dist/orchestration");

test("emits normalized error-handling capabilities and actions", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-ts-semantic-"));
  fs.writeFileSync(path.join(root, "tsconfig.json"), JSON.stringify({ compilerOptions: { target: "ES2022" } }));
  fs.mkdirSync(path.join(root, "src"));
  fs.writeFileSync(path.join(root, "src", "main.ts"), [
    "declare function work(): void;",
    "export function swallowed(): void { try { work(); } catch (error) {} }",
    "export function propagated(): void { try { work(); } catch (error) { throw error; } }",
    "export function recorded(): void { try { work(); } catch (error) { console.error(error); } }",
    "export function recovered(): number { try { work(); return 1; } catch (error) { return 0; } }",
    "",
  ].join("\n"));

  const records = buildFacts(root);
  const nodes = records.filter((record) => record.record === "node");
  const edges = records.filter((record) => record.record === "edge");
  const capabilities = nodes.filter((node) => node.kind === "protocol" && String(node.name).startsWith("semantic-capabilities:typescript:"));
  const handlers = nodes.filter((node) => node.kind === "protocol" && node.name === "error-handler:typescript");
  const actions = nodes.filter((node) => node.kind === "protocol" && String(node.name).startsWith("error-action:"));

  assert.equal(capabilities.length, 1);
  assert.equal(capabilities[0].name, "semantic-capabilities:typescript:control-flow,error-handling,calls,source-spans,outcome-obligations");
  assert.equal(handlers.length, 4);
  assert.deepEqual(new Set(actions.map((node) => node.name)), new Set(["error-action:propagate", "error-action:record", "error-action:recover"]));
  const actionIds = new Set(actions.map((node) => node.id));
  assert.equal(edges.filter((edge) => edge.relation === "contains" && actionIds.has(edge.target)).length, 3);
});

test("emits downstream error-flow dispositions without treating continuation as recovery", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-ts-error-flow-"));
  fs.writeFileSync(path.join(root, "tsconfig.json"), JSON.stringify({ compilerOptions: { target: "ES2022" } }));
  fs.writeFileSync(path.join(root, "main.ts"), [
    "declare function work(): void;",
    "declare function note(): void;",
    "export function fallback(): number { try { work(); } catch {} return 1; }",
    "export function continued(): void { try { work(); } catch {} note(); }",
    "",
  ].join("\n"));

  const nodes = buildFacts(root).filter((record) => record.record === "node");
  assert.deepEqual(
    nodes.filter((node) => String(node.name).startsWith("error-flow:"))
      .sort((a, b) => a.span.start_line - b.span.start_line).map((node) => node.name),
    ["error-flow:fallback", "error-flow:continuation"],
  );
});

test("omits semantic protocol facts for generated sources", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-ts-generated-semantic-"));
  fs.writeFileSync(path.join(root, "tsconfig.json"), JSON.stringify({ compilerOptions: { target: "ES2022" } }));
  fs.writeFileSync(path.join(root, "generated.ts"), [
    "// This file is auto-generated; please do not edit!",
    "declare function work(): void;",
    "export function generated(): void { try { work(); } catch {} }",
    "",
  ].join("\n"));

  const nodes = buildFacts(root).filter((record) => record.record === "node");
  assert.equal(
    nodes.filter((node) => String(node.qualified_name ?? "").startsWith("@semantic/")).length,
    0,
  );
});

test("semantic IDs survive formatting and distinguish owners and repeated operations", (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lexicon-semantic-ids-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const body = "try { load(); } catch { return 0; }";
  const source = [
    "async function load() { return 1; }",
    "function run() {",
    "  load();",
    "  const result = load();",
    "  " + body,
    "}",
  ].join("\n");
  function ids(text, first = 1) {
    fs.writeFileSync(path.join(root, "sample.ts"), text);
    return buildFacts(root).filter(n => n.record === "node" && /^(error|outcome)-/.test(n.name) && n.span.start_line >= first)
      .map(n => n.id).sort();
  }
  const computed = 'class C { [\n"x"\n]() { try { load(`one\ntwo`); } catch {} } }';
  const owner = computed.replace('`one\ntwo`', '"one"');
  const full = (method) => "async function load(s: string) { return s; }\n" + method;
  const before = ids(full(owner));
  assert.equal(before.length, 2);
  assert.deepEqual(ids(full(owner.replace('"x"', '/* key */ "x"')).replaceAll("\n", "\r\n")), before);
  assert.deepEqual(ids(full(computed).replaceAll("\n", "\r\n")), ids(full(computed)));
  const original = ids(source);
  assert.equal(original.length, 6); // Three operations, consumption, handler and recovery.
  assert.deepEqual(ids("// heading\r\n" + source.replaceAll("\n", "\r\n")), original);
  const repeated = ids(source + "\nfunction other() { " + body + " }");
  const reordered = ids("function other() { " + body + " }\n" + source);
  assert.deepEqual(reordered, repeated);
  assert.deepEqual(ids("function other() { " + body + " }\n" + source, 2), original);
  assert.equal(repeated.length, original.length + 3);
  assert.ok(original.every(id => repeated.includes(id)));
  const extra = ids(source.replace("  load();", "  load(); load();"));
  assert.equal(extra.length, original.length + 1);
  assert.ok(original.every(id => extra.includes(id)));
});
