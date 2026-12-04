---
id: T-RENDER-0017
titulo: Finishing effects and colour: grading, LUT, grain, vignette, chromatic aberration, adjustment layers
estado: in_progress
prioridad: alta
tipo: feature
creado_por: usuario
asignado_a: agente
creado: 2026-11-04
actualizado: 2026-12-04
depende_de: []
bloqueado_por: null
version_schema: 1
---
## Contexto

Today `node.effect` has three kinds (`drop_shadow`, `blur`, `glow`; D-0032).
The "film" look of professional motion design comes from finishing passes.
Asked by the user on 2026-11-04 ("super profesional").

## Criterios de aceptacion
- [ ] Colour: `levels`, `curves` (per channel), `hue_saturation`,
      `exposure`, `white_balance` and `lut` (a .cube asset), all keyable
- [ ] Texture: `grain` (deterministic per frame, size/amount), `noise`
- [ ] Lens: `vignette`, `chromatic_aberration`, `directional_blur`,
      `radial_blur`, `displacement` (map from another node)
- [ ] Adjustment layers: an effect stack that applies to everything below it
- [ ] Every effect is a generic FerrousEngine pass (documented, tested) and
      a D-0032 effect kind in MDF with `<kind>.<param>` channels
- [ ] Goldens per effect; render cost of each pass in the phase report

## Notas del agente

P1 lane B delivered the engine half in commit `1c3c3be`:
`Effect2d::{Levels, Curves, HueSaturation, Exposure, WhiteBalance, Lut,
Grain, Noise, Vignette, ChromaticAberration, DirectionalBlur, RadialBlur,
Displacement}` in `crates/ferrous_2d/src/render/finishing.rs`, the `.cube`
loader in `crates/ferrous_assets/src/lut.rs`, docs
`crates/ferrous_2d/docs/finishing-effects.md`, 27 GPU tests in
`crates/ferrous_renderer/tests/pure2d_finishing.rs` and the 1920x1080 cost
harness `crates/ferrous_renderer/examples/pure2d_finishing_cost.rs`.

Still P2 lane B2: Motioner `EffectKind`/MDF `<kind>.<param>` channels, spec →
dsl → eval → plan → render, LUT assets through `motioner_io`, adjustment
layers (D-0067), goldens per effect and the per-effect render cost in the P2
report. Only then can the boxes above be checked.

Pairs with T-NLE-0002 (transitions) for a "pro finish" prompt.
