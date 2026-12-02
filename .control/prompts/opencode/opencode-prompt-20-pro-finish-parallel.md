# opencode prompt 20 — Pro finish, in parallel: sRGB blending by default, spring eases and noise, finishing and colour effects, audio effects, NLE clips and transitions, Lottie and the web player, hygiene and the installer

You are the orchestrator of a long, multi-phase job in two repositories:

- **Motioner** at `C:\Users\jvchi\CARPETAS\Motioner`.
- **FerrousEngine dev clone** at `C:\Users\jvchi\CARPETAS\FerrousEngine`.

The point of this prompt is **speed through parallel subagents**. Most of
the backlog below touches disjoint crates, so each phase runs several lanes
at once and gates once.

## Branches and ownership (read first)

**Branches.**
- Motioner: create `feat/pro-finish` from `origin/feat/guimaker`.
- Engine: create `feat/pro-finish` from `origin/feat/motioner-frontend`.

**Who owns what.** A separate Claude session is building the editor
frontend at the same time, on `feat/guimaker` and
`feat/motioner-frontend`. To avoid conflicts:

- **Do not edit** these paths. They belong to the frontend session:
  - `crates/motioner_ui/**` (Motioner);
  - `crates/guimaker*/**` (engine).
- Anything in the editor UI that a phase needs goes into
  `out/reports/phase20/ui-requests.md` instead. Examples: the graph editor
  drawing spring curves, a mixer panel, NLE clip handles on the timeline,
  effect rows in the inspector. For each request, write:
  - what the UI needs to show or do;
  - the public API you added for it (types, functions, commands);
  - the file and line where that API lives;
  - a test that pins the API.

  The frontend session wires the UI from that list.
- **Commands are not UI.** Editor commands in `crates/motioner_ui/src/command`
  are the one exception to the rule above. If a feature needs a new
  `Command` variant so the CLI, `ctl` and the agent tools can drive it, add
  the variant and its execution. Do not touch panels, widgets, the shell,
  layout or painting.
  - Keep this edit small.
  - List it in `ui-requests.md` under "commands added".

**Engine rules.**
- Every rendering or audio feature is a **generic** FerrousEngine feature:
  no Motioner or MDF names in it.
- Each feature ships with rustdoc, a page in `crates/<crate>/docs` with its
  `mkdocs.yml` nav entry, tests, and an example where it helps.
- Commit in the engine clone on `feat/pro-finish`. **Do not push**: the
  reviewer pushes and bumps Motioner's pin.

**Motioner rules.**
- Never edit `engine\ferrous` in Motioner. To build Motioner against your
  engine work, add a **temporary** path patch, local only, never committed:

  ```toml
  [patch."<engine git url>"]
  ```

  or point the submodule at the dev clone's commit with
  `git -C engine/ferrous fetch <clone> feat/pro-finish && git -C engine/ferrous checkout FETCH_HEAD`,
  then restore it before committing.
- Commit Motioner on `feat/pro-finish`, without the pin bump. The reviewer
  bumps the pin after pushing the engine.

**Quality bar.** Top-tier studio:
- zero duplication, typed errors, no panics on runtime paths;
- every bug fix gets a regression test that fails without the change;
- no warnings;
- deterministic output (the same input renders the same bytes on the same
  backend);
- no BOM and no CRLF in new files.

## Goal

Motioner should look and feel professional out of the box. Six areas:

1. **Blending that designers expect** (P0). Dark shapes on light
   backgrounds currently look eroded and jagged at their edges.
2. **Organic motion** (P1 lane A): springs and noise.
3. **The film finish** (P1 lane B and P2): colour, texture and lens
   effects, plus adjustment layers.
4. **Real audio** (P1 lane C): EQ, compressor and reverb.
5. **Editing video** (P2): NLE clips, cut, trim, ripple, transitions, and
   export with mixed audio.
6. **Reach** (P3): Lottie in and out, a web player, and the installer.

## Gate (every phase)

Run the gate in a **clean worktree**, never in the working copy. Paste the
last line of each command in the phase report.

**Build settings.**
- Use `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`
  and `-j 2`.
- Never run two cargo processes at once.
- **Disk floor:** check C: before every build. Stop below 12 GB and free
  space first: `cargo clean` on worktrees you made, nothing else without
  asking.

**Motioner gate:**
- `cargo fmt -- --check`
- `python scripts/check_boundaries.py`
- `python scripts/check_encoding.py`
- `python -m unittest discover -s scripts/tests`
- `cargo machete crates`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `cargo build --workspace`
- `cargo doc --workspace --no-deps`
- `pctl validate`
- `pctl doc-check-refs`

**Engine gate.** For every crate you touched:
- fmt;
- clippy `-D warnings` with default features and with `--no-default-features`;
- tests;
- `RUSTDOCFLAGS=-D warnings cargo doc --no-deps`;
- the wasm check;
- `cargo machete`;
- the boundary check.

The GUIMaker goldens must stay byte-identical: you do not touch GUIMaker.
If they move, something leaked; find it.

**Goldens.**
- A changed render golden is accepted only after you **look at the new
  image** and write one line per golden in the ledger: what changed and why.
- Never regenerate goldens in bulk to make a gate pass.

## Execution model (parallel subagents)

The same model as prompts 18 and 19.

1. **Main agent, before any edit in a phase:**
   - measure the baseline the phase needs;
   - split the phase into **lanes with disjoint file lists**. The engine
     clone and Motioner are always separate lanes. Two lanes never edit the
     same file. A file both lanes need goes to one lane, and the other lane
     files a cross-lane request;
   - write the lane plan (lane, files, owner, depends on) in
     `out/reports/phase20/ledger.md`.
2. **Subagents.**
   - They only edit: no cargo. `rustfmt <file>` is allowed.
   - Each re-reads its own diff before handing off.
   - Each hand-off note lists the files, the intent, the risks, cross-lane
     requests, and the tests to add or run.
3. **Main agent, after all lanes:**
   1. integrate the cross-lane requests;
   2. run **one** gate in a clean worktree, with a read-only review
      subagent over the whole diff in parallel;
   3. fix what the gate and the review found;
   4. measure;
   5. write the report;
   6. run `cargo clean` on the gate worktree and report the free space.

**Work one phase at a time and STOP after each phase.** Stop with the gate
green and a short report **in Spanish** at
`out/reports/PHASE-20-Pn-REPORT.md`. It must cover:
- what changed, with renders or screenshots under `out/reports/phase20/`;
- the measurements;
- the goldens that changed and why;
- the engine commit range;
- the gate results;
- the `ui-requests.md` entries added;
- the lowest free space on C: during the phase.

The user will reply "continúa con la fase N".

Order:

```
P0 sRGB blending (serial, everything depends on it)
  ─► P0b reviewer findings (a lane inside P1, engine clone)
  ─► P1 parallel: A springs+noise │ B finishing passes (engine) │ C audio effects
                  │ D hygiene (T-DSL-0005, T-RENDER-0004) │ E installer
  ─► P2 parallel: B2 effects in Motioner + adjustment layers │ F NLE clips
                  │ G NLE transitions │ H rig goldens (T-RIG-0016)
  ─► P3 parallel: I Lottie import/export │ J web player (wasm) │ K auto-rig suggestions
  ─► P4 integration, docs, report
```

Tasks:
- **Existing:** `T-DSL-0011`, `T-RENDER-0017`, `T-AUDIO-0003`,
  `T-NLE-0001`, `T-NLE-0002`, `T-DSL-0005`, `T-RENDER-0004`, `T-RIG-0015`,
  `T-RIG-0016`, `T-PUB-0001`. Fill the empty ones (`T-AUDIO-0003`,
  `T-NLE-0002`, `T-PUB-0001`) with context and acceptance criteria in P0,
  through `pctl`.
- **New:** create `T-RENDER-0018` (sRGB blending) with `pctl` in P0.
- `T-RENDER-0014` (3D) is **out of scope**: it needs its own ADR and
  prompt.

---

## Phase P0 — sRGB blending by default (serial)

**Why.** The engine renders in linear light into an sRGB target and blends
premultiplied colour in linear space (`crates/motioner_render/README.md`,
"Colour contract"; D-0028).

That is physically correct, but it is not what a designer expects. An
edge pixel with 50 % coverage of black over white becomes about sRGB 188
instead of 128, so dark shapes on light backgrounds look thin and jagged.

Measured on `examples/rig/mascot_demo.motion`, frame 30, the eyes at the
editor's 57 % zoom: of the edge greys, **646 are above 160 and 202 below
128**. A one-pixel box filter would spread them evenly. Light shapes on dark
backgrounds (`examples/paths.motion`) look fine, which is the signature of
linear blending, not of missing anti-aliasing.

After Effects (default, non-linear), Figma, browsers and SVG renderers all
blend in sRGB. The user decided (2026-12-02):
- **sRGB blending is the default**;
- linear blending stays as a per-composition option.

**What to build.**

1. **ADR `D-0065`** in `.control/decisions/`: blending space. Decide and
   document each of these:
   - **Blending.** The composition setting is
     `comp(..., blend_space="srgb" | "linear")`, default `"srgb"`. It
     covers coverage, alpha, layer composites, masks, effects and every
     blend mode.
   - **Interpolation.** Do keyed colours and gradients interpolate in the
     same space? Recommended: yes, follow `blend_space`. This revises D-0028
     for the `srgb` case. State it, and say what happens to existing
     documents.
   - **Backward compatibility.** Pick one:
     - documents without `blend_space` render in `srgb` (the new default),
       and the changelog says so; or
     - `mdf` version-gates it.

     Recommended: the new default, with a one-line migration note. Existing
     example goldens change once, reviewed.
   - **Precision.** Is 8-bit sRGB enough for layers, or do layers use 16-bit
     targets holding sRGB-encoded values? Measure banding on a dark
     gradient and decide. Recommended: `Rgba16Float` for offscreen layers
     in both spaces.
   - **The editor preview.** The canvas draws into the window's swapchain
     together with the UI. Show how the preview gets the same pixels as
     `render`: offscreen plus a blit, or a gamma-space pipeline variant.
     Measure the cost against the prompt 18 budgets.
2. **Engine.** Implement a generic **blend space** for Pure2D in
   `ferrous_2d` and `ferrous_renderer`:
   - the shape, sprite and text pipelines;
   - the offscreen layers;
   - the effect chain (blur, glow, shadow);
   - masks;
   - every `CompositeMode2d`.

   Requirements:
   - the colour-space conversion is exact (the piecewise sRGB curves);
   - premultiplied alpha stays correct in both spaces;
   - an engine doc page, `crates/ferrous_2d/docs/blend-space.md`, with the
     formulas;
   - GPU tests (pattern: `crates/ferrous_renderer/tests/pure2d_*.rs`) that
     pin both of these:
     - a 50 % coverage edge of black on white reads 128 ± 1 in `srgb`
       space and 188 ± 1 in `linear` space;
     - a 50 % white over black reads the expected value in each space.

   Every blend mode needs a test in both spaces.
3. **Motioner.** In `motioner_core`, `motioner_dsl` and `spec/mdf-v0.md`,
   and in the evaluator and `motioner_render`:
   - parse and write `blend_space`;
   - carry it through the plan;
   - render with it.

   `bake` and write-through keep it. The headless `render` and the editor
   preview must produce the same bytes. Add a test that renders the same
   frame through both paths and compares.
4. **Proof.**
   - Re-render the examples and the mascot, and compare before and after
     side by side in `out/reports/phase20/blend/`.
   - Repeat the histogram measurement above. Expected: the edge greys
     spread evenly.
   - Review and accept the golden changes one by one in the ledger.

---

## Reviewer findings after P0 (2026-12-02) — fix first in P1, as lane P0b

The reviewer pushed engine `019cef9` and pinned it in Motioner `4999c72`.
P0 is correct and well tested. These findings block the P1 gate. Give them
their own lane, **P0b** (engine clone only), next to the other P1 lanes.

1. **No `unsafe` to dodge the borrow checker.** `renderer_core.rs` casts
   `root.view()` and `root.texture()` to raw pointers
   (`&*(root.view() as *const wgpu::TextureView)`) to keep `self` borrowed
   mutably. Restructure without `unsafe`. Options:
   - take the `PresentTarget` out of `self` for the pass and put it back;
   - or split the borrow (pass the root and the pass state as separate
     arguments).

   Add a comment-free, safe version with the same tests passing.
2. **Linear must cost what it cost before.** The Rgba16Float root and the
   full-screen present pass run whenever the adapter supports them, even
   in `BlendSpace2d::Linear`, where the old direct-to-swapchain path is
   byte-identical. That adds 16 MB at 1080p (about 66 MB at 4K) and one
   full-screen pass to every editor frame and every engine app that never
   asked for sRGB.

   Requirements:
   - `Linear` draws straight to the target as before: no root, no present,
     no extra memory.
   - The root is created lazily on the first `Srgb` frame and released
     after a few `Linear` frames, or on resize. Document the rule.
   - Add a test that a `Linear` frame allocates no root.
3. **Evaluate the cheaper sRGB path and measure it.** For `Srgb` blending,
   draw into the swapchain through a **non-sRGB view** of the sRGB surface
   (`view_formats`, e.g. `Bgra8Unorm` over `Bgra8UnormSrgb`). The shaders
   then output sRGB-encoded values, and the fixed-function blender blends
   in gamma space: no root texture and no present pass. Offscreen layers
   can stay Rgba16Float if banding demands it, holding sRGB-encoded values.
   - Implement it when the surface supports the view format, and keep the
     root only as the fallback.
   - Prove byte equality with the root path, or within ±1, using the
     `pure2d_blend_space` tests.
4. **Measure in the editor, not only in export.** Against the prompt 18
   budgets, with `scripts/perf_bench.py` and the frame traces, report
   before and after P0b:
   - editor startup to first frame;
   - idle presents;
   - frame time while playing `examples/hello.motion`;
   - GPU memory at 1080p and 4K.

   **Warn the user before running the startup and idle measurements.**
   Put the numbers in the P1 report.

## Phase P1 — five parallel lanes

### Lane A — `T-DSL-0011`: springs and noise (Motioner: core, eval, dsl, spec)

- `ease=spring(stiffness, damping, mass=1, velocity=0)`. The closed-form
  damped harmonic solution covers the under-, critically and over-damped
  cases.
  - The key's duration stays the user's: the spring is normalised so it
    reaches the target at the end of the key. Say in the spec how the tail
    is handled.
  - Make it deterministic and pin it bit for bit in tests.
  - `bake` writes it back as `spring(...)`.
  - The evaluator samples it like any ease.
- Builtins:
  - `noise(x, y=0, seed=0)`: 2D simplex or Perlin. Choose one, document it,
    and keep it deterministic across platforms. Pure `f64` math, no
    platform intrinsics, pinned values in tests.
  - `fbm(x, y=0, seed=0, octaves=4, lacunarity=2, gain=0.5)`.

  Both are allowed in expressions and in `wiggle`-style keyed motion.
- `spec/mdf-v0.md` gets a section for each, and `docs/std.md` gets
  examples.
- **UI request:** the graph editor must draw the spring curve. Expose the
  sampled curve through the same API the graph editor already uses for
  eases.

### Lane B — `T-RENDER-0017` (engine half): finishing passes

Add generic, documented, tested passes to `ferrous_2d` and
`ferrous_renderer`. They run on the P0 blend space.

| Group | Passes |
|---|---|
| Colour | `levels`, `curves` (per channel, monotone cubic), `hue_saturation`, `exposure`, `white_balance`, `lut` (3D `.cube`; the loader goes in an engine asset crate; tetrahedral interpolation) |
| Texture | `grain` (deterministic per frame seed, size, amount), `noise` |
| Lens | `vignette`, `chromatic_aberration`, `directional_blur`, `radial_blur`, `displacement` (map from another layer) |

For each pass:
- a page in `crates/ferrous_2d/docs/effects.md`;
- a GPU test;
- a cost measurement at 1920×1080.

Passes chain through the existing effect machinery. No allocation per
frame: reuse the scratch pool.

### Lane C — `T-AUDIO-0003`: audio effects (no panel)

Audio lives in `crates/motioner_io/src/audio.rs` and
`crates/motioner_app/src/audio_out.rs`. Survey it first and write the
current mix path in the ledger.

- Effects:
  - `eq`: 3-band, with low and high shelves plus a peak;
  - `compressor`: threshold, ratio, attack, release, makeup, knee;
  - `reverb`: a deterministic algorithmic reverb with room size, damping,
    wet and pre-delay;
  - `gain` and `pan` already exist; keep them.

  All of them are keyable as `<kind>.<param>` channels, like the D-0032
  visual effects.
- **Determinism.** Export renders the same samples as preview, bit for bit,
  for a given input. The DSP runs at the project sample rate, in `f32`, with
  no denormals (flush them).
- **Per-track effect stacks** on audio and video nodes, plus a **master
  bus**. The DSP is generic: it goes in a Motioner crate, or in the engine
  if an engine audio crate exists. Say which, and why.
- Tests: an impulse response for each effect against pinned buffers, and a
  check that export equals preview.
- **UI request:** the mixer panel (per-track faders, meters, effect stack).
  Expose the meters' levels through an API the UI can poll without
  allocating.

### Lane D — hygiene: `T-DSL-0005` and `T-RENDER-0004`

Work through every finding listed in those two task files. For each one:
- **fixed**, with a regression test that fails without the fix; or
- **recorded** as intended behaviour, in `spec/mdf-v0.md` or in rustdoc.

Line numbers drift: re-find each finding. `T-RENDER-0004` items:
- the readback ring must overlap work;
- the hard-edge band;
- font id generations;
- the `--no-default-features` warnings;
- `measure_text_2d` must not allocate.

Some may already be done: check each one and mark it with evidence.

### Lane E — `T-PUB-0001`: installer

Build a Windows installer, MSI via WiX or NSIS. Choose one and record why
in an ADR (`D-0066`).

It includes:
- a portable ZIP;
- the `.motioner` and `.motion` file associations;
- a Start menu entry;
- an uninstaller that keeps user projects;
- a `scripts/package.py` that builds both installers from a release build;
- a smoke test that installs into a temp dir, launches
  `motioner.exe --version` and uninstalls.

Signing is out of scope. Leave a documented hook for it.

---

## Phase P2 — four parallel lanes

### Lane B2 — `T-RENDER-0017` (Motioner half) and adjustment layers

- Every P1 lane B pass becomes a D-0032 effect kind in MDF, with keyable
  `<kind>.<param>` channels, in this chain:
  spec → dsl → eval → plan → `motioner_render`.
- `lut` takes a `.cube` asset through `motioner_io`: content-hashed,
  budgeted, and imported like other assets.
- **Adjustment layers:** `adjustment(effects=[...])`. It applies its effect
  stack to everything below it in painter order, inside its group.
  - Define its interaction with masks, opacity and blend modes in an ADR
    (`D-0067`).
  - Pin it with goldens.
- Goldens: one per effect, plus one adjustment-layer stack. Report the
  render cost per effect.
- **UI request:** effect rows in the inspector for the new kinds, with
  their parameter types and ranges.

### Lane F — `T-NLE-0001`: NLE clips

The document already has audio and video nodes with source, in/out, gain,
start and speed (`motioner_core`, `NodeContent::Audio` and `::Video`).
Extend them; do not build a parallel model.

1. **Clip model.** Clips on **tracks**, with source, in/out, start, speed
   and track index. Every command is undoable: `cut` (split at the
   playhead), `trim` (in or out), `ripple_delete`, `move`, `slip`, `roll`.
   They are editor `Command` variants (see the ownership rule), executed in
   the session and written through to the MDF.
2. **Media.**
   - Metadata through ffmpeg probe: duration, fps, size, audio channels.
   - Thumbnails strips: a cached, content-hashed sequence of small frames
     that the timeline UI can draw.
   - Proxy decode while scrubbing; full quality on pause and on export.
     The `video_cache` and proxy machinery already exist; reuse them.
3. **Composite** the NLE tracks with the 2D scene in one render plan and
   one painter order.
4. **Export** MP4 with the mixed audio track, including the P1 lane C
   effects.
5. Tests:
   - each command round-trips through MDF, undo and redo;
   - export of a two-clip edit matches the expected frames and audio
     samples, using a generated test clip with no external media.
6. **UI request:** clip handles, trim and ripple gestures, thumbnail strips
   and waveforms on the timeline.

### Lane G — `T-NLE-0002`: transitions

- Transitions: crossfade (video and audio), dip to black or white, and
  wipes (linear with angle and softness, radial, clock).
- They are generic engine passes where they are pixel work, keyable, and
  placed between two adjacent clips on one track.
- MDF syntax, in spec → dsl → eval → plan → render.
- Goldens, plus an export test.
- **UI request:** a transition handle on the clip edge.

### Lane H — `T-RIG-0016`: mascot goldens

- Golden frames for a few frames of `examples/rig/mascot_demo.motion`.
- `motioner corpus check` on the example.
- The side-by-side comparison matrix against the HTML controller, at the
  documented tolerance.
- If it is still blocked on the editor resolver (`T-RIG-0014`), check that
  task's state first. Unblock it if it is a small, non-UI change;
  otherwise report the blocker and skip this lane.

---

## Phase P3 — three parallel lanes (`T-RIG-0015`)

`motioner_rig` is the seam. The player reuses it and never re-implements
rig semantics.

### Lane I — Lottie import and export

- **Import** Bodymovin JSON:
  - shape layers, precomps, transforms, trim paths;
  - masks and mattes, mapped to D-0033;
  - text as text nodes where possible;
  - expressions are warned about and dropped, naming the layer.
- **Export** the subset Motioner can represent.
- Unsupported features are reported, never dropped silently, as the SVG
  import does.
- Round-trip tests on a corpus of small Lottie files written by hand under
  `crates/motioner_io/tests/fixtures/lottie/`.

### Lane J — web player

- A wasm player crate that renders a compiled rig or composition in a
  browser canvas, with inputs and events (the rig state machines).
- Use the engine's web path (`ferrous_web`).
- A compiled binary rig format: versioned, with a size budget.
- A demo page, plus a headless test that runs the wasm build.

### Lane K — auto-rig suggestions

Suggest rig parts from part names (eye, pupil, lid, brow, mouth, with the
left and right variants) when an SVG is imported.
- This is a pure function in `motioner_rig`, returning suggestions with a
  confidence.
- Tests on `examples/rig/assets/mascot.svg` and on name variants.
- **UI request:** an "accept suggestions" step in the import flow.

---

## Phase P4 — integration, docs, report

1. Re-run every example through `render`. Look at each output. Update the
   examples that should showcase the new features:
   - one example for springs and noise;
   - one for the finishing stack;
   - one for an NLE edit with transitions;
   - one for audio effects.

   Each example has a `.prompt.md`, like the existing ones.
2. Docs:
   - `spec/mdf-v0.md` complete for every new syntax;
   - `docs/std.md` examples;
   - engine docs and `mkdocs.yml` nav;
   - crate READMEs updated;
   - `.control/SYSTEM.md` and `ROADMAP.md` updated;
   - every touched task moved to done with evidence, through `pctl`.
3. `out/reports/phase20/ui-requests.md` is complete and ordered by
   priority. This is what the frontend session works from next.
4. Final report `out/reports/PHASE-20-FINAL-REPORT.md` in Spanish:
   - what shipped;
   - the measurements;
   - goldens changed, with the reason for each;
   - known gaps;
   - the engine commit range for the reviewer to push and pin.
