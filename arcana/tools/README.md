# Arcana smoke workloads

Run from the repository root after building the Warlock bundle with `python scripts/workflow.py build`.

```sh
python arcana/tools/smoke_app.py
python arcana/tools/smoke_operations.py
```

`smoke_app.py` exercises mixed-language analysis, fact object reuse, graph pairing and watch against a temporary checkout. `smoke_operations.py` exercises nested checkout discovery, language settings, rebuild, export, consumer execution and GC preview.

Pass `--distribution PATH` for a different bundle or `--binary PATH --adapters PATH` to select an executable and helper directory. The mixed-language workload needs Go and the bundled TypeScript runtime. [Development verification](../docs/DEVELOPMENT.md)
