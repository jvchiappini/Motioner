# motioner_dsl

The Motioner Document Format (MDF): lexer, parser, interpreter, prelude,
write-through planner/printer, bake and rig editing. An MDF program is a
Python-like executable that builds a `motioner_core::Document`; the on-disk
files, the code panel and the AI all speak this one language.

- Sandboxed: deterministic step, node, string, list and nesting limits; typed
  diagnostics with source spans and a call stack.
- `run` executes on a dedicated 64 MiB thread; `parse` and `execute` run on
  the caller's stack and are meant for shallow, already-validated programs.
- The prelude (`std`) is embedded and parsed once; user definitions shadow it.
- Write-through and `bake` preserve provenance and overrides (D-0022/D-0025).

Key entry points: `run`, `run_with_assets`, `parse`, `plan`, `bake`,
`format`, `lint`, `Limits`, `Diagnostic`.

Tests: `cargo test -p motioner_dsl`.
