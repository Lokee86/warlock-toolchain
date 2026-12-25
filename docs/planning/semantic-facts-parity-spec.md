# Semantic Facts v1 Multi-Language Parity Specification

Parent index: [Planning](INDEX.md)

## Purpose

Specify the complete, implementable design for rolling out [`semantic-facts-v1`](../../lexicon/spec/semantic-facts-v1.md) across the remaining Tier-1 and selected Tier-2 Lexicon adapters — **Go**, **C#**, **Java**, **Kotlin**, and **Ruby** (error-handling only) — alongside verification of the existing **TypeScript / JavaScript** implementation, so Pitlord's `swallowed-error` and `unobserved-outcome` analyzers achieve 9-language coverage for Warlock Toolchain `v0.8.0` and `v1.0.0`.

## Overview

`semantic-facts-v1` decouples language syntax from Pitlord's semantic safety rules: Lexicon adapters emit normalized `protocol` nodes and `contains` edges, and `pitlord-scan` evaluates `swallowed-error` and `unobserved-outcome` purely over those normalized records in Arcana snapshots (failing closed whenever a file lacks the required capability node).

### Current vs. Target Coverage

| Language | Adapter Runtime | Current Status | Target Capabilities |
| --- | --- | --- | --- |
| **Rust** | Native Rust (`lexicon/src/adapters/rust/`) | Implemented | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **Python** | Native Rust (`lexicon/src/adapters/python/`) | Implemented | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **TypeScript / JavaScript** | Node/TS bridge (`lexicon/adapters/typescript/`) | Implemented (needs `pitlord-scan` regression test parity) | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **Blood** | Native Rust (`lexicon/src/adapters/blood/`) | Implemented | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **Go** | Native Rust + `go-semantic` helper | Implemented (helper protocol v3; Go compile + real-corpus calibration gates pending CI) | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **C#** | Native Rust + Roslyn helper | Implemented (C# compile + real-corpus calibration gates pending CI) | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **Java** | Native Rust (`lexicon/src/adapters/java/`) | Implemented | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **Kotlin** | Native Rust (`lexicon/src/adapters/kotlin/`) | Implemented | `control-flow,error-handling,calls,source-spans,outcome-obligations` |
| **Ruby** | Native Rust (`lexicon/src/adapters/ruby/`) | Implemented (error-handling only) | `control-flow,error-handling,calls,source-spans` |
| **C/C++, GDScript, LotusScript, Generic** | Native Rust | Explicitly out of scope for `v1.0.0` (fail closed) | None |

---

## Normative Cross-Adapter Invariants

Every adapter specified in this document MUST satisfy all invariants below.

### 1. Canonical Node Shapes & Identities

All semantic records use ordinary `facts-v1` `protocol` nodes with `owner = Some(<repo-relative-path>)` (ensuring incremental per-file replacement) and `contains` edges:

| Record | `name` | `qualified_name` / identity input | Edge |
| --- | --- | --- | --- |
| Capability | `semantic-capabilities:<lang>:<caps>` | `@semantic/capabilities/<lang>/<relpath>` | None (file-owned) |
| Error handler | `error-handler:<lang>` | `@semantic/error-handler/<lang>/<relpath>:<stable-loc>` | None (file-owned; `span` = handler clause) |
| Error action | `error-action:<action>` | `<handler-qname>/<action>:<line>:<col>` | `handler --contains--> action` |
| Error flow | `error-flow:<flow>` | `<handler-qname>/flow-<flow>:<line>:<col>` | `handler --contains--> flow` |
| Outcome operation | `outcome-operation:<lang>:<obligation>` | `@semantic/outcome-operation/<lang>/<relpath>:<stable-loc>` | None (file-owned; `span` = call/expr) |
| Outcome consume | `outcome-action:consume` | `<op-qname>/consume:<line>:<col>` | `op --contains--> consume` |

- `<caps>` MUST be serialized in canonical registry order: `control-flow,error-handling,calls,source-spans,outcome-obligations` (or the exact prefix `control-flow,error-handling,calls,source-spans` for Ruby).
- Each distinct `<action>` (`propagate`, `record`, `recover`) and `<flow>` (`fallback`, `enclosing-propagation`, `intentional-suppression`, `continuation`) MUST be emitted **at most once per handler** (choosing the first deterministic evidence span in source order).
- `<stable-loc>` MUST be deterministic for identical source bytes and MUST NOT include absolute checkout paths. Where an enclosing callable symbol identity is available (e.g., `<callable-key>@<ordinal>` or `<line>:<col>`), prefer line-shift-resilient keys matching `lexicon/src/adapters/rust/semantic_facts.rs`; otherwise `<start_line>:<start_col>` is acceptable provided it is deterministic and collision-free.

### 2. Generated-Source Suppression

An adapter MUST omit all `semantic-facts-v1` protocol nodes (including the capability node) for any file identified as generated or machine-owned, while keeping all ordinary structural facts intact:

- **Shared header rule (all 5 adapters):** Scan the first `4096` bytes of the file (UTF-8 lossy, lowercased) for any of:
  - `"code generated"`
  - `"do not edit"`
  - `"@generated"`
  - `"<auto-generated"`
  - `"auto-generated file"`
- **Language-specific filename rules:**
  - Go: `*_gen.go`, `*.pb.go`, `*_string.go`, `zz_generated.*.go`
  - C#: `*.g.cs`, `*.g.i.cs`, `*.Designer.cs`, `*.generated.cs`
  - Java / Kotlin: `**/generated/**` or `@javax.annotation.Generated` / `@javax.annotation.processing.Generated` annotation on top-level type

### 3. Determinism, Incremental Ownership & Performance Budgets

- **Zero extra parses / zero extra subprocesses:** Semantic collection MUST run over the existing CST/AST/tokens/compiler model already built during Pass 1 or the single helper invocation.
- **Adapter latency budget:** Adding `semantic-facts-v1` MUST add **< 10% wall time** on representative corpora (consistent with Blood's ~0 ms delta at 133 ms on `saadel/bctx`).
- **Worker & shard determinism:** Output MUST remain byte-identical across `workers=1` vs. `workers=N` and `shards=1` vs. `shards=M`.
- **Incremental ownership:** Every protocol node and `contains` edge MUST carry `owner = Some(<repo-relative-path>)` so incremental file edits replace prior semantic facts cleanly with full-rebuild equivalence.
- **Adapter fingerprint:** Bump the adapter's `implementation_version()` / fingerprint (and `go-semantic` `VERSION` for Go) so existing snapshots automatically re-analyze on upgrade.

### 4. Fail-Closed Precision Policy

- **No speculative outcome obligations:** An adapter MUST NOT emit `outcome-operation` for a call merely because it *might* fail dynamically. Emit only when the return type or construct is statically proven to carry a `fallible` or `async` obligation.
- **Consumer contract:** `pitlord-scan` requires NO analyzer code changes. A handler triggers `swallowed-error` iff its file advertises `control-flow,error-handling,calls,source-spans` and the handler contains none of `error-action:{propagate,record,recover}` or `error-flow:{fallback,enclosing-propagation,intentional-suppression}` (`error-flow:continuation` does NOT suppress). An operation triggers `unobserved-outcome` iff its file advertises `calls,source-spans,outcome-obligations` and has no `outcome-action:consume`.

---

## Language Specifications

### 1. Go (`lexicon/adapters/go-semantic/` + `lexicon/src/adapters/go/`)

#### 1.1 Architectural Seam & Wire Protocol (Observation Protocol v3)
Per `lexicon/docs/ADAPTER_AUTHORING.md`, `go-semantic` MUST NOT emit `facts-v1` records or canonical Lexicon IDs. Instead, extend the private helper observation protocol (`lexicon/adapters/go-semantic/protocol.go` and `lexicon/src/adapters/go/protocol.rs`):

- Bump helper `protocol_version` (`2` → `3`) and `lexicon/adapters/go-semantic/VERSION`.
- Add `SemanticFiles []SemanticFileObservation` to the helper response payload:
  ```go
  type SemanticFileObservation struct {
      Path       string                       `json:"path"`       // repo-relative forward-slash
      Generated  bool                         `json:"generated"`  // true => Rust omits capability + records
      Handlers   []ErrorHandlerObservation    `json:"handlers"`
      Outcomes   []OutcomeOperationObservation `json:"outcomes"`
  }

  type ErrorHandlerObservation struct {
      Key     string                   `json:"key"`     // stable within file, e.g. "<fn-key>#<ordinal>" or "<line>:<col>"
      Span    SpanObservation          `json:"span"`
      Actions []SemanticTagObservation `json:"actions"` // kind: "propagate" | "record" | "recover"
      Flows   []SemanticTagObservation `json:"flows"`   // kind: "fallback" | "enclosing-propagation" | "intentional-suppression" | "continuation"
  }

  type OutcomeOperationObservation struct {
      Key          string           `json:"key"`
      Obligation   string           `json:"obligation"` // "fallible"
      Span         SpanObservation  `json:"span"`
      ConsumeSpan  *SpanObservation `json:"consume_span,omitempty"`
  }
  ```
- Add `lexicon/src/adapters/go/semantic_protocol_facts.rs` to validate incoming observation kinds/spans (fail-closed on unknown kinds or out-of-inventory paths) and materialize canonical `facts-v1` `protocol` nodes + `contains` edges.

#### 1.2 Error-Handler Detection (using `go/ast` + `go/types`)
Emit `error-handler:go` for:
1. **`if` statements checking an `error`-typed expression against `nil`**: `if err != nil { ... }`, `if err := f(); err != nil { ... }`, where `types.Implements(tv.Type, errorInterface)` is true.
2. **Deferred panic recovery blocks**: `if r := recover(); r != nil { ... }` inside a `defer func() { ... }()`.
3. **`errors.Is` / `errors.As` error-dispatch branches** (`if errors.Is(err, ...) { ... }`, `if errors.As(err, &target) { ... }`).

Exclude `if err == nil { ... }` (the success branch is not an error handler; its `else` branch, if present, IS an error handler).

#### 1.3 Action & Flow Classification
| Class | Recognized Go Evidence |
| --- | --- |
| `error-action:propagate` | `return` carrying an `error`-typed expr (non-`nil` identifier, `fmt.Errorf`, `errors.Join`, `errors.New`, wrapped call); `panic(...)`; sending error to an error channel (`errCh <- err`) |
| `error-action:record` | Calls to `log.*`, `slog.*`, `fmt.Fprint*(os.Stderr, ...)`, `testing.T`/`B` `.Error*`/`.Fatal*`, or any method named `Error`/`Warn`/`Fatal`/`LogError`/`RecordError`/`CaptureException` on a receiver |
| `error-action:recover` | Explicit cleanup/rollback/retry/close calls inside the handler, state mutation on a non-error variable, `continue`/`break` with fallback state, or returning a non-error fallback value |
| `error-flow:fallback` | Handler leaves control into a statically identified fallback block/default return |
| `error-flow:enclosing-propagation` | Handler is inside a `defer` or cleanup block while an enclosing named error return (`err`) is already non-nil and returned |
| `error-flow:intentional-suppression` | Empty handler whose immediate preceding or interior comment explicitly documents intent (`// ignore`, `// intentionally ignored`, `// best-effort`, `// nolint:errcheck`) |
| `error-flow:continuation` | Empty handler followed by further statements in the same block with no proven fallback/propagation |

#### 1.4 Outcome-Obligation Detection (`go/types` exact)
- **Emit `outcome-operation:go:fallible`** for every `*ast.CallExpr` whose `go/types` return type is `error` or a tuple whose last element implements `error`, **excluding**:
  - `fmt.Print*` / `fmt.Fprint*` to `os.Stdout` / `os.Stderr` (idiomatic Go convention; avoids massive noise on CLI tools),
  - `(*bytes.Buffer).Write*` / `(*strings.Builder).Write*` (documented infallible `error` returns in stdlib),
  - calls inside `defer` statements where the call is `Close()` on a read-only handle? **Decision:** keep `defer f.Close()` out of `unobserved-outcome` only if `Close` is on a read-only `io.Closer` OR treat `defer x.Close()` consistently — **spec rule:** exclude `defer` statement calls from `outcome-operation:go:fallible` in v1 (since `defer` syntax cannot capture return values without a closure wrapper; `defer func() { _ = f.Close() }()` is already explicit).
- **Emit `outcome-action:consume`** iff the `error` result position is:
  1. assigned to a named non-`_` variable that is read/compared/returned/passed anywhere in the enclosing function,
  2. directly returned (`return f()`),
  3. passed directly as an argument to another call (`check(f())`),
  4. used as a condition or expression (`if f() != nil`).
- **Unconsumed (reportable):** bare expression statement `f()` or blank assignment `_ = f()` / `v, _ := f()` (unless explicitly suppressed with `// nolint:errcheck` / `// intentionally ignored`, which emits `consume`? **No:** keep `_ = f()` without comment unconsumed, and treat `// nolint:errcheck` as an explicit discard → emits `outcome-action:consume` per spec: *"consumed, transferred, awaited, handled, returned, or explicitly discarded"*).

#### 1.5 Go Test Gates
- `lexicon/adapters/go-semantic/semantic_protocol_test.go`: empty `if err != nil {}`, propagating `return err`, logging `slog.Error`, `defer recover()`, unchecked `os.WriteFile(...)`, `_ = f()`, checked `err`, generated `// Code generated ... DO NOT EDIT.` omission.
- `lexicon/src/adapters/go/semantic_protocol_tests.rs`: Rust materializer identity stability, incremental owner scoping, invalid observation kind rejection.
- `pitlord/pitlord-scan/src/semantic_swallowed_error.rs` & `semantic_unobserved_outcome.rs`: Go protocol fixtures.

---

### 2. C# (`lexicon/adapters/csharp/`)

#### 2.1 Architectural Seam
- Add `lexicon/adapters/csharp/AnalysisSemanticFacts.cs` invoked from `Analysis.cs` once per non-generated `SyntaxTree` using the already-constructed Roslyn `SemanticModel`.
- Emit `protocol` nodes and `contains` edges through existing `Facts.cs` helpers (matching `facts-v1` canonical IDs via `Contract.cs`).

#### 2.2 Error-Handler Detection (Roslyn `SyntaxTree`)
Emit `error-handler:csharp` for every `CatchClauseSyntax` (`catch (Exception ex) { ... }`, `catch { ... }`, `catch (...) when (...) { ... }`).

#### 2.3 Action & Flow Classification
| Class | Recognized C# Evidence |
| --- | --- |
| `error-action:propagate` | `ThrowStatementSyntax` (`throw;`, `throw new ...;`), `ThrowExpressionSyntax`, `ExceptionDispatchInfo.Capture(...).Throw()`, returning `Task.FromException(...)` / failed `Result` |
| `error-action:record` | `ILogger.Log*`, `Console.Error.Write*`, `Trace.TraceError`/`TraceWarning`, `Debug.Write*`, `EventSource`, or calls to methods named `Log*`/`RecordError`/`CaptureException` |
| `error-action:recover` | Non-trivial recovery calls (retry/rollback/dispose/fallback creation), state assignment, `return <fallback>` |
| `error-flow:fallback` | Catch block assigns fallback variable or exits into fallback branch |
| `error-flow:intentional-suppression` | Empty catch block with explicit suppression comment (`// ignore`, `// intentionally`, `#pragma warning disable`) |
| `error-flow:continuation` | Empty catch followed by further statements in enclosing block |

#### 2.4 Outcome-Obligation Detection (Roslyn `SemanticModel` exact)
- **Emit `outcome-operation:csharp:async`** for any `InvocationExpressionSyntax` whose `SemanticModel.GetTypeInfo(expr).Type` is:
  - `System.Threading.Tasks.Task`,
  - `System.Threading.Tasks.Task<TResult>`,
  - `System.Threading.Tasks.ValueTask`,
  - `System.Threading.Tasks.ValueTask<TResult>`.
- **Emit `outcome-action:consume`** iff the invocation is:
  1. operand of `AwaitExpressionSyntax` (`await expr`),
  2. receiver of `.ConfigureAwait(...)` (tracked outward to its parent), `.GetAwaiter()`, `.Wait()`, `.Result`, `.ContinueWith(...)`,
  3. returned (`return expr;` or expression-bodied `=> expr`),
  4. assigned to a non-discard variable/field/property that is read, or passed as an argument (e.g., `Task.WhenAll(...)`),
  5. explicitly discarded via `_ = expr;` **with** a suppression comment (bare `DoWorkAsync();` is unconsumed; `_ = DoWorkAsync();` is C#'s explicit language-level fire-and-forget discard idiom → emits `outcome-action:consume` per `semantic-facts-v1` *"explicitly discarded"*).

#### 2.5 C# Test Gates
- `lexicon/adapters/csharp/testdata/semantic/` + `lexicon/adapters/csharp/tests/test_adapter.py`: empty `catch {}`, `catch { throw; }`, `catch (Exception ex) { _logger.LogError(ex, ...); }`, fire-and-forget `DoWorkAsync();`, `await DoWorkAsync();`, `_ = DoWorkAsync();`, `*.g.cs` omission.
- `pitlord-scan` C# fixtures for `swallowed-error` and `unobserved-outcome`.

---

### 3. Java (`lexicon/src/adapters/java/`)

#### 3.1 Architectural Seam
- Pure Rust — add `lexicon/src/adapters/java/semantic.rs` called from `lexicon/src/adapters/java/mod.rs` (or `runtime.rs`) over the already-lexed token stream and parsed method ranges in `parser.rs` (zero re-lexing).
- Respect `emit_files` filtering for incremental package/file updates.

#### 3.2 Error-Handler Detection
Emit `error-handler:java` for every `catch (...) { ... }` block (including multi-catch `catch (IOException | SQLException e)`).

#### 3.3 Action & Flow Classification
| Class | Recognized Java Evidence |
| --- | --- |
| `error-action:propagate` | `throw <expr>;` inside catch block |
| `error-action:record` | Calls to `*.error(...)`, `*.warn(...)`, `*.severe(...)`, `*.log(...)`, `System.err.print*`, `*.printStackTrace()` |
| `error-action:recover` | `return <fallback>;`, rollback/close/cleanup/retry method calls, field/local state assignment, `break`/`continue` with recovery state |
| `error-flow:fallback` | Catch falls through into a proven fallback return or default assignment |
| `error-flow:intentional-suppression` | Empty catch whose exception parameter is named `ignored` / `expected` / `_` (Java 22+ unnamed variable) or contains an explicit suppression comment (`// ignore`, `// intentionally`, `@SuppressWarnings`) |
| `error-flow:continuation` | Empty catch followed by subsequent statements in the enclosing block |

#### 3.4 Outcome-Obligation Detection (Conservative Static Proof)
Emit `outcome-operation:java:async` ONLY for statically proven async operations:
1. Static factory calls `CompletableFuture.runAsync(...)`, `CompletableFuture.supplyAsync(...)`, `CompletableFuture.allOf(...)`, `CompletableFuture.anyOf(...)`,
2. `*.submit(...)` on a receiver whose declared parameter/field/local type is `ExecutorService` / `ScheduledExecutorService` / `CompletionService`,
3. Definite calls to locally declared repository methods whose parsed return type is `CompletableFuture<...>` or `Future<...>`.

Emit `outcome-action:consume` iff the call expression is chained (`.join()`, `.get()`, `.thenApply`, `.thenAccept`, `.thenRun`, `.thenCompose`, `.exceptionally`, `.handle`, `.whenComplete`), returned, assigned to a local/field that is read, or passed as an argument.

#### 3.5 Java Test Gates
- `lexicon/tests/java_adapter.rs`: empty `catch (Exception e) {}`, `catch (Exception ignored) {}` (`intentional-suppression`), `catch (IOException e) { throw new UncheckedIOException(e); }`, `catch (Exception e) { logger.error("x", e); }`, bare `CompletableFuture.runAsync(...)` vs. `.join()` / `return`, `@generated` file omission, incremental ownership, repeat-run determinism.
- `pitlord-scan` Java fixtures.

---

### 4. Kotlin (`lexicon/src/adapters/kotlin/`)

#### 4.1 Architectural Seam
- Pure Rust — add `lexicon/src/adapters/kotlin/semantic.rs` wired into `lexicon/src/adapters/kotlin/emit.rs` using the existing token slice and parsed declaration spans (zero re-lexing).

#### 4.2 Error-Handler Detection
Emit `error-handler:kotlin` for:
1. `catch (e: ...) { ... }` blocks,
2. `.onFailure { ... }`, `.recover { ... }`, `.recoverCatching { ... }` lambda handlers chained on `runCatching { ... }` or a `Result`-typed receiver.

#### 4.3 Action & Flow Classification
| Class | Recognized Kotlin Evidence |
| --- | --- |
| `error-action:propagate` | `throw <expr>`, `Result.failure(...)`, returning error sealed-class / `Either.Left` |
| `error-action:record` | `logger.*`, `log.*`, `System.err.print*`, `*.printStackTrace()` |
| `error-action:recover` | Fallback return / expression value (e.g., `try { ... } catch (e: E) { defaultVal }` used as an expression!), cleanup/retry calls, state mutation |
| `error-flow:fallback` | Expression-form `try/catch` yielding a fallback value, or `.recover { ... }` / `.getOrElse { ... }` |
| `error-flow:intentional-suppression` | Empty catch with `_` parameter (`catch (_: Exception) {}`) or explicit suppression comment |
| `error-flow:continuation` | Statement-form empty catch followed by further statements in the enclosing block |

#### 4.4 Outcome-Obligation Detection (Conservative Static Proof)
- **Emit `outcome-operation:kotlin:async`** for `async { ... }` / `scope.async { ... }` coroutine builders and definite calls to local functions returning `Deferred<...>`.
- **Emit `outcome-operation:kotlin:fallible`** for `runCatching { ... }` and definite calls to local functions whose declared return type is `Result<...>`.
- **Emit `outcome-action:consume`** iff the expression is awaited (`.await()`, `awaitAll(...)`), chained (`.getOrThrow()`, `.getOrNull()`, `.getOrDefault()`, `.getOrElse()`, `.fold()`, `.onFailure()`, `.onSuccess()`, `.recover()`), returned, assigned to a read local/property, or passed as an argument.

#### 4.5 Kotlin Test Gates
- `lexicon/tests/kotlin_adapter.rs`: statement-form empty `catch (e: Exception) {}` (swallowed) vs. expression-form `val x = try { a() } catch (e: Exception) { fallback }` (recover/fallback), `catch (_: Exception) {}` (`intentional-suppression`), bare `async { work() }` vs. `async { work() }.await()`, bare `runCatching { work() }` vs. `.getOrThrow()`, generated-file omission, determinism.
- `pitlord-scan` Kotlin fixtures.

---

### 5. Ruby (`lexicon/src/adapters/ruby/`) — Error-Handling Only

#### 5.1 Architectural Seam & Scope Decision
- Pure Rust (`tree-sitter-ruby`) — add `lexicon/src/adapters/ruby/semantic_facts.rs` invoked during the existing `tree-sitter-ruby` CST pass in `parser.rs` / `parser_visit.rs`.
- **Capabilities:** `control-flow,error-handling,calls,source-spans` (**intentionally omits `outcome-obligations`**). Because Ruby is dynamically typed with no static fallible/async return type contract, omitting `outcome-obligations` guarantees `pitlord-scan`'s `unobserved-outcome` fails closed rather than emitting false positives.

#### 5.2 Error-Handler Detection (`tree-sitter-ruby` CST nodes)
Emit `error-handler:ruby` for:
1. Every `rescue` node inside `begin ... rescue ... end`, `def ... rescue ... end`, `do ... rescue ... end`, or `class`/`module` bodies.
2. Every `rescue_modifier` node (`expr rescue fallback`), which always carries an `error-flow:fallback` (or `error-action:recover`) when the fallback expression is non-`nil`, and NO recovery action if written `expr rescue nil`? **Decision:** `expr rescue nil` is a well-known Ruby error-swallowing antipattern — emit `error-handler:ruby` with **no** `error-action:recover` for `rescue nil` (so Pitlord flags it as `swallowed-error`), and emit `error-flow:fallback` for `expr rescue <non-nil-fallback>`.

#### 5.3 Action & Flow Classification
| Class | Recognized Ruby Evidence |
| --- | --- |
| `error-action:propagate` | `raise`, `fail` (with or without arguments) |
| `error-action:record` | `logger.error`/`warn`/`fatal`, `Rails.logger.*`, `warn(...)`, `$stderr.puts`/`write` |
| `error-action:recover` | `retry`, explicit cleanup/rollback/fallback call, non-nil fallback return/expression value |
| `error-flow:fallback` | Non-nil postfix `expr rescue default_value` or rescue returning an explicit fallback |
| `error-flow:intentional-suppression` | Empty `rescue` block containing an explicit suppression comment (`# ignore`, `# intentionally`, `# rubocop:disable`) |
| `error-flow:continuation` | Empty `rescue` block followed by further statements in the enclosing method/block |

#### 5.4 Ruby Test Gates
- `lexicon/tests/ruby_adapter.rs`: empty `begin ... rescue => e; end` (swallowed), `rescue StandardError => e; raise`, `rescue => e; Rails.logger.error(e)`, `rescue; retry`, `foo rescue nil` (swallowed) vs. `foo rescue :default` (`fallback`), generated-file omission, capability string assertion (MUST NOT include `outcome-obligations`), determinism.
- `pitlord-scan`: Ruby `swallowed-error` positive test AND `unobserved-outcome` fail-closed negative test.

---

### 6. TypeScript / JavaScript Verification (`lexicon/adapters/typescript/` + `pitlord-scan`)

TypeScript and JavaScript already emit `semantic-capabilities:{typescript,javascript}:control-flow,error-handling,calls,source-spans,outcome-obligations` via `semantic-facts.ts` and `semantic-outcomes.ts`. Remaining parity tasks:
- Add end-to-end `pitlord-scan` `swallowed-error` and `unobserved-outcome` fixture tests for `typescript` and `javascript` protocol nodes (matching Rust, Python, and Blood).
- Keep `docs/reference/warlock-manual.md`, `lexicon/docs/STATUS.md`, and `docs/development/behavioral-contract-matrix.md` aligned with the implemented capability matrix.

---

## Acceptance & Rollout Gates

Before marking any language complete in `v0.8.0`:

1. **Unit & contract tests pass:** Adapter tests + `cargo test -p lexicon --test facts_contract` + `cargo test -p pitlord-scan`.
2. **Real-corpus false-positive calibration:** Run `lexicon init` → `arcana sync --repo . --fail-on-warnings` (`compatibility_warnings=0`) → `pitlord scan --repo . --analyzers semantic --json` on at least one real open-source repository per language; sample findings and confirm false positives are eliminated or documented.
3. **Performance gate:** Measure cold adapter wall time before and after; confirm **< 10% overhead**.
4. **Determinism & incremental gate:** Confirm byte-identical output across repeat runs and worker counts, plus full-rebuild equivalence after single-file incremental edits.
5. **Zero Pitlord ratchet regressions:** `python scripts/self_review.py --base origin/main` exits `0`.
6. **Documentation updated in the same PR:** `lexicon/docs/STATUS.md`, `lexicon/adapters/<lang>/README.md`, `docs/reference/warlock-manual.md`, `docs/development/behavioral-contract-matrix.md`, and `docs/development/documentation-coverage.md`.

### Implementation Sequence

| Slice | Languages | Local Testability (Windows) | PR Scope |
| --- | --- | --- | --- |
| **Slice 1** | **Java + Kotlin + Ruby** + TS/JS `pitlord-scan` tests | 100% native Rust (zero external SDKs) | 1 PR — implemented |
| **Slice 2** | **Go** (`go-semantic` protocol v3 + Rust materializer) | Portable Go + CI matrix | 1 PR — implemented (Go helper compile + oracle/incremental tests pending CI) |
| **Slice 3** | **C#** (`AnalysisSemanticFacts.cs` via Roslyn `SemanticModel`) | .NET 8 SDK / CI matrix | 1 PR — implemented (C# helper compile + adapter fixture test pending CI) |

## Related docs

- [Lexicon Semantic Fact Contract v1](../../lexicon/spec/semantic-facts-v1.md)
- [Road to Warlock Toolchain v1.0.0](v1-roadmap.md)
- [Adapter Authoring Guide](../../lexicon/docs/ADAPTER_AUTHORING.md)
- [Warlock Toolchain Usage Manual](../reference/warlock-manual.md)
- [Behavioral Contract Matrix](../development/behavioral-contract-matrix.md)

## Notes

This is a planning and design specification for `v0.8.0`. All three implementation slices are committed on the parity branch; Go and C# helper compilation, the C# Python adapter fixture, and the Go real-corpus calibration gates remain to be confirmed in CI where `go` and `dotnet` SDKs are provisioned.
