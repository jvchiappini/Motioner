---
id: T-RENDER-0018
titulo: sRGB blending by default for Motioner compositions (blend space)
estado: backlog
prioridad: alta
tipo: feature
creado_por: usuario
asignado_a: agente
creado: 2026-12-02
actualizado: 2026-12-02
depende_de: []
bloqueado_por: null
version_schema: 1
---

## Contexto

The engine composites premultiplied colour in linear light into an sRGB
target (D-0028). Physically correct, but dark shapes on light backgrounds
look thin and jagged because a 50 % coverage edge of black over white lands
near sRGB 188 instead of 128. After Effects (default), Figma, browsers and SVG
renderers blend in display-referred sRGB. The user decided on 2026-12-02 that
sRGB blending is the default and linear stays a per-composition option. The
decision is D-0065.

Measured on `examples/rig/mascot_demo.motion`, frame 30, the eyes at 57 %
zoom: 646 edge greys above 160 and 202 below 128.

## Criterios de aceptacion
- [x] ADR D-0065 decides blending, interpolation, backward compatibility,
      precision and the editor preview.
- [x] `comp(..., blend_space="srgb" | "linear")`, default `"srgb"`, parsed,
      stored, printed by bake and preserved by write-through.
- [x] The engine gets a generic `BlendSpace2d` for Pure2D: shape, sprite and
      text pipelines, offscreen layers, effect chain, masks and every
      `CompositeMode2d`, with exact piecewise sRGB curves and correct
      premultiplied alpha in both spaces.
- [x] `crates/ferrous_2d/docs/blend-space.md` with the formulas and a
      `mkdocs.yml` entry.
- [x] GPU tests pin a 50 % coverage black-on-white edge at 128 ± 1 in sRGB
      and 188 ± 1 in linear, and 50 % white over black in each space; every
      blend mode is tested in both spaces.
- [x] Colour keys and gradient stops interpolate in the blend space.
- [x] The headless `render` and the editor-preview engine path produce the
      same bytes for the same frame (tested).
- [x] Before/after renders and the histogram in
      `out/reports/phase20/blend/`; every changed golden reviewed one by one.

## Notas del agente

Phase P0 of prompt 20. Serial: every later phase renders on this space.

