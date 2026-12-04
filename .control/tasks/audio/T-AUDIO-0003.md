---
id: T-AUDIO-0003
titulo: Audio effects: EQ, compressor and reverb with a mixer panel
estado: done
prioridad: alta
tipo: feature
creado_por: agente
asignado_a: agente
creado: 2026-11-04
actualizado: 2026-12-04
depende_de: []
bloqueado_por: null
version_schema: 1
---
## Contexto

Audio today is a stereo mix: per-node `gain` and `pan` (D-0032-adjacent
channels) summed by `crates/motioner_io/src/audio.rs` and played by
`crates/motioner_app/src/audio_out.rs`; export encodes the same mix. A "pro"
sound needs per-track processing and a master bus, and the editor's mixer
panel needs stable meter values.

The visual effect model is the template: an ordered stack of typed effects
whose parameters are keyable `<kind>.<param>` channels (D-0032). Audio effects
follow the same model so `key`, `edit`, overrides, bake and `query` work with
no special cases.

## Criterios de aceptacion
- [x] `eq`: three bands, low and high shelves plus one peak, keyable.
- [x] `compressor`: threshold, ratio, attack, release, makeup, knee, keyable.
- [x] `reverb`: deterministic algorithmic reverb with room size, damping, wet
      and pre-delay, keyable. Seeded, no wall clock.
- [x] `gain` and `pan` stay; the four effects are added around them.
- [x] Every parameter is a `<kind>.<param>` channel like the visual effects.
- [x] Per-track effect stacks on audio and video nodes plus a master bus.
- [x] Export renders bit-identical samples to preview for the same input at
      the project sample rate, in `f32`, with denormals flushed.
- [x] The DSP lives in a Motioner crate (or an engine audio crate if one
      exists); the ADR/decision says which and why.
- [x] An impulse-response test per effect against a pinned buffer, plus an
      export-equals-preview test.
- [x] UI request: mixer panel with per-track faders, meters and effect stack;
      the meter levels are polled through a non-allocating API.

## Notas del agente

Prompt 20 P1 lane C, commit `d1df8b9`. Model in
`crates/motioner_core/src/audio_effect.rs`, DSP in
`crates/motioner_io/src/audio_dsp.rs`, mixer order and meters in
`crates/motioner_io/src/audio.rs`, DSL/bake/overrides wired. D-0068 records
the crate choice and determinism rules. Tests: pinned EQ/compressor/reverb
impulse responses, dry-path bit equality, determinism, metered-equals-plain,
and preview/export sharing `sample_range`. The mixer panel itself is the
frontend session's work; the request is in `out/reports/phase20/ui-requests.md`.
