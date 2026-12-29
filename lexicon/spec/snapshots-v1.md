# Lexicon snapshot contract v1

Arcana stores immutable facts and snapshot manifests using this format. Each managed generation refers to one snapshot ID. [Arcana publication and recovery](../../arcana/docs/ARCHITECTURE.md)

## Layout

The versioned Arcana store contains `objects/<first-two-hex>/<remaining-hex>`, `snapshots/<64-hex>.json` and `topology/` for derived indexes. The managed `CURRENT` pointer selects a generation, and that generation's manifest identifies the fact snapshot.

## Fact objects

A fact object contains all records owned by one source file, or the shared synthetic records for one language. New objects use the deterministic binary format defined in [`objects-v2.md`](objects-v2.md); readers retain [`objects-v1.md`](objects-v1.md) and legacy JSON compatibility. `owner` and `source_content_id` are absent for a shared language object. Record ownership follows `facts-v1.md`: explicit `owner`, span path, file-node path, then the owning source node for edge and unresolved records.

The object ID is SHA-256 over:

```text
lexicon:fact-object:v1\0<object bytes>
```

The object file path omits the `sha256:` prefix and splits the first two hexadecimal characters into a directory. Existing objects are immutable. Writing different bytes under an existing ID is an error. Readers accept both binary v1 and legacy canonical JSON fact objects; writers emit binary objects only.

## Snapshot manifest

```json
{
  "version": 1,
  "state_commit": "<source inventory digest>",
  "languages": [
    {
      "language": "python",
      "adapter_version": "0.1.0",
      "schema_version": 1,
      "repository": "example",
      "analysis_config_id": "sha256:...",
      "shared_object_id": "sha256:...",
      "files": [
        {
          "path": "src/example.py",
          "language": "python",
          "content_id": "sha256:...",
          "object_id": "sha256:..."
        }
      ]
    }
  ]
}
```

Languages and files are sorted lexicographically. `shared_object_id` is omitted when the adapter emitted no unowned records.

New Rust manifests may also include optional `dependency_index_id: "sha256:..."` per language. This is an opaque Arcana-owned derived index reference. Readers can interpret the facts without loading the index. It is omitted from legacy and interim unindexed incremental manifests. Before preparing an indexed manifest, Arcana verifies the generation-bound index root and every referenced immutable partition. Legacy v1 manifests without this optional field keep their original canonical bytes, ID and full factual meaning; an indexed manifest acquires its own content-derived snapshot ID. Consumers need not open or interpret the optional index to read a complete snapshot.

The index uses a distinct `lexicon:dependency-index:v1\\0` hash domain and is stored under `topology/objects/` rather than `objects/`. A root references 64-way partition maps for adjacency/evidence, node ownership, target references and unresolved-candidate lookups. The root's signature covers the language entry's metadata and file/shared fact-object identities, excluding the optional index ID itself. A legacy lookup may create an atomic derived bootstrap pointer under `topology/bootstrap/` bound to that precise snapshot ID. This cache never rewrites the original snapshot or changes its consumer-visible facts. The one-time historical migration is isolated from the indexed planner and invokes the same canonical index builder as full analysis. A subsequent safe incremental generation reuses its migrated index without rereading the historical file objects.

Index root schema version 2 adds immutable shared-node path partitions, preserving owners even when a shared node's path becomes newly known after an addition. Version 1 roots and version 1 legacy-bootstrap pointers remain readable, and a version 1 root with shared facts incurs at most one shared-object read when upgraded by a new incremental generation. The index hash domain remains `lexicon:dependency-index:v1` with a trailing NUL, regardless of root schema version. On safe incremental publication, Arcana rewrites the affected index shards; on unprovable ownership collisions it retries complete-language analysis. Retained and pinned snapshots keep their referenced index roots and shards during GC. Uncommitted PENDING candidates block garbage collection until publication or discard.

The snapshot ID is SHA-256 over:

```text
lexicon:snapshot:v1\0<canonical manifest JSON>
```

The manifest filename omits the `sha256:` prefix. Readers must verify the manifest bytes against the requested snapshot ID before accepting it.

## Publication

Arcana validates the candidate manifest and its referenced fact and topology objects before binding the snapshot ID to the managed generation. Readers resolve the paired generation once and hold its lease through the read. [Managed repository format](../../arcana/docs/repository-snapshots.md)

## Incremental analysis

Ordinary safe source modifications update the changed files and their direct one-hop reverse dependents. The dependency scope is calculated from cross-file relationships in the previous snapshot; sensitive unresolved references can make additions require complete analysis. The adapter executes against a temporary repository containing that emission set, its one-hop forward dependencies, and required language configuration. Go expands scopes to packages and Rust expands scopes to crates.

A directly edited file with prior cross-file or unresolved relationships selects complete-language analysis before a scope is built. Scoped streams are reserved for leaf and local-only direct edits and for same-language additions, deletions, and renames in scoped structural adapters (`python`, `rust`, `blood`, `go`, `typescript`, `javascript`). Go scopes expand to same-package sibling files and re-emit forward dependency targets (reference artifacts live in the declaring file); `go`, `typescript`, and `javascript` stage transitive forward-dependency context while `python`, `rust`, and `blood` keep one-hop context. Additions matching an unresolved candidate (a Go package-directory or file-stem match, a TypeScript/JavaScript relative `./`/`../` or non-relative suffix specifier resolved against its importers, or a recorded module candidate for `python`/`rust`/`blood`) select complete-language analysis, as do structural changes in non-scoped languages. Deleting the last surviving file in a directory prunes the orphaned shared `directory` node and its `contains` edge. When a scoped stream declares its shared synthetic set complete, the replacement is merged into the language entry with path invalidation: shared nodes and edges tied to removed or re-emitted paths are dropped and the new shared records are retained. When the shared set is partial, the previous complete shared object remains authoritative. Before object replacement, unprovable shared-node ownership causes a complete-language retry. A scoped adapter failure also retries the complete language repository. Manifest and configuration changes, crate- or package-root additions, additions whose module candidates collide with unresolved relationships, cross-language renames, copies, and a missing source baseline can require a full analysis. Invalid referenced index data fails verification.
