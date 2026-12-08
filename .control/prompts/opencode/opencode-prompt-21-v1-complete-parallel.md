# opencode prompt 21 — Motioner 1.0 complete, in parallel: finish prompt 20 (effects in MDF, adjustment layers, NLE, transitions, rig goldens, Lottie, web player, auto-rig), LaTeX math, 3D with per-object shading, GPU particles, the node graph, the agent harness, debug tooling, and the backlog

You are the orchestrator of a very long, multi-phase job in two
repositories:

- **Motioner** at `C:\Users\jvchi\CARPETAS\Motioner`.
- **FerrousEngine dev clone** at `C:\Users\jvchi\CARPETAS\FerrousEngine`
  (it contains the GUIMaker crates, `crates/guimaker*`).

This prompt takes Motioner from where prompt 20 P1 stopped to the full 1.0
scope of `D-0010` (ROADMAP "1.0 scope"), minus the editor's look, which a
separate Claude session owns. It is long on purpose. Do every part **well**:
the quality bar below applies to every lane, and a lane that cannot meet it
stops and reports instead of shipping a shortcut.

**No performance analysis in this prompt.** See "Performance" below. Build
everything efficiently, but do not run benchmarks, editor measurements or
the perf sweep.

## Read first

1. `.control/CONTEXT.md` (the prompt 20 P0/P0b/P1 entries), `.control/SYSTEM.md`,
   `.control/ROADMAP.md`.
2. The ADRs this prompt builds on: `D-0008` (unified 2D/3D order), `D-0010`
   (1.0 scope), `D-0012` and `D-0041` (providers, harness; **no simulated
   providers**), `D-0013` (licences), `D-0016` (LaTeX), `D-0024` (commands),
   `D-0028` and `D-0065` (colour and blend space), `D-0032` (effects),
   `D-0033` (masks), `D-0036` (write-through), `D-0042`, `D-0043`, `D-0066`,
   `D-0068`.
3. Three earlier prompts that this one **executes as phases**. Their
   technical content stays the spec; the sections "Overrides" below replace
   their branch, commit, gate and ownership rules:
   - `opencode-prompt-20-pro-finish-parallel.md`: phases P2, P3 and P4;
   - `opencode-prompt-14-agent-harness.md`: phases 1 to 7;
   - `opencode-prompt-19-debug-tooling.md`: phases P0 to P8.

## Branches

- Motioner: create `feat/v1-complete` from `feat/pro-finish` (`2160153`,
  engine pin `1c3c3be`).
- Engine: create `feat/v1-complete` from `feat/pro-finish` (`1c3c3be`).
- Commit in both repos on those branches. **Do not push.** The reviewer
  pushes the engine and bumps Motioner's pin after each phase.
- To build Motioner against unpushed engine work, use a **temporary, local,
  never committed** path patch, or fetch the dev clone's commit into
  `engine/ferrous` and restore it before committing (prompt 20, "Motioner
  rules"). **Never** create a junction or symlink from a worktree to a
  working repository: `git worktree remove` follows it and deletes the
  target. To gate against an uncommitted engine, apply
  `git diff HEAD --binary` inside the worktree's submodule.

## Ownership

A separate Claude session owns **how the editor looks and is laid out**.
To avoid conflicts:

- **Do not edit** `crates/motioner_ui/**`, with one exception: editor
  `Command` variants and their execution in `crates/motioner_ui/src/command`,
  so the CLI, `ctl` and the agent tools can drive a feature. Keep those edits
  small and list them under "commands added".
- **GUIMaker** (`crates/guimaker*`): additive, generic library features only
  (new modules, new hooks), in **one** dedicated lane per phase. Do not
  restyle or rewrite existing components. The GUIMaker goldens must stay
  byte-identical; if they move, something leaked.
- New **panel** crates that prompt 19 asks for (`guimaker_devtools`) are
  yours: behaviour, data and a functional default look. The Claude session
  polishes the look later.
- Every panel, canvas, gesture or visual that the editor needs goes into
  `out/reports/phase21/ui-requests.md`. Start that file by carrying over the
  open entries of `out/reports/phase20/ui-requests.md`. For each request:
  - what the UI shows or does;
  - the public API you added for it (types, functions, commands, view
    models);
  - the file and line where it lives;
  - the test that pins it.

  Put the state and logic of every panel in a non-UI crate (a view model),
  fully tested headless, so the UI session only draws it.

**Engine rules.** Every rendering, audio, math-typesetting, particle or
debug feature is a **generic** FerrousEngine feature, with no Motioner or
MDF names. Each ships with rustdoc, a page in `crates/<crate>/docs` plus its
`mkdocs.yml` nav entry, tests, and an example where it helps. No engine
crate depends on a GUIMaker crate.

## Quality bar

Top-tier studio:
- zero duplication; typed errors; no panics on runtime paths; `unsafe_code`
  stays denied (no `unsafe` to dodge the borrow checker);
- every bug fix gets a regression test that fails without the change;
- no warnings; every `#[allow]` carries a reason;
- deterministic output: the same input renders the same bytes on the same
  backend, preview and export alike;
- every new syntax goes spec → dsl → eval → plan → render, round-trips
  through `bake` and write-through, and has undo/redo parity through
  commands;
- **real providers only**: no mock, fake or simulated LLM provider, not even
  in tests. Network tests run only with a key and are ignored otherwise;
  everything else is tested offline on captured real payloads;
- new dependencies need an ADR first (licence per `D-0013`, size,
  transitive deps, why writing it ourselves is worse);
- no BOM, no CRLF in new files.

## Performance

The user said: **no performance analysis yet.** So:

- Do **not** run `scripts/perf_bench.py`, the editor startup/idle/frame-time
  measurements, VRAM measurements, or the perf sweep. The prompt 20 P0b
  editor measurements stay **deferred**.
- Still build for efficiency from the start: no per-frame allocation on hot
  paths (reuse scratch pools), work proportional to what changed, tools and
  debug features cost zero when off, nothing runs while idle.
- Keep only the host-independent guards that already exist (allocation
  tests, zero-cost-when-off tests). Do not add timing assertions.
- Every place where you would have measured something goes into
  `out/reports/phase21/perf-todo.md` (what to measure, how, the budget it
  should meet). That list feeds the later sweep.

## Gate (every phase)

Exactly the prompt 20 gate ("Gate (every phase)"): clean worktree,
`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`,
`-j 2`, never two cargo processes at once, `cargo fmt -- --check` (never
`--all`), the full Motioner gate list, the engine gate for every touched
crate (including `--no-default-features` clippy, `RUSTDOCFLAGS=-D warnings`
docs, wasm check, machete, boundaries), and the golden rules.

- **Disk floor:** check C: before every build. Stop below 12 GB and free
  space first: `cargo clean` on worktrees you made, nothing else without
  asking. Before removing a worktree, check it has no links (`dir /AL`).
- **Goldens:** a changed render golden is accepted only after you look at
  the new image and write one line per golden in the ledger. Never bless in
  bulk.
- Paste the last line of each gate command in the phase report.

## Execution model (parallel subagents)

Same as prompts 18 to 20:

1. **Main agent, before any edit in a phase:** split the phase into lanes
   with **disjoint file lists** (the engine clone and Motioner are always
   separate lanes; a file two lanes need belongs to one, the other files a
   cross-lane request) and write the lane plan (lane, files, owner, depends
   on) in `out/reports/phase21/ledger.md`.
2. **Subagents** only edit: no cargo (`rustfmt <file>` is allowed). Each
   re-reads its own diff and hands off a note: files, intent, risks,
   cross-lane requests, tests to add or run.
3. **Main agent, after all lanes:** integrate cross-lane requests; run
   **one** gate in a clean worktree with a read-only review subagent over the
   whole diff in parallel; fix what both found; write the report; clean the
   gate worktree and report free space.

**Work one phase at a time and STOP after each phase**, gate green, with a
short report **in Spanish** at `out/reports/PHASE-21-Pn-REPORT.md`:
- what changed, with renders or screenshots under `out/reports/phase21/`;
- goldens changed and why;
- the engine commit range;
- gate results;
- `ui-requests.md` and `perf-todo.md` entries added;
- the lowest free space on C:.

The user replies "continúa con la fase N".

## Order

```
P0 control: tasks, ADRs, backlog hygiene (serial, no product code)
 ─► P1 prompt 20 P2: B2 effects in MDF + adjustment layers │ F NLE clips
                     │ G transitions │ H rig goldens │ E1 ferrous_ui_core retirement
 ─► P2 prompt 20 P3: I Lottie │ J web player │ K auto-rig
                     │ M1 math typesetting (engine) │ A1 agent conversation + Anthropic provider
 ─► P3 3D foundations: R1 engine 3D features │ R2 MDF 3D nodes + glTF
                     │ M2 math in MDF │ A2 harness loop + panel view model
 ─► P4 3D integration + particles: R3 2D/3D plan, render, goldens │ Q1 particles (engine)
                     │ Q2 particles (Motioner) │ A3 E2E runs, more providers, variants/export
 ─► P5 node graph + debug tools: N node graph │ D1 devtools engine (prompt 19 P0-P5)
                     │ D2 devtools panels (guimaker_devtools)
 ─► P6 Motioner tools + backlog: D3 prompt 19 P6-P7 │ T1 training pipeline
                     │ U1 editor backends (thumbnails, path points, rig mode) │ G1 GUIMaker a11y + IME
 ─► P7 integration, examples, docs, final report
```

---

## Phase P0 — control (serial)

1. **Backlog hygiene**, through `pctl`, with evidence (commit + test):
   - close the tasks prompt 20 P1 already delivered but that still sit in
     the backlog: `T-DSL-0011`, `T-DSL-0005`, `T-RENDER-0004`, `T-PUB-0001`
     (installer `.exe` pending only on NSIS being installed; say so),
     `T-RENDER-0018`;
   - `T-0001` duplicates `T-PERF-0005`: close it as a duplicate;
   - `T-ARCH-0007` (GUIMaker gap analysis): check it against prompt 15's
     output; close it with evidence or update it;
   - leave `T-PERF-0005` and `T-PERF-0006` open: they wait for the perf
     sweep.
2. **Fill the empty tasks** with context and acceptance criteria:
   `T-AI-0001`, `T-AI-0002`, `T-AI-0004`, `T-UI-0011`.
3. **Create tasks:** `T-DEBUG-0001` (prompt 19), `T-TEXT-0001` (LaTeX math),
   `T-GRAPH-0001` (node graph), and split `T-PHYS-0001` so particles
   (1.0) and the rigid-body spike (post-1.0) are separate tasks.
4. **ADRs** (`pctl decision-new`, next free numbers; `D-0067` stays reserved
   for adjustment layers in P1). Decide and document, with a recommendation
   followed unless you find a concrete reason against it:
   - **3D contract.** The plan boundary between 2D and 3D: a 3D layer is a
     node in the one painter order (`D-0008`), rendered offscreen and
     composited like any layer. Per-object shading model (`unlit`, `pbr`,
     `path_traced`) and how objects with different models share one depth
     buffer. Path tracer determinism: fixed sample count and seed in
     `render`; progressive in preview; same bytes on the same backend.
     Light linking semantics. Camera cuts. 2.5D (2D layers placed in a
     camera's space).
   - **Particles.** Frame-addressed determinism: scrubbing to frame N gives
     the same particles as playing to it. Recommended: stateless closed-form
     particles where the forces allow it, and a stateful simulation with
     checkpoints every N frames for the rest; a CPU oracle with a documented
     tolerance.
   - **Math typesetting.** The renderer choice under `D-0016`: a native Rust
     TeX-style math layout in a new generic engine crate, a bundled math
     font with a permissive licence (for example STIX Two Math, OFL), output
     as vector outlines and rules for the existing path pipeline. The
     supported command set, written as a table.
   - **Node graph.** The graph is a **view** of the document, not a second
     model: every graph is a valid document, every graph edit is a `D-0024`
     command that writes MDF. List which nodes exist (sources, layers,
     precomps, effects, masks/mattes, adjustment layers, transitions, 3D
     scenes, particles, audio, output) and which edits the graph allows.
   - **Agent stack.** Prompt 14's dependency ADR (HTTPS client, serde,
     keyring), written now so P2 can start.
5. Write the full lane plan for P1 in the ledger. No product code in P0.

---

## Phase P1 — finish prompt 20 P2, plus engine cleanup

- **B2, F, G, H**: exactly prompt 20 "Phase P2" (lanes B2, F, G, H),
  including `D-0067` for adjustment layers and the UI requests listed there.
  Lane F export includes the P1 audio effects.
- **E1 (engine), `T-ARCH-0008`:** list every remaining `ferrous_ui_core`
  item with its users, move each into GUIMaker (additive) or delete it, and
  remove the crate from the workspace, or write a short ADR saying why it
  stays. `ferrous_editor` may need small changes; keep them mechanical.

## Phase P2 — finish prompt 20 P3, start math and the agent

- **I, J, K**: exactly prompt 20 "Phase P3" (Lottie import/export, the wasm
  web player on `ferrous_web` with the compiled rig format, auto-rig
  suggestions).
- **M1 (engine), math typesetting.** The new crate from the P0 ADR:
  - parser for the ADR's command set (fractions, roots, sub/superscripts,
    big operators with limits, integrals, sums, matrices and environments
    like `pmatrix`/`aligned`, accents, delimiters with `\left`/`\right`,
    spacing commands, `\text`, font switches `\mathbf`, `\mathrm`,
    `\mathcal`, `\mathbb`, Greek and the common symbol set);
  - TeX's math layout rules (styles D/T/S/SS, the math font's `MATH` table
    constants, italic correction, kerning);
  - typed errors with spans for bad input, never a panic;
  - output: positioned glyph outlines and rules, each **addressable** (a
    stable index per atom) so a caller can animate parts;
  - tests: layout boxes pinned for a corpus of formulas, error spans, and
    GPU render goldens through the path pipeline.
- **A1 (Motioner), prompt 14 phases 1 and 2:** the `motioner_agent` crate,
  conversation model and sessions, the real Anthropic provider (raw HTTP,
  streaming, tool calls, images), keys in the Windows Credential Manager.

## Phase P3 — 3D foundations, math in MDF, the harness

- **R1 (engine), 3D features**, generic, on the existing PBR, shadow,
  skinning and glTF code (`ferrous_renderer`, `ferrous_assets`):
  - per-object shading model: `unlit`, `pbr`, `path_traced`, coexisting in
    one scene with correct depth;
  - a deterministic progressive **path tracer** (compute; BVH built on the
    CPU; seeded; fixed sample count for export; denoise optional and
    deterministic if present);
  - lights: directional, point, spot, area and HDRI environment, with
    **light linking** (a light lists the objects it affects) and per-object
    cast/receive shadow flags;
  - cameras: several per scene, fov or focal length, depth of field (focus
    distance, aperture);
  - render a 3D scene to an offscreen target (colour + depth) that Pure2D
    composites as a layer in either blend space;
  - GPU tests for each, including path-tracer determinism (two runs, same
    bytes) and light linking.
- **R2 (Motioner), 3D document surface:** `camera`, `light`, `mesh(source)`
  and `material(albedo, metallic, roughness, emissive, opacity, ...)` nodes
  and values, every parameter keyable; glTF import through `motioner_io`
  (content-hashed, budgeted, reported unsupported features); skeletal
  animation clips sampled by the deterministic evaluator; spec sections.
- **M2 (Motioner), math in MDF:** `math(r"...", size=, display=, color=)`
  as a text-like node; parts addressable like per-character text, so
  existing presets and staggers work on atoms; a `write` reveal preset
  (stroke then fill) in the std library; examples and goldens.
- **A2 (Motioner), prompt 14 phase 3 and phase 4's logic:** the harness
  loop, system prompt, transactions and checkpoints, user tools
  (`ask_user`, plan, approval), budgets. For phase 4, build the panel's
  **view model** in `motioner_agent` (messages, streaming state, tool chips,
  questions, plan card, per-turn diff with accept/reject/undo turn, composer
  state, settings), tested headless, plus the `Command`s it needs. The
  drawing is a UI request.

## Phase P4 — 3D integration, particles, agent end to end

- **R3 (Motioner), 3D in the plan:** 2D and 3D layers interleave in one
  painter order and one export; camera cuts on the timeline; 2.5D (2D
  layers in a camera's space, parallax); effects, masks and adjustment
  layers apply to 3D layers like any layer; preview and `render` give the
  same bytes (path tracer at its export sample count). Goldens: a PBR
  product shot, a mixed-shading scene (one unlit object, one path traced),
  a light-linking scene, a skinned glTF character, a camera cut, a 2.5D
  parallax shot. Close `T-RENDER-0014`.
- **Q1 (engine), GPU particles:** generic deterministic emitters per the P0
  ADR, on `particle_pass`/`compute_pass`: emission shapes, lifetime,
  velocity, gravity, drag, curl noise, size/colour/opacity over life,
  sprite or shape particles, sorting for alpha; the CPU oracle; tests that
  scrubbing equals playing.
- **Q2 (Motioner), particles in MDF:** `particles(count, seed, lifetime,
  ...)` with keyable parameters, overrides and bake; composited with masks
  and effects; goldens and an export test. Then the post-1.0 rigid-body
  spike: an ADR and a task only, no code.
- **A3 (Motioner):** prompt 14 phases 5 and 6 (real E2E runs gated on a key;
  OpenRouter and Gemini as real providers) and `T-AI-0004` (render variants
  on throwaway copies, the approved-export wiring, `export` always behind
  `request_approval`).

## Phase P5 — node graph and debug tools

- **N (Motioner), `T-GRAPH-0001`:** per the P0 ADR, a graph model in
  `motioner_core` (or a new crate if the boundaries say so): build the graph
  from a document, a deterministic auto-layout with stable node positions
  stored as document metadata, graph edits mapped to `Command`s with
  write-through, and round-trip tests (document → graph → edit → MDF →
  graph). The graph view model is tested headless; the canvas is a UI
  request.
- **D1 (engine), prompt 19 P0 to P5:** `ferrous_devtools`, the frame
  debugger with draw-call stepping, the profiler timeline, visual debug
  views, inspectors, capture and replay. Zero cost when off, pinned by
  tests. These are tools, not a performance analysis: build them, test
  them, do not run measurement campaigns with them.
- **D2 (GUIMaker lane), prompt 19's panels** in `guimaker_devtools`, with
  only additive inspection hooks in GUIMaker.

## Phase P6 — Motioner debug tools and the backlog

- **D3:** prompt 19 P6 and P7 (Motioner debug tools, headless debug CLI).
- **T1, `T-AI-0002`:** the code-model data pipeline: generation through the
  real providers (gated on a key), the corpus filter on top of
  `motioner corpus check`, the quality rubric from `D-0040`, dataset
  versioning, and the evaluation harness with the `D-0040` targets. Run it
  on a small sample if a key is present. The training run itself needs the
  user's decision on compute: prepare the configuration and stop there.
- **U1, editor backends** (logic and commands only; drawing is a UI
  request):
  - `T-UI-0011`: render and cache recent-project thumbnails
    (content-hashed, off the UI thread);
  - `T-UI-0007`: path point editing as commands (select, drag, add, remove
    points and Bézier handles), hit testing in canvas space, undo and
    overrides;
  - `T-RIG-0009`: rig mode view models and commands (property groups,
    left/right/both, pose library, clip list, lattice corners, bones,
    weights, aim targets, state-machine graph).
- **G1 (GUIMaker lane):** `T-GUI-0006` (accessibility tree export) and
  `T-GUI-0007` (RTL and IME input), additive and generic.

## Phase P7 — integration, examples, docs, final report

1. Re-run every example through `render` and look at each output. Add
   showcase examples, each with a `.prompt.md`: springs and noise; the
   finishing stack with an adjustment layer; an NLE edit with transitions
   and audio effects; a Manim-style math explainer; a 3D product shot mixing
   shading models; a particles title; a Lottie round trip.
2. If `makensis` is on PATH, build the installer and run its smoke test;
   otherwise report that it needs NSIS installed.
3. Docs: `spec/mdf-v0.md` complete for every new syntax; `docs/std.md`;
   `docs/agent.md` with the user's manual test script (prompt 14 phase 7);
   engine docs and `mkdocs.yml` nav; crate READMEs; `.control/SYSTEM.md`,
   `ROADMAP.md` (phase states), `CONTEXT.md`; every touched task closed with
   evidence through `pctl`.
4. `out/reports/phase21/ui-requests.md` complete and ordered by priority:
   the frontend session works from it next. `perf-todo.md` complete: the
   perf sweep works from it.
5. Final report `out/reports/PHASE-21-FINAL-REPORT.md`, in Spanish: what
   shipped against the `D-0010` 1.0 list item by item, goldens changed with
   reasons, known gaps, what still waits for the frontend session and for
   the perf sweep, and the engine commit range for the reviewer to push and
   pin.
