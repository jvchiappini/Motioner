# Frontend handoff — the screens, on GUIMaker (Phase 10)

Phase 10 of prompt 15 moved the editor's **controllers** onto GUIMaker and left
the pixels where they were (D-0064, `crates/guimaker/docs/decisions/G-0014.md`
in the engine). The separate Claude frontend session rebuilds the screens on
GUIMaker recipes and components; this page is its starting point.

Phase 10 does not touch the screen geometry. The screens look the same as
before; the "before" captures are listed at the end.

## What Phase 10 moved to GUIMaker

- **Gestures.** Pointer, press, drag-threshold and double-click state is
  GUIMaker's `input::gesture::GestureRecognizer`, fed by the raw input and an
  injected clock. Motioner injects its own `GestureConfig` so behaviour does not
  change: a **420 ms** multi-click window and a **3 px** click slop. Moving to
  GUIMaker's defaults (500 ms / 4 px) is a later design decision, not part of
  Phase 10.
- **Text editing.** `motioner_ui/src/text_field.rs` is a thin view adapter over
  GUIMaker's `input::text_editor::TextEditor`; `text_edit.rs` is gone. The
  editor engine is GUIMaker's, so fields now delete by grapheme and could use
  word jumps and undo when their callers expose them.
- **Theme.** `motioner_ui/src/theme.rs` builds a `guimaker::theme::Theme` for the
  structure (compact density, the spacing and radii tokens, motion) and fills
  its roles with the exact D-0021 colours, so the goldens stay identical. The
  D-0021 ramp steps with no GUIMaker role (the disabled step, the keyframe
  yellow, pure black/white tints) stay in `theme.rs` as Motioner-specific seeds.
- **Canvas picking.** Selection goes through `ferrous_2d::picking` (Phase 4B):
  affine transforms, rotation, path fill, stroke tolerance, text bounds, z-order
  and opacity, in `motioner_ui/src/bounds.rs:210`. What a pick *means* (select a
  layer, drag a gizmo handle) stays in Motioner.

## The rule for the frontend session

Build every screen with GUIMaker **recipes and components**, never with
absolute positions. Start from the closest recipe, replace the hand-placed
rectangles with `column`/`row`/`grid`/`scroll`/`split` and tokens, and let the
design lint (Phase 8) name what is wrong. Use `ui.inspect()` and `ui.explain()`
before guessing.

## Screens and the components to use

| Screen | Start from | Components |
|---|---|---|
| Launcher / start | `recipe::start_screen`, `recipes` launcher | `column`, `row`, `card`, `list_row`, `text_field`, `button`, `content_column` |
| New project dialog | `recipes::new_item_dialog` | `dialog`, `form_row`, `text_field`, `number_field`, `button` |
| Editor app shell | `recipes::editor_shell` | `app_shell`, `toolbar`, `sidebar`, `nav_item`, `status_bar`, `split` |
| Menus, context menus | `components::menu` | `menu`, submenu overlay, `kbd`, `separator` |
| Dialogs, confirmations | `components::dialog` | `dialog`, `button`, backdrop blur |
| Tooltips, popovers | `components::tooltip`, `popover` | overlay solver (Phase 8B) |
| Toasts | `recipes::toasts_after_action` | `toast` stack |
| Inspector forms | forms built from `form_row` | `form_row`, `number_field`, `select`, `switch`, `section` |
| Layer and asset lists | `list`, `list_item` | `list`, `list_item`, `thumbnail`, `empty_state`, `avatar` |
| Timeline rows | Motioner-specific | `table` tracks + `list_item` for the chrome; the timeline itself stays in Motioner |
| Code panel | `text` / multi-line text | `text` with `Mono`, `scroll`, line numbers |

## What is still hand-placed (and where)

- ~~`motioner_ui/src/layout.rs` — `Layout::compute`~~ — **done (T-GUI-0002
  step 2)**: `shell::view` is the editor's app shell on GUIMaker (top bar,
  layers / canvas / inspector row, full-width timeline, status bar, dividers;
  the dragged panel sizes are `SizeSpec::Resized`). `Layout::from_shell` reads
  the shell's keyed areas and controls back; the panel bodies, the timeline's
  inner strips and the hit enum are still Motioner's until step 3.
- ~~Top bar, status bar and left panel header clicks through `Layout::hit`~~
  — **done (T-GUI-0002 step 3a/3b)**: every control of the top bar, the
  status bar and the left panel header (Layers / Assets tabs, filter, shy,
  Add Layer, Import, list / grid, Remove unused) is a GUIMaker component that
  emits a `shell::ShellMsg`; a press over one is consumed by
  `GuiSurface::control_at` (committing the field being typed in) and the
  message arrives on release (`PreviewApp::on_shell`). The File, View and Add
  Layer menus are `components::menu` anchored under their buttons and drawn
  after the Painter (`GuiSurface::draw_overlays`).
- ~~`motioner_ui/src/start.rs` — `StartLayout::compute`~~ — **done
  (T-GUI-0002 step 1)**: the start screen and the New project dialog are a
  GUIMaker view (`start::view`) hosted by `gui::GuiSurface`; no position or
  size is named in `start.rs`.
- `motioner_ui/src/paint.rs:498` — the immediate `Painter` every panel draws
  with. It stays until the screens are GUIMaker trees.
- `motioner_ui/src/panels/*.rs` — one hand-drawn `draw` per panel
  (`panels/timeline.rs:408`, `panels/inspector.rs:147`, `panels/layers.rs:14`,
  and the rest).
- `motioner_ui/src/app/pointer.rs:258` — `hover_at` orders the chrome before the
  canvas; the canvas is only the fallback in `layout.rs`.
- `motioner_ui/src/bounds.rs:210` — canvas picking through the engine.

## Library gaps for these screens (size estimates)

- Adopt `app_shell` for the editor chrome — **M**. The recipe exists; the
  timeline and canvas slots need a real view tree first.
- A reusable timeline-row component — **L**. The timeline is domain-specific
  and stays in Motioner; only its chrome (headers, rows, scrollbar) should move.
- The graph editor — **L**. Stays in Motioner.
- A `canvas` element wired into the tree — **M**. The contract (reserved rect,
  local-coordinate gestures, engine picking, no widget hit testing) is in place;
  the literal `Element::canvas()` waits for the editor to be a GUIMaker tree.
- Inspector `form_row` alignment — **S** (the component exists and aligns the
  label column by layout).
- Multi-line text editing for the code panel — **S/M** (GUIMaker's
  `TextEditor` has a multi-line mode; the panel needs line numbers and a
  monospace run).

## Known bugs (fixed in T-GUI-0002 step 1)

- **Clicking a form field closes the dialog.** `StartScreen::action_at` returns
  `StartAction::Cancel` for a click inside a field (`start.rs:368-371`). A field
  click should focus the field.
- **The New project card is transparent.** The card draws no surface behind its
  content.
- **Labels overlap the fields.** The label and field columns are computed
  independently and share the same y range at 1280×720.
- **The Create button is clipped.** The bottom action row extends past the
  card's rounded corner at 1280×720.

Reference: `out/ui/p15-00-before-start.png` and
`out/ui/p15-00-before-newproject.png` are the pre-layout captures; the Phase 10
captures are `out/ui/p15-10-now-start-*.png` and
`out/ui/p15-10-now-editor-*.png` (1280×800 and 1920×1080, scale 1 and 1.5).

The four bugs went away with the old layout code: a field click focuses the
field (Tab/Shift+Tab cycle), the card is an opaque surface, `form_row` puts
each label beside its field, and the dialog fits a short window and scrolls
its body. Tests cover each one (`start.rs`), plus two sweeps: the design lint
over 7 window sizes x 4 scales x 3 data loads, and a click on the centre of
every interactive node must hit that node (or a child drawn over it).
Captures: `out/ui/t-gui-0002-{start,newproject}-*.png`.

## Engine findings from step 1 (fixed in FerrousEngine `feat/motioner-frontend`)

- **Resize mixed two layouts.** GUIMaker's per-node paint cache ignored the
  node's rect and resolved style; it now hashes both.
- **Text behind a dialog, toast or menu drew over it.** Each later stack layer
  and each in-window anchored overlay opens a paint layer.
- **The frosted card was see-through.** The engine's GUI blur reads the scene
  before the GUI pass; `GuiMakerRenderer::set_opaque_backdrops` (Motioner sets
  it) paints those cards solid.
- **Clicks reached the parent.** `ferrous_core::spatial`'s last-hit cache kept
  answering the cached node inside its box even over a child drawn above it
  (a row's Remove button, a dialog field). The cache now tracks the boxes
  above the hit.
- **1–2 px overflow at fractional scales.** Taffy rounded to logical pixels and
  GUIMaker snapped to physical ones; only the physical snap runs now, and text
  boxes round up to 1/8 px steps (exact `f32` sums for wrapping rows).
- **Icons.** Phosphor (regular, MIT) replaces the hand-drawn set; icons are
  fitted through their `viewBox` (never stretched) and tessellated once per
  size with an anti-aliasing fringe (the GUI pass has no MSAA).
- Measured on the start screen (253 nodes, release): pointer-move hit
  prediction 18 ns, hover + repaint 46 µs, click + repaint 85 µs, wheel +
  repaint 82 µs, idle repaint 34 µs.

## Engine findings from step 3 (FerrousEngine `feat/motioner-frontend`)

- **Fixed: `Fill` rows in a content-sized menu kept their own width**
  (`4378e96`). `Fill` on a flow parent's cross axis was `100%`, which taffy
  resolves as `auto` inside a `Hug` parent (an anchored menu), so the hover
  backgrounds ended at ragged edges and the near-miss lint fired. It is now a
  stretch. Goldens `menu` and `layer-stack` (submenu shortcut inset) updated.
- **Fixed: a click on a menu row reached the node under it** (`5151e9d`).
  The hit index ordered an anchored overlay by its place in the pre-order, so
  a later sibling (the editor's panel slot beside the File button) won. The
  anchored subtrees are now in front, nested ones above their parent.
- **Open: a text field's placeholder does not shrink.** In a field narrower
  than its placeholder the text overflows (lint `Overflow`). The layers
  filter uses the short "Filter" until `TextFieldModel` ellipsizes it.
- **Open: tooltips.** The shell's icon buttons show GUIMaker's tooltip (the
  `icon_button` label); the old Motioner tooltips also showed the shortcut
  (`G` for safe areas, `F` for zoom fit). The transport, timeline and
  inspector tooltips are still Motioner's.
- **Fixed: a long toast overflowed** (`ef70d30`). The toast's copy kept its
  one-line width as its minimum, so a long title left the toast and squeezed
  the dismiss button to 12 px. The title now wraps; goldens unchanged.
- **Motioner finding: toasts were never shown.** Seven code paths (bake
  summary, write-through failure, import, remove, place, remove unused,
  restore, host errors) set `PreviewApp::toast`, but nothing drew it, even
  before step 2. Step 3c shows them with `toast_stack` (bottom right, above
  the status bar, 5 s or dismiss; failures in the danger tone).
- `GuiSurface` draws two kinds of layer after the Painter: anchored overlays
  and the later layers of a root `stack` (the shell's root is
  `stack[shell, toast layer]`). An inner stack stays in the base.
- The GUI pass's SVG vertex buffer grew from 112 KiB to 224 KiB with the
  header icons (memory report); everything else is unchanged.

## Theme and motion notes

- The screens should move onto GUIMaker's semantic colour roles. Until then,
  Motioner's `Theme` reads a GUIMaker `Theme` whose roles carry the exact D-0021
  values; the extra ramp steps stay Motioner-specific.
- The 90 ms hover, press and focus-ring transitions are part of the design
  (G-0014), not waste. A reduced-motion setting is an accessibility feature, not
  a performance switch.
