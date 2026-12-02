//! The inspector on `GUIMaker` (T-GUI-0002 step 3d).
//!
//! [`view`] turns the editor's [`inspect::Model`] into a `GUIMaker` tree: the
//! "Properties" bar, then a scrolling column with the layer header, the
//! section titles and one row per property (key cell, label, value). Nothing
//! here names a position; every size is a token.
//!
//! The controls are interactive (`GUIMaker` draws their hover and press) but
//! carry no message: Motioner keeps the gestures a person relies on (drag a
//! number to scrub it, click to type, the stopwatch, the key diamond, the
//! tiles), so [`read_layout`] reads every keyed control's rectangle back into
//! the [`inspect::Layout`] the editor's hit testing, presses, drags and
//! tooltips already use. The scroll offset stays Motioner's (the `scroll`
//! command, the wheel, reveal on selection); the host applies it to the
//! scroll node before each paint.

use std::rc::Rc;

use guimaker::prelude::{
    icon_box, label_text, text, Align, ColorRole, Columns, ControlSize, Element, Icon, Justify,
    Key, Radius, ScrollAxes, SizeSpec, Spacing, StateSpec, Tone, TypeRole, Ui,
};
use guimaker::text::Ellipsis;

use crate::inspect::{self, Editing, FieldTarget, Item, Model, Row, RowValue};
use crate::layout::Rect;
use crate::shell::ShellMsg;

/// Everything the inspector shows besides the model's rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InspectorState {
    /// The selection's rows (shared with the editor, never cloned per frame).
    pub model: Rc<Model>,
    /// The field being typed into, if any.
    pub editing: Option<Editing>,
    /// The field whose last commit did not parse.
    pub field_error: Option<FieldTarget>,
    /// The identity was just copied ("Copied" on the button).
    pub copied: bool,
    /// The selected layer's kind icon, for the header tile.
    pub kind_icon: Option<Icon>,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            model: Rc::new(Model {
                header: None,
                rows: Vec::new(),
            }),
            editing: None,
            field_error: None,
            copied: false,
            kind_icon: None,
        }
    }
}

/// The key of the inspector's scroll node; the host sets its offset.
pub(crate) const BODY_KEY: &str = "inspector_body";

/// What a keyed node is, in the top byte of its [`Key::Id`].
mod tag {
    pub const ROW: u64 = 1;
    pub const FIELD: u64 = 2;
    pub const SEGMENT: u64 = 3;
    pub const STOPWATCH: u64 = 4;
    pub const DIAMOND: u64 = 5;
    pub const LABEL: u64 = 6;
    pub const SECTION: u64 = 7;
    pub const HEADER: u64 = 8;
    pub const COPY: u64 = 9;
    pub const CONTENT: u64 = 10;
}

/// Marks the ids as the inspector's, so no other `Key::Id` can match.
const SPACE: u64 = 0x1D << 48;

fn id(tag: u64, row: usize, sub: usize) -> u64 {
    (tag << 56) | SPACE | ((row as u64 & 0xFFFF_FFFF) << 16) | (sub as u64 & 0xFFFF)
}

/// `(tag, row, sub)` of an inspector id.
fn decode(id: u64) -> Option<(u64, usize, usize)> {
    if id & (0xFF << 48) != SPACE {
        return None;
    }
    let row = usize::try_from((id >> 16) & 0xFFFF_FFFF).ok()?;
    let sub = usize::try_from(id & 0xFFFF).ok()?;
    Some((id >> 56, row, sub))
}

/// The inspector panel: the "Properties" bar over the scrolling body.
#[must_use]
pub(crate) fn view(state: &InspectorState) -> Element<ShellMsg> {
    let bar = Element::row()
        .key("inspector_header")
        .align(Align::Center)
        .pad_x(Spacing::S3)
        .min_height(Spacing::S10)
        .child(
            label_text::<ShellMsg>(
                "PROPERTIES",
                TypeRole::Caption,
                StateSpec::tone(Tone::Muted),
            )
            .lines(1),
        );
    let mut content = Element::column()
        .key_id(id(tag::CONTENT, 0, 0))
        .align(Align::Stretch)
        .width(SizeSpec::Fill)
        .pad_x(Spacing::S3)
        .pad_y(Spacing::S3);
    if let Some(header) = &state.model.header {
        content = content.child(header_block(header, state));
    }
    if state.model.header.is_none() && state.model.rows.is_empty() {
        content = content.child(
            label_text::<ShellMsg>(
                "Nothing to inspect",
                TypeRole::Body,
                StateSpec::tone(Tone::Faint),
            )
            .lines(1),
        );
    }
    let mut section = "";
    for (index, row) in state.model.rows.iter().enumerate() {
        if row.section != section {
            section = row.section;
            content = content.child(section_title(section, index));
        }
        content = content.child(row_element(index, row, state));
    }
    let body = Element::scroll(ScrollAxes::Vertical)
        .key(BODY_KEY)
        .width(SizeSpec::Fill)
        .grow()
        .min_height(Spacing::S0)
        .child(content);
    Element::column()
        .key("inspector")
        .align(Align::Stretch)
        .child(bar)
        .child(Element::divider())
        .child(body)
}

fn section_title(title: &str, first_row: usize) -> Element<ShellMsg> {
    Element::row()
        .key_id(id(tag::SECTION, first_row, 0))
        .align(Align::Center)
        .pad_y(Spacing::S2)
        .child(
            label_text::<ShellMsg>(
                title.to_uppercase(),
                TypeRole::Caption,
                StateSpec::tone(Tone::Muted),
            )
            .lines(1),
        )
}

/// The selected layer: a kind tile, the name, the kind and the identity with
/// its Copy button.
fn header_block(header: &inspect::Header, state: &InspectorState) -> Element<ShellMsg> {
    let mut tile = Element::row()
        .width(SizeSpec::Token(Spacing::S8))
        .height(SizeSpec::Token(Spacing::S8))
        .align(Align::Center)
        .justify(Justify::Center)
        .radius(Radius::Md)
        .bg(ColorRole::SurfaceRaised);
    if let Some(icon) = state.kind_icon {
        tile = tile.child(icon_box::<ShellMsg>(
            icon,
            ControlSize::Md,
            StateSpec::tone(Tone::Accent),
        ));
    }
    let identity = if header.explicit {
        format!("id {}", header.identity)
    } else {
        format!("key {}", header.identity)
    };
    let copy = tile_element(
        id(tag::COPY, 0, 0),
        Element::row().child(
            label_text::<ShellMsg>(
                if state.copied { "Copied" } else { "Copy" },
                TypeRole::Caption,
                StateSpec::tone(Tone::Muted),
            )
            .lines(1),
        ),
        false,
    )
    .width(SizeSpec::Hug)
    .pad_x(Spacing::S2)
    .tooltip("Copy the identity to the clipboard");
    let id_row = Element::row()
        .align(Align::Center)
        .gap(Spacing::S2)
        .child(
            label_text::<ShellMsg>(
                identity.as_str(),
                TypeRole::Caption,
                StateSpec::tone(Tone::Faint),
            )
            .lines(1)
            .ellipsis(Ellipsis::End)
            .grow()
            .min_width(Spacing::S0),
        )
        .child(copy);
    let words = Element::column()
        .gap(Spacing::S1)
        .grow()
        .min_width(Spacing::S0)
        .child(
            label_text::<ShellMsg>(
                header.name.as_str(),
                TypeRole::BodyStrong,
                StateSpec::tone(Tone::Default),
            )
            .lines(1)
            .ellipsis(Ellipsis::End),
        )
        .child(
            label_text::<ShellMsg>(header.kind, TypeRole::Caption, StateSpec::tone(Tone::Muted))
                .lines(1),
        )
        .child(id_row);
    Element::row()
        .key_id(id(tag::HEADER, 0, 0))
        .align(Align::Start)
        .gap(Spacing::S3)
        .pad_y(Spacing::S2)
        .child(tile)
        .child(words)
}

/// One property row: the key cell, the label and the value; the ease and
/// blend grids sit under their row's line.
fn row_element(index: usize, row: &Row, state: &InspectorState) -> Element<ShellMsg> {
    let label = label_text::<ShellMsg>(
        row.label.as_str(),
        TypeRole::Body,
        StateSpec::tone(Tone::Muted),
    )
    .key_id(id(tag::LABEL, index, 0))
    .lines(1)
    .ellipsis(Ellipsis::End)
    // A share of the row, not a fixed column: a narrow inspector keeps room
    // for the value and ellipsizes the long labels instead.
    .width(SizeSpec::Fraction(0.36))
    .min_width(Spacing::S0)
    // Every label keeps its share, so the values start at one x; the value
    // ellipsizes instead.
    .shrink(0.0);
    let mut line = Element::row()
        .align(Align::Center)
        .gap(Spacing::S2)
        .min_height(Spacing::S8)
        .child(key_cell(index, row))
        .child(label);
    let mut column = Element::column()
        .key_id(id(tag::ROW, index, 0))
        .align(Align::Stretch);
    match &row.value {
        RowValue::Ease { current } => {
            column = column.child(line).child(ease_grid(index, *current));
        }
        RowValue::Blend { mode, .. } => {
            column = column.child(line).child(blend_grid(index, *mode));
        }
        value => {
            line = line.child(inline_value(index, value, state));
            column = column.child(line);
        }
    }
    column
}

/// The stopwatch and the key diamond of a channel row; an empty cell of the
/// same width otherwise, so every label starts at one x.
fn key_cell(index: usize, row: &Row) -> Element<ShellMsg> {
    let mut cell = Element::row()
        .align(Align::Center)
        .width(SizeSpec::Token(Spacing::S12))
        .shrink(0.0);
    let Some(channel) = &row.channel else {
        return cell;
    };
    let tone = if channel.keyed {
        Tone::Accent
    } else {
        Tone::Faint
    };
    cell = cell.child(
        ghost_spec(tone).apply(
            Element::row()
                .key_id(id(tag::STOPWATCH, index, 0))
                .interactive()
                .tooltip("Animate this property")
                .radius(Radius::Sm)
                .width(SizeSpec::Token(Spacing::S6))
                .height(SizeSpec::Token(Spacing::S6))
                .align(Align::Center)
                .justify(Justify::Center)
                .child(icon_box::<ShellMsg>(
                    Icon::Stopwatch,
                    ControlSize::Sm,
                    StateSpec::tone(tone),
                )),
        ),
    );
    if channel.keyed {
        cell = cell.child(diamond(index, channel.on_key));
    }
    cell
}

/// A key diamond: outlined between keys, filled on one.
fn diamond(index: usize, on_key: bool) -> Element<ShellMsg> {
    let outline = [
        glam_point(0.5, 0.0),
        glam_point(1.0, 0.5),
        glam_point(0.5, 1.0),
        glam_point(0.0, 0.5),
        glam_point(0.5, 0.0),
    ];
    let shape = if on_key {
        // A thick stroke around a smaller diamond reads as a filled one.
        Element::path(
            [
                glam_point(0.5, 0.25),
                glam_point(0.75, 0.5),
                glam_point(0.5, 0.75),
                glam_point(0.25, 0.5),
                glam_point(0.5, 0.25),
            ]
            .to_vec(),
        )
        .stroke_width(Spacing::S1)
    } else {
        Element::path(outline.to_vec())
    };
    ghost_spec(Tone::Warning).apply(
        Element::row()
            .key_id(id(tag::DIAMOND, index, 0))
            .interactive()
            .tooltip("Add or remove a key at the playhead")
            .radius(Radius::Sm)
            .width(SizeSpec::Token(Spacing::S6))
            .height(SizeSpec::Token(Spacing::S6))
            .align(Align::Center)
            .justify(Justify::Center)
            .child(
                shape
                    .width(SizeSpec::Token(Spacing::S3))
                    .height(SizeSpec::Token(Spacing::S3))
                    .tone(Tone::Warning),
            ),
    )
}

fn glam_point(x: f32, y: f32) -> ferrous_core::glam::Vec2 {
    ferrous_core::glam::Vec2::new(x, y)
}

/// The value of a one-line row.
fn inline_value(index: usize, value: &RowValue, state: &InspectorState) -> Element<ShellMsg> {
    // Tiles that no longer fit side by side continue on a second line.
    let area = Element::row()
        .align(Align::Center)
        .gap(Spacing::S1)
        .width(SizeSpec::Fill)
        .min_width(Spacing::S0)
        .flow_wrap();
    match value {
        RowValue::Pair { left, right } => area
            .child(number_field(index, 0, left, state))
            .child(number_field(index, 1, right, state)),
        RowValue::Single(field) => area.child(number_field(index, 0, field, state)),
        RowValue::Color {
            target,
            color,
            text: hex,
        } => area.child(color_field(index, *target, *color, hex, state)),
        RowValue::Text {
            target,
            text: value,
        } => area.child(text_field(index, *target, value, state)),
        RowValue::ReadOnly(value) => area.child(read_only(index, value)),
        RowValue::Align { align, .. } => {
            let active = match align {
                motioner_core::TextAlign::Left => 0,
                motioner_core::TextAlign::Center => 1,
                motioner_core::TextAlign::Right => 2,
            };
            labelled_tiles(area, index, &["Left", "Centre", "Right"], Some(active))
        }
        RowValue::EffectOps { .. } => labelled_tiles(area, index, &["Up", "Down", "Remove"], None),
        RowValue::EffectAdd => {
            let mut area = area;
            for (segment, (icon, name)) in [
                (Icon::Shadow, "Drop shadow"),
                (Icon::Blur, "Blur"),
                (Icon::Glow, "Glow"),
            ]
            .into_iter()
            .enumerate()
            {
                area = area.child(
                    tile_element(
                        id(tag::SEGMENT, index, segment),
                        Element::row().child(icon_box::<ShellMsg>(
                            icon,
                            ControlSize::Sm,
                            StateSpec::tone(Tone::Muted),
                        )),
                        false,
                    )
                    .tooltip(name),
                );
            }
            area
        }
        RowValue::TextAnimAdd => labelled_tiles(area, index, &["Fade", "Rise", "Colour"], None),
        RowValue::TextAnimRemove { .. } => labelled_tiles(area, index, &["Remove"], None),
        RowValue::MaskSource { current, .. } => {
            let label = current.as_deref().unwrap_or("Pick source");
            labelled_tiles(area, index, &[label], None)
        }
        RowValue::Cycle { current, .. } => labelled_tiles(area, index, &[current.as_str()], None),
        RowValue::Toggle { on, .. } => {
            labelled_tiles(area, index, &["Off", "On"], Some(usize::from(*on)))
        }
        RowValue::MaskMode { mode, .. } => {
            let active = match mode {
                motioner_core::MaskMode::Alpha => 0,
                motioner_core::MaskMode::Luma => 1,
            };
            labelled_tiles(area, index, &["Alpha", "Luma"], Some(active))
        }
        RowValue::MaskInvert { invert, .. } => labelled_tiles(
            area,
            index,
            &["Off", "On", "Clear"],
            Some(usize::from(*invert)),
        ),
        RowValue::Ease { .. } | RowValue::Blend { .. } => area,
    }
}

fn labelled_tiles(
    mut area: Element<ShellMsg>,
    index: usize,
    labels: &[&str],
    active: Option<usize>,
) -> Element<ShellMsg> {
    // A lone tile (a layer name, a cycled value) ellipsizes; a group keeps
    // every label whole and wraps to a second line instead.
    let shrink = labels.len() == 1;
    for (segment, label) in labels.iter().enumerate() {
        let selected = active == Some(segment);
        let mut text = label_text::<ShellMsg>(
            *label,
            TypeRole::Caption,
            StateSpec::tone(if selected { Tone::Default } else { Tone::Muted }),
        )
        .lines(1);
        let mut body = Element::row();
        if shrink {
            text = text.ellipsis(Ellipsis::End).min_width(Spacing::S0);
            body = body.min_width(Spacing::S0);
        }
        area = area.child(tile_element(
            id(tag::SEGMENT, index, segment),
            body.child(text),
            selected,
        ));
    }
    area
}

/// A tile: a centred child on a raised surface that highlights on hover and
/// shows the accent while `selected`.
fn tile_element(key: u64, child: Element<ShellMsg>, selected: bool) -> Element<ShellMsg> {
    tile_spec()
        .apply(
            Element::row()
                .key_id(key)
                .interactive()
                .align(Align::Center)
                .justify(Justify::Center)
                .width(SizeSpec::Fill)
                .min_width(Spacing::S6)
                .min_height(Spacing::S8)
                .pad_x(Spacing::S1)
                .radius(Radius::Sm),
        )
        .selected(selected)
        .child(child)
}

/// The ease of the selected keys: one tile per ease with its curve.
fn ease_grid(index: usize, current: Option<motioner_core::Ease>) -> Element<ShellMsg> {
    let mut grid = Element::grid(Columns::Fixed(3))
        .gap(Spacing::S1)
        .width(SizeSpec::Fill)
        .pad_y(Spacing::S1);
    for (segment, (ease, name)) in motioner_core::Ease::ALL.into_iter().enumerate() {
        let selected = current == Some(ease);
        let tone = if selected { Tone::Accent } else { Tone::Muted };
        let curve = Element::path(ease_points(ease))
            .width(SizeSpec::Fill)
            .height(SizeSpec::Token(Spacing::S6))
            .tone(tone);
        let body = Element::column()
            .align(Align::Stretch)
            .gap(Spacing::S1)
            .width(SizeSpec::Fill)
            .min_width(Spacing::S0)
            .pad_y(Spacing::S1)
            .child(curve)
            // Centred in a full-width row, so its box shares the curve's edges.
            .child(
                Element::row()
                    .width(SizeSpec::Fill)
                    .justify(Justify::Center)
                    .min_width(Spacing::S0)
                    .child(
                        label_text::<ShellMsg>(
                            ease_label(ease),
                            TypeRole::Caption,
                            StateSpec::tone(if selected { Tone::Default } else { Tone::Muted }),
                        )
                        .lines(1)
                        .ellipsis(Ellipsis::End)
                        .min_width(Spacing::S0),
                    ),
            );
        grid = grid
            .child(tile_element(id(tag::SEGMENT, index, segment), body, selected).tooltip(name));
    }
    grid
}

/// The blend modes, four tiles per row.
fn blend_grid(index: usize, current: motioner_core::BlendMode) -> Element<ShellMsg> {
    // A narrow inspector ellipsizes the names; the tooltip has them whole.
    let mut grid = Element::grid(Columns::Fixed(4))
        .gap(Spacing::S1)
        .width(SizeSpec::Fill)
        .pad_y(Spacing::S1);
    for (segment, mode) in motioner_core::BlendMode::ALL.into_iter().enumerate() {
        let selected = current == mode;
        grid = grid.child(
            tile_element(
                id(tag::SEGMENT, index, segment),
                Element::row().min_width(Spacing::S0).child(
                    label_text::<ShellMsg>(
                        inspect::BLEND_LABELS[segment],
                        TypeRole::Caption,
                        StateSpec::tone(if selected { Tone::Default } else { Tone::Muted }),
                    )
                    .lines(1)
                    .ellipsis(Ellipsis::End)
                    .min_width(Spacing::S0),
                ),
                selected,
            )
            .tooltip(inspect::BLEND_LABELS[segment]),
        );
    }
    grid
}

/// The progress-over-time curve of `ease`, normalised to the node (y down),
/// with room for the back eases' overshoot at both ends.
fn ease_points(ease: motioner_core::Ease) -> Vec<ferrous_core::glam::Vec2> {
    const STEPS: u16 = 24;
    (0..=STEPS)
        .map(|step| {
            let progress = f64::from(step) / f64::from(STEPS);
            let value = motioner_eval::ease(ease, progress) as f32;
            glam_point(progress as f32, 0.88 - 0.76 * value)
        })
        .collect()
}

/// A short display name for an ease tile.
fn ease_label(ease: motioner_core::Ease) -> &'static str {
    use motioner_core::Ease;
    match ease {
        Ease::Linear => "Linear",
        Ease::QuadIn => "Quad in",
        Ease::QuadOut => "Quad out",
        Ease::QuadInOut => "Quad in-out",
        Ease::CubicIn => "Cubic in",
        Ease::CubicOut => "Cubic out",
        Ease::CubicInOut => "Cubic in-out",
        Ease::BackIn => "Back in",
        Ease::BackOut => "Back out",
        Ease::Hold => "Hold",
        Ease::ElasticOut => "Elastic out",
        Ease::BounceOut => "Bounce out",
        Ease::ExpoInOut => "Expo in-out",
        Ease::SineInOut => "Sine in-out",
        Ease::Bezier(_) => "Bezier",
        Ease::Spring(_) => "Spring",
    }
}

/// A field surface: sunken, the accent outline while typing, the danger
/// outline after a value that did not parse.
fn field_box(key: u64, editing: bool, invalid: bool) -> Element<ShellMsg> {
    let mut field = field_spec()
        .apply(
            Element::row()
                .key_id(key)
                .interactive()
                .align(Align::Center)
                .gap(Spacing::S1)
                .pad_x(Spacing::S2)
                .min_height(Spacing::S8)
                .width(SizeSpec::Fill)
                .min_width(Spacing::S0)
                .radius(Radius::Sm),
        )
        .selected(editing);
    if editing {
        field = field.border(ColorRole::Accent);
    } else if invalid {
        field = field.border(ColorRole::Danger);
    }
    field
}

fn editing_for(state: &InspectorState, target: FieldTarget) -> Option<&Editing> {
    state
        .editing
        .as_ref()
        .filter(|editing| editing.target == target)
}

fn number_field(
    index: usize,
    sub: usize,
    field: &inspect::Field,
    state: &InspectorState,
) -> Element<ShellMsg> {
    let editing = editing_for(state, field.target);
    let mut surface = field_box(
        id(tag::FIELD, index, sub),
        editing.is_some(),
        editing.is_some_and(|e| e.invalid),
    );
    if !field.label.is_empty() {
        surface = surface.child(
            label_text::<ShellMsg>(
                field.label.as_str(),
                TypeRole::Caption,
                StateSpec::tone(Tone::Faint),
            )
            .lines(1),
        );
    }
    if let Some(editing) = editing {
        return surface.child(editing.editor.editing_text(TypeRole::Body).grow());
    }
    let tone = if state.field_error == Some(field.target) {
        Tone::Danger
    } else {
        Tone::Default
    };
    surface = surface.child(
        label_text::<ShellMsg>(field.text.as_str(), TypeRole::Body, StateSpec::tone(tone))
            .lines(1)
            .ellipsis(Ellipsis::End)
            .grow()
            .min_width(Spacing::S0),
    );
    if !field.suffix.is_empty() {
        surface = surface.child(
            label_text::<ShellMsg>(
                field.suffix,
                TypeRole::Caption,
                StateSpec::tone(Tone::Faint),
            )
            .lines(1),
        );
    }
    surface
}

fn color_field(
    index: usize,
    target: FieldTarget,
    color: motioner_core::Color,
    hex: &str,
    state: &InspectorState,
) -> Element<ShellMsg> {
    let editing = editing_for(state, target);
    let surface = field_box(
        id(tag::FIELD, index, 0),
        editing.is_some(),
        editing.is_some_and(|e| e.invalid),
    );
    if let Some(editing) = editing {
        return surface.child(editing.editor.editing_text(TypeRole::Body).grow());
    }
    let [red, green, blue, alpha] = motioner_render::linear_rgba(color, 1.0);
    let swatch = Element::row()
        .width(SizeSpec::Token(Spacing::S3))
        .height(SizeSpec::Token(Spacing::S3))
        .radius(Radius::Xs)
        .border(ColorRole::Border)
        .data_fill(guimaker::theme::Color::lineara(red, green, blue, alpha));
    surface.child(swatch).child(
        label_text::<ShellMsg>(hex, TypeRole::Body, StateSpec::tone(Tone::Default))
            .lines(1)
            .ellipsis(Ellipsis::End)
            .grow()
            .min_width(Spacing::S0),
    )
}

fn text_field(
    index: usize,
    target: FieldTarget,
    value: &str,
    state: &InspectorState,
) -> Element<ShellMsg> {
    let editing = editing_for(state, target);
    let surface = field_box(
        id(tag::FIELD, index, 0),
        editing.is_some(),
        editing.is_some_and(|e| e.invalid),
    );
    if let Some(editing) = editing {
        return surface.child(editing.editor.editing_text(TypeRole::Body).grow());
    }
    surface.child(
        label_text::<ShellMsg>(value, TypeRole::Body, StateSpec::tone(Tone::Default))
            .lines(1)
            .ellipsis(Ellipsis::End)
            .grow()
            .min_width(Spacing::S0),
    )
}

fn read_only(index: usize, value: &str) -> Element<ShellMsg> {
    Element::row()
        .key_id(id(tag::FIELD, index, 0))
        .align(Align::Center)
        .pad_x(Spacing::S2)
        .min_height(Spacing::S8)
        .width(SizeSpec::Fill)
        .min_width(Spacing::S0)
        .radius(Radius::Sm)
        .bg(ColorRole::SurfaceRaised)
        .child(
            text::<ShellMsg>(value)
                .text_role(TypeRole::Body)
                .tone(Tone::Faint)
                .lines(1)
                .ellipsis(Ellipsis::End)
                .grow()
                .min_width(Spacing::S0),
        )
}

/// A control with no surface at rest: the stopwatch, the diamond.
fn ghost_spec(tone: Tone) -> StateSpec {
    StateSpec {
        bg: None,
        hover_bg: Some(ColorRole::SurfaceRaised),
        pressed_bg: Some(ColorRole::SurfaceSunken),
        selected_bg: None,
        disabled_bg: None,
        border: None,
        hover_border: None,
        tone,
        hover_tone: Some(tone),
        pressed_tone: Some(tone),
        selected_tone: Some(tone),
        disabled_tone: Some(Tone::Faint),
        elevation_hover: None,
    }
}

fn tile_spec() -> StateSpec {
    StateSpec {
        bg: Some(ColorRole::SurfaceRaised),
        hover_bg: Some(ColorRole::SurfaceSunken),
        pressed_bg: Some(ColorRole::SurfaceSunken),
        selected_bg: Some(ColorRole::AccentSubtle),
        disabled_bg: None,
        border: None,
        hover_border: None,
        tone: Tone::Muted,
        hover_tone: Some(Tone::Default),
        pressed_tone: Some(Tone::Default),
        selected_tone: Some(Tone::Default),
        disabled_tone: Some(Tone::Faint),
        elevation_hover: None,
    }
}

fn field_spec() -> StateSpec {
    StateSpec {
        bg: Some(ColorRole::SurfaceSunken),
        hover_bg: Some(ColorRole::SurfaceSunken),
        pressed_bg: Some(ColorRole::SurfaceSunken),
        selected_bg: Some(ColorRole::SurfaceSunken),
        disabled_bg: None,
        border: None,
        hover_border: Some(ColorRole::BorderStrong),
        tone: Tone::Default,
        hover_tone: Some(Tone::Default),
        pressed_tone: Some(Tone::Default),
        selected_tone: Some(Tone::Default),
        disabled_tone: Some(Tone::Faint),
        elevation_hover: None,
    }
}

/// The rectangles of one row's keyed controls.
#[derive(Default)]
struct RowRects {
    rect: Rect,
    label: Rect,
    stopwatch: Option<Rect>,
    diamond: Option<Rect>,
    fields: Vec<Rect>,
    segments: Vec<Rect>,
}

fn put(slots: &mut Vec<Rect>, index: usize, rect: Rect) {
    if slots.len() <= index {
        slots.resize(index + 1, Rect::default());
    }
    slots[index] = rect;
}

/// Reads the laid-out inspector back into the editor's [`inspect::Layout`]
/// (physical pixels), in the item order the editor indexes hits by: the
/// header, then each section title before its first row, then the rows.
#[must_use]
pub(crate) fn read_layout(ui: &Ui<ShellMsg>, scale: f32, model: &Model) -> inspect::Layout {
    let mut rows: Vec<RowRects> = Vec::with_capacity(model.rows.len());
    rows.resize_with(model.rows.len(), RowRects::default);
    let mut sections: Vec<Option<Rect>> = vec![None; model.rows.len()];
    let (mut header, mut copy, mut content) = (None, None, Rect::default());
    for node in &ui.tree().nodes {
        let Some(Key::Id(key)) = node.key else {
            continue;
        };
        let Some((kind, row, sub)) = decode(key) else {
            continue;
        };
        let r = ui.layout().rect(node.id);
        let rect = Rect::new(r.x * scale, r.y * scale, r.width * scale, r.height * scale);
        match kind {
            tag::HEADER => header = Some(rect),
            tag::COPY => copy = Some(rect),
            tag::CONTENT => content = rect,
            tag::SECTION => {
                if let Some(slot) = sections.get_mut(row) {
                    *slot = Some(rect);
                }
            }
            _ => {
                let Some(slots) = rows.get_mut(row) else {
                    continue;
                };
                match kind {
                    tag::ROW => slots.rect = rect,
                    tag::LABEL => slots.label = rect,
                    tag::STOPWATCH => slots.stopwatch = Some(rect),
                    tag::DIAMOND => slots.diamond = Some(rect),
                    tag::FIELD => put(&mut slots.fields, sub, rect),
                    tag::SEGMENT => put(&mut slots.segments, sub, rect),
                    _ => {}
                }
            }
        }
    }
    let mut items = Vec::with_capacity(model.rows.len() * 2 + 1);
    if let (Some(rect), Some(copy)) = (header, copy) {
        items.push(Item::Header { rect, copy });
    }
    for (index, (row, slots)) in model.rows.iter().zip(rows).enumerate() {
        if let Some(Some(rect)) = sections.get(index) {
            items.push(Item::Section {
                title: row.section,
                rect: *rect,
            });
        }
        let targets = field_targets(&row.value);
        let fields = match &row.value {
            // The whole control is the field: its tiles are the segments.
            RowValue::Align { target, .. } => slots
                .segments
                .iter()
                .copied()
                .reduce(union)
                .map(|rect| vec![(rect, *target)])
                .unwrap_or_default(),
            _ => slots.fields.into_iter().zip(targets).collect(),
        };
        let segments = slots.segments;
        items.push(Item::Row {
            index,
            rect: slots.rect,
            label: slots.label,
            stopwatch: slots.stopwatch,
            diamond: slots.diamond,
            fields,
            segments,
        });
    }
    inspect::Layout {
        items,
        height: content.h,
    }
}

/// The smallest rectangle holding `a` and `b`.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

/// The targets of a row's fields, in field order.
fn field_targets(value: &RowValue) -> Vec<FieldTarget> {
    match value {
        RowValue::Pair { left, right } => vec![left.target, right.target],
        RowValue::Single(field) => vec![field.target],
        RowValue::Color { target, .. } | RowValue::Text { target, .. } => vec![*target],
        RowValue::ReadOnly(_) => vec![FieldTarget::None],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::{inspect_comp, inspect_node, MediaState};
    use crate::shell::{clamp_sizes, ShellModel};
    use crate::text_field::TextEdit;
    use guimaker::prelude::{Frame, Size};
    use guimaker_ferrous::FerrousTextSystem;

    const HELLO: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/hello.motion"
    ));

    fn hello() -> motioner_core::Document {
        motioner_dsl::run(HELLO, &motioner_dsl::Limits::default()).unwrap()
    }

    /// The composition, one model per node of the example, and the title
    /// with an effect and the ease grid of selected keys.
    fn models() -> Vec<(String, Model)> {
        let document = hello();
        let mut out = vec![(
            "composition".to_owned(),
            inspect_comp(document.composition(), 10),
        )];
        for row in crate::outline_rows(&document) {
            if let Some(model) = inspect_node(
                &document,
                row.node,
                0,
                None,
                &row.name,
                &[],
                MediaState::default(),
            ) {
                out.push((row.name.clone(), model));
            }
        }
        let mut document = hello();
        let title = document.roots()[0];
        document
            .add_effect(title, motioner_core::EffectKind::Glow)
            .unwrap();
        let mut model = inspect_node(
            &document,
            title,
            0,
            None,
            "Title",
            &["Roboto".to_owned()],
            MediaState::default(),
        )
        .unwrap();
        model.rows.push(Row {
            section: "Keys",
            label: "Ease".to_owned(),
            value: RowValue::Ease {
                current: Some(motioner_core::Ease::CubicOut),
            },
            channel: None,
        });
        out.push(("title + glow + ease".to_owned(), model));
        out
    }

    fn state(model: Model) -> InspectorState {
        InspectorState {
            model: Rc::new(model),
            kind_icon: Some(Icon::Text),
            ..InspectorState::default()
        }
    }

    fn shell(state: &InspectorState, logical: (f32, f32), right: f32) -> Element<ShellMsg> {
        let sizes = crate::layout::PanelSizes {
            right,
            ..crate::layout::PanelSizes::default()
        };
        let model = ShellModel {
            file_name: "hello.motion".to_owned(),
            zoom: "100%".to_owned(),
            sizes: clamp_sizes(logical.0, logical.1, sizes),
            inspector: state.clone(),
            ..ShellModel::default()
        };
        crate::shell::view(&model)
    }

    fn laid_out(
        state: &InspectorState,
        logical: (f32, f32),
        scale: f32,
        right: f32,
    ) -> Ui<ShellMsg> {
        crate::gui::headless(
            &shell(state, logical, right),
            crate::theme::ui_theme(),
            logical,
            scale,
        )
    }

    #[test]
    fn every_inspector_is_lint_clean() {
        let mut report = Vec::new();
        for (name, model) in models() {
            let mut states = vec![state(model.clone())];
            // Typing into the first editable field.
            if let Some(target) = model.rows.iter().find_map(|row| match &row.value {
                RowValue::Pair { left, .. } => Some(left.target),
                RowValue::Single(field) => Some(field.target),
                _ => None,
            }) {
                let mut typing = state(model);
                typing.editing = Some(Editing {
                    target,
                    editor: TextEdit::select_all("12.5"),
                    invalid: false,
                });
                states.push(typing);
            }
            for state in &states {
                for (logical, scale, right) in [
                    ((1280.0, 800.0), 1.0, 300.0),
                    ((1280.0, 800.0), 1.5, 300.0),
                    // A 1280 x 800 window at 1.5: 853 x 533 logical pixels.
                    ((1280.0 / 1.5, 800.0 / 1.5), 1.5, 300.0),
                    ((1920.0, 1080.0), 1.0, 300.0),
                    ((1600.0, 900.0), 1.0, 220.0),
                    ((1600.0, 900.0), 1.0, 420.0),
                ] {
                    let ui = laid_out(state, logical, scale, right);
                    for finding in guimaker::lint::lint(&ui) {
                        if finding.path.contains("inspector") {
                            report.push(format!(
                                "{:?} [{name} {}x{}@{scale} right {right}] {} | {}",
                                finding.rule, logical.0, logical.1, finding.message, finding.cause
                            ));
                        }
                    }
                }
            }
        }
        report.sort();
        report.dedup();
        // Two examples per rule keep a failure readable.
        let mut shown: Vec<&str> = Vec::new();
        for line in &report {
            let rule = line.split(' ').next().unwrap_or("");
            if shown.iter().filter(|seen| seen.starts_with(rule)).count() < 2 {
                shown.push(line);
            }
        }
        assert!(
            report.is_empty(),
            "{} findings, for example:\n{}",
            report.len(),
            shown.join("\n")
        );
    }

    #[test]
    fn the_read_layout_matches_the_model() {
        for (name, model) in models() {
            let state = state(model.clone());
            let ui = laid_out(&state, (1600.0, 4000.0), 1.0, 320.0);
            let layout = read_layout(&ui, 1.0, &model);
            let rows: Vec<&Item> = layout
                .items
                .iter()
                .filter(|item| matches!(item, Item::Row { .. }))
                .collect();
            assert_eq!(rows.len(), model.rows.len(), "{name}");
            assert!(layout.height > 0.0, "{name}");
            let rect_of = |item: &Item| match item {
                Item::Section { rect, .. } | Item::Header { rect, .. } | Item::Row { rect, .. } => {
                    *rect
                }
            };
            for pair in layout.items.windows(2) {
                let (a, b) = (rect_of(&pair[0]), rect_of(&pair[1]));
                assert!(a.bottom() <= b.y + 0.5, "{name}: {a:?} overlaps {b:?}");
            }
            for item in &layout.items {
                let Item::Row {
                    index,
                    fields,
                    segments,
                    diamond,
                    stopwatch,
                    rect,
                    ..
                } = item
                else {
                    continue;
                };
                let row = &model.rows[*index];
                assert_eq!(
                    stopwatch.is_some(),
                    row.channel.is_some(),
                    "{name} {}",
                    row.label
                );
                for (field, target) in fields {
                    assert!(field.w > 0.0 && field.h > 0.0, "{name} {}", row.label);
                    assert!(
                        rect.contains(field.center_x(), field.center_y()),
                        "{name} {}",
                        row.label
                    );
                    if let Some(diamond) = diamond {
                        assert!(diamond.right() <= field.x, "{name} {}", row.label);
                    }
                    let _ = target;
                }
                for segment in segments {
                    assert!(segment.w > 0.0 && segment.h > 0.0, "{name} {}", row.label);
                }
                let expected_segments = match &row.value {
                    RowValue::Ease { .. } => motioner_core::Ease::ALL.len(),
                    RowValue::Blend { .. } => motioner_core::BlendMode::ALL.len(),
                    RowValue::Align { .. }
                    | RowValue::EffectOps { .. }
                    | RowValue::EffectAdd
                    | RowValue::TextAnimAdd
                    | RowValue::MaskInvert { .. } => 3,
                    RowValue::MaskMode { .. } | RowValue::Toggle { .. } => 2,
                    RowValue::TextAnimRemove { .. }
                    | RowValue::MaskSource { .. }
                    | RowValue::Cycle { .. } => 1,
                    _ => 0,
                };
                assert_eq!(segments.len(), expected_segments, "{name} {}", row.label);
                let expected_fields: Vec<FieldTarget> = match &row.value {
                    RowValue::Align { target, .. } => vec![*target],
                    value => field_targets(value),
                };
                let got: Vec<FieldTarget> = fields.iter().map(|(_, target)| *target).collect();
                assert_eq!(got, expected_fields, "{name} {}", row.label);
            }
        }
    }

    #[test]
    fn composition_rows_are_read_only() {
        let model = inspect_comp(hello().composition(), 10);
        let ui = laid_out(&state(model.clone()), (1600.0, 900.0), 1.0, 320.0);
        let layout = read_layout(&ui, 1.0, &model);
        assert!(layout.items.iter().all(|item| match item {
            Item::Row {
                fields, segments, ..
            } => {
                segments.is_empty()
                    && fields
                        .iter()
                        .all(|(_, target)| *target == FieldTarget::None)
            }
            _ => true,
        }));
    }

    #[test]
    fn the_host_scroll_moves_every_item_by_the_offset() {
        let (_, model) = models().pop().expect("a model");
        let state = state(model.clone());
        let view = shell(&state, (1280.0, 600.0), 320.0);
        let mut ui: Ui<ShellMsg> = Ui::new(crate::theme::ui_theme());
        ui.set_viewport(Size::new(1280.0, 600.0), 1.0);
        let mut frame = Frame::new();
        let mut text = FerrousTextSystem::new();
        ui.paint(&view, &mut frame, &mut text);
        let before = read_layout(&ui, 1.0, &model);
        let id = ui.tree().find_key(BODY_KEY).expect("body");
        let path = ui.tree().nodes[id.index()].path_hash;
        let _ = ui
            .store_mut()
            .set_scroll(path, ferrous_core::glam::Vec2::new(0.0, 40.0));
        ui.paint(&view, &mut frame, &mut text);
        let after = read_layout(&ui, 1.0, &model);
        let y = |layout: &inspect::Layout| match &layout.items[2] {
            Item::Section { rect, .. } | Item::Header { rect, .. } | Item::Row { rect, .. } => {
                rect.y
            }
        };
        assert!(
            (y(&before) - y(&after) - 40.0).abs() < 0.5,
            "{} -> {}",
            y(&before),
            y(&after)
        );
        assert!(
            (before.height - after.height).abs() < 0.5,
            "the content height is unscrolled"
        );
    }
}
