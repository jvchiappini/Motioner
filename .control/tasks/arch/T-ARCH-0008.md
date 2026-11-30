---
id: T-ARCH-0008
titulo: Retire the remaining ferrous_ui_core pieces after the Phase 0 controller move
estado: backlog
prioridad: media
tipo: refactor
creado_por: agente
asignado_a: agente
creado: 2026-11-30
actualizado: 2026-11-30
depende_de: []
bloqueado_por: null
version_schema: 1
---

## Contexto

Phase 0 of prompt 15 moved the UI controllers into GUIMaker. Some `ferrous_ui_core` pieces are still used by `ferrous_gui` and `ferrous_editor`.

## Criterios de aceptacion
- [ ] Every remaining `ferrous_ui_core` item is listed with its users
- [ ] Each item is moved into GUIMaker or deleted
- [ ] `ferrous_ui_core` is removed from the workspace, or a short ADR says why it stays

## Notas del agente

