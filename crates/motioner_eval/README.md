# motioner_eval

Deterministic evaluation from a `Document` and a frame to a flat
`RenderPlan`. It samples keyframes (including springs, beziers and every named
ease), interpolates colours and gradients in the composition's blend space,
propagates transforms and opacity through the hierarchy and resolves paints,
effects, masks, paths, meshes and text into engine-ready values.

- Pure: no wall clock, no randomness, no I/O. The preview and the export use
  the same evaluator, so they cannot drift.
- `Evaluator` reuses its plan and scratch arenas between calls; steady-state
  evaluation does not allocate.
- `noise2`/`fbm2` are the deterministic Perlin/fBm builtins shared with MDF.

Key entry points: `Evaluator::evaluate`, `Evaluator::evaluate_fractional`,
`RenderPlan`, `RenderItem`, `ease`, `sample_at`, `sample_color_at`.

Tests: `cargo test -p motioner_eval`.
