# motioner_core

The document model shared by Motioner: canvas and composition settings, the
node tree, animatable channels and keyframes, colours in linear storage,
gradients, visual and audio effects, masks, paths, meshes, overrides and the
rig manifest.

- Pure data and validation: no GPU, no file system, no clock, no I/O.
- `Document` is the single source of truth a program compiles into and the
  editor, evaluator, writer and renderer read.
- Public contracts are documented with rustdoc; errors are typed
  (`CoreError`, `BezierError`, `SpringError`, `ColorParseError`), never panics.

Key entry points: `Document`, `Composition`, `NodeContent`, `Animatable`,
`Ease`, `Color`, `Gradient`, `Effect`, `AudioEffect`, `MasterBus`, `MaskSpec`,
`PathGeometry`, `OverrideSet`.

Tests: `cargo test -p motioner_core`.
