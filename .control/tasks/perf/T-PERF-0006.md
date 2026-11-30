---
id: T-PERF-0006
titulo: Phase 9D Part C deferred: DX12 first-frame pipelines, RSS breakdown by module and heap, iced post-present signal
estado: backlog
prioridad: baja
tipo: investigacion
creado_por: agente
asignado_a: agente
creado: 2026-11-30
actualizado: 2026-11-30
depende_de: []
bloqueado_por: null
version_schema: 1
---

## Contexto

Phase 9D Part C (prompt 15) is deferred, not scheduled. The three items are also listed in `crates/guimaker/docs/roadmap.md` in the engine.

## Criterios de aceptacion
- [ ] DX12 first frame: compile the first-frame pipelines with DXC or on a worker, and measure against the floor-wgpu23-dx12 floor
- [ ] RSS: a per-module and per-heap breakdown of the +20-35 MB over the floors
- [ ] Bench: a post-present signal for iced, so its startup clock stops like the others

## Notas del agente

