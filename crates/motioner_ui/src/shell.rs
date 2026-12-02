//! The editor's frame on `GUIMaker` (T-GUI-0002 step 2).
//!
//! [`view`] is the editor's app shell: the top bar, the layers sidebar, the
//! canvas, the inspector, the timeline and the status bar, laid out by
//! `GUIMaker` rows and columns. Nothing here names a position: the panel
//! sizes the user dragged are [`SizeSpec::Resized`] values, clamped by
//! [`clamp_sizes`] to the room the window has, and everything else comes from
//! `GUIMaker`'s components and tokens.
//!
//! The canvas, the timeline and the panel bodies are still painted by
//! Motioner (they move onto `GUIMaker` components in step 3, except the
//! canvas, the timeline and the graph editor, which stay Motioner's). They
//! sit in keyed [`Element::canvas`] slots; [`ShellRects::read`] reads every
//! slot and every chrome control back after layout, and
//! [`crate::Layout::from_shell`] turns those rectangles into the editor's
//! [`crate::Layout`]. That replaces the hand-computed `Layout::compute`.

use guimaker::components::{
    badge, button, caption, icon_box, icon_button, label_text, menu, status_bar, ButtonVariant,
    MenuItem, StateSpec,
};
use guimaker::icons::Icon;
use guimaker::prelude::{
    Align, ColorRole, ControlSize, Element, Radius, SizeSpec, Spacing, Status, Tone, TypeRole,
};
use guimaker::text::Ellipsis;
use guimaker::Ui;

use crate::layout::{MenuAction, PanelSizes, Rect, ViewAction};
use crate::theme::size;

/// What the shell's controls ask the editor to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellMsg {
    /// Open or close the File menu.
    ToggleFileMenu,
    /// Open or close the View menu.
    ToggleViewMenu,
    /// A File menu item.
    File(MenuAction),
    /// A View menu item.
    View(ViewAction),
    /// Turn snapping on or off.
    Snap,
    /// Show or hide the safe areas.
    SafeArea,
    /// Fit the composition in the canvas.
    ZoomFit,
    /// Open or close the pending-overrides list.
    Overrides,
    /// Restore the crash backup.
    Restore,
    /// Dismiss the crash backup.
    Dismiss,
}

/// The top bar height the shell's toolbar resolves to, in logical pixels.
const TOP_BAR: f32 = 48.0;
/// The status bar height, in logical pixels.
const STATUS_BAR: f32 = 32.0;

/// Everything the shell shows. The strings are owned so the model can be
/// built while the editor is borrowed mutably elsewhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShellModel {
    /// The project file name.
    pub file_name: String,
    /// Whether the program has errors (the file dot turns red).
    pub file_state: FileState,
    /// Size, rate and length of the composition, once it is loaded.
    pub pills: Option<[String; 3]>,
    /// The motion-blur preview is on.
    pub motion_blur: bool,
    /// Proxy generation progress.
    pub proxy: Option<String>,
    /// The "N edits as overrides" chip, and whether its list is open.
    pub overrides: Option<(usize, bool)>,
    /// Snapping is on.
    pub snap: bool,
    /// Safe areas are shown.
    pub safe_area: bool,
    /// The zoom readout.
    pub zoom: String,
    /// The menu that is open, if any.
    pub open_menu: OpenMenu,
    /// The status line on the left.
    pub status: StatusLine,
    /// The performance readout on the right.
    pub readout: String,
    /// The panel sizes in logical pixels, already clamped.
    pub sizes: PanelSizes,
}

/// Whether the program loaded cleanly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FileState {
    /// No errors.
    #[default]
    Ok,
    /// The program has errors.
    Error,
}

/// The top bar menu that is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OpenMenu {
    /// None.
    #[default]
    None,
    /// The File menu.
    File,
    /// The View menu.
    View,
}

/// The status bar's left side.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum StatusLine {
    /// The project is still loading.
    #[default]
    Loading,
    /// Nothing to report.
    Clean,
    /// The first warning (with the count of the rest).
    Warning(String),
    /// The first error (with the count of the rest).
    Error(String),
    /// A crash backup newer than the project: the message and the two
    /// actions.
    Recovery(String),
}

/// The editor's app shell.
#[must_use]
pub(crate) fn view(model: &ShellModel) -> Element<ShellMsg> {
    // The side panels and the canvas share the upper row; the timeline
    // spans the whole width below them, so its names column lines up with
    // the layers panel.
    let upper = Element::row()
        .key("upper")
        .align(Align::Stretch)
        .grow()
        .min_height(Spacing::S0)
        .child(
            slot("layers")
                .width(SizeSpec::Resized(model.sizes.left))
                .bg(ColorRole::Surface),
        )
        .child(Element::divider().key("split_left"))
        .child(slot("canvas").grow().min_width(Spacing::S0))
        .child(Element::divider().key("split_right"))
        .child(
            slot("inspector")
                .width(SizeSpec::Resized(model.sizes.right))
                .bg(ColorRole::Surface),
        );
    let body = Element::column()
        .key("shell_body")
        .align(Align::Stretch)
        .grow()
        .min_height(Spacing::S0)
        .child(upper)
        .child(Element::divider().key("split_timeline"))
        .child(
            slot("timeline")
                .height(SizeSpec::Resized(model.sizes.timeline))
                .bg(ColorRole::Surface),
        );
    Element::column()
        .key("shell")
        .align(Align::Stretch)
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        // No surface on the root: the composition renders under the GUI pass
        // and shows through the canvas slot.
        .child(top_bar(model))
        .child(body)
        .child(status(model))
}

/// A Motioner-painted area: an empty canvas node the layout reserves.
fn slot(key: &'static str) -> Element<ShellMsg> {
    Element::canvas().key(key).shrink(0.0)
}

/// The top bar: the start group, the composition pills and the end group.
fn top_bar(model: &ShellModel) -> Element<ShellMsg> {
    Element::row()
        .key("top_bar")
        .align(Align::Center)
        // The end group stays on the right edge when the centre is hidden.
        .justify(guimaker::prelude::Justify::SpaceBetween)
        .gap(Spacing::S3)
        .pad_x(Spacing::S3)
        .min_height(Spacing::S12)
        .bg(ColorRole::SurfaceRaised)
        .border(ColorRole::Border)
        .child(top_start(model))
        .child(top_centre(model))
        .child(top_end(model))
}

/// File and View, the brand, the file with its state dot.
fn top_start(model: &ShellModel) -> Element<ShellMsg> {
    let file_items: Vec<MenuItem<ShellMsg>> = MenuAction::ALL
        .into_iter()
        .map(|action| {
            let item = MenuItem::item(action.label(), ShellMsg::File(action));
            match action.shortcut() {
                Some(shortcut) => item.with_shortcut(shortcut),
                None => item,
            }
        })
        .collect();
    let view_items: Vec<MenuItem<ShellMsg>> = ViewAction::ALL
        .into_iter()
        .map(|action| {
            MenuItem::item(action.label(), ShellMsg::View(action)).with_shortcut(action.shortcut())
        })
        .collect();
    let menus = Element::row()
        .key("top_menus")
        .align(Align::Center)
        .gap(Spacing::S1)
        .child(menu_button(
            "File",
            "file_menu",
            model.open_menu == OpenMenu::File,
            ShellMsg::ToggleFileMenu,
            &file_items,
        ))
        .child(menu_button(
            "View",
            "view_menu",
            model.open_menu == OpenMenu::View,
            ShellMsg::ToggleViewMenu,
            &view_items,
        ));
    let brand = Element::row()
        .key("brand")
        .align(Align::Center)
        .gap(Spacing::S2)
        .child(icon_box::<ShellMsg>(
            Icon::Play,
            ControlSize::Sm,
            StateSpec::tone(Tone::Default),
        ))
        .child(label_text::<ShellMsg>(
            "Motioner",
            TypeRole::Label,
            StateSpec::tone(Tone::Default),
        ));
    let dot = Element::row()
        .key("file_state")
        .width(SizeSpec::Token(Spacing::S2))
        .height(SizeSpec::Token(Spacing::S2))
        .radius(Radius::Full)
        .bg(match model.file_state {
            FileState::Ok => ColorRole::Success,
            FileState::Error => ColorRole::Danger,
        });
    let file = Element::row()
        .key("file")
        .align(Align::Center)
        .gap(Spacing::S2)
        .min_width(Spacing::S0)
        .child(
            label_text::<ShellMsg>(
                model.file_name.as_str(),
                TypeRole::Body,
                StateSpec::tone(Tone::Muted),
            )
            .lines(1)
            .ellipsis(Ellipsis::End),
        )
        .child(dot);
    Element::row()
        .key("top_start")
        .align(Align::Center)
        .gap(Spacing::S3)
        .min_width(Spacing::S0)
        .child(menus)
        .child(brand)
        .child(Element::divider())
        .child(file)
}

/// A menu-bar button; while `open`, its menu hangs below it as an anchored
/// overlay that never moves the bar.
fn menu_button(
    label: &'static str,
    key: &'static str,
    open: bool,
    toggle: ShellMsg,
    items: &[MenuItem<ShellMsg>],
) -> Element<ShellMsg> {
    let button = button(label, ButtonVariant::Ghost, toggle)
        .key(key)
        .selected(open);
    if !open {
        return button;
    }
    Element::overlay().child(button).child(
        menu(items, None)
            .key(if key == "file_menu" {
                "file_menu_items"
            } else {
                "view_menu_items"
            })
            .overlay_on(0, guimaker::overlay::Side::Bottom, Spacing::S1.px()),
    )
}

/// The composition pills, centred.
fn top_centre(model: &ShellModel) -> Element<ShellMsg> {
    let mut centre = Element::row()
        .key("top_centre")
        .align(Align::Center)
        .justify(guimaker::prelude::Justify::Center)
        .gap(Spacing::S2)
        .grow()
        .min_width(Spacing::S0)
        // The composition pills need the room of a wide bar; below it the
        // file name and the controls keep theirs.
        .hidden_below(guimaker::prelude::Breakpoint::Lg);
    if let Some(pills) = &model.pills {
        for pill in pills {
            centre = centre.child(badge::<ShellMsg>(pill.as_str(), Status::Info));
        }
    }
    centre
}

/// The badges, the overrides chip, the toggles and the zoom.
fn top_end(model: &ShellModel) -> Element<ShellMsg> {
    let mut end = Element::row()
        .key("top_end")
        .align(Align::Center)
        .gap(Spacing::S2);
    if model.motion_blur {
        end = end.child(badge::<ShellMsg>("Motion blur", Status::Info));
    }
    if let Some(proxy) = &model.proxy {
        end = end.child(badge::<ShellMsg>(proxy.as_str(), Status::Warning));
    }
    if let Some((count, open)) = model.overrides {
        end = end.child(
            button(
                &format!("{count} edits as overrides"),
                ButtonVariant::Secondary,
                ShellMsg::Overrides,
            )
            .key("overrides")
            .selected(open),
        );
    }
    end.child(
        icon_button(
            Icon::Snap,
            "Snapping",
            ButtonVariant::Ghost,
            ControlSize::Sm,
            ShellMsg::Snap,
        )
        .key("snap")
        .selected(model.snap),
    )
    .child(
        icon_button(
            Icon::SafeArea,
            "Safe areas",
            ButtonVariant::Ghost,
            ControlSize::Sm,
            ShellMsg::SafeArea,
        )
        .key("safe_area")
        .selected(model.safe_area),
    )
    .child(
        button(
            model.zoom.as_str(),
            ButtonVariant::Secondary,
            ShellMsg::ZoomFit,
        )
        .key("zoom")
        .width(SizeSpec::Token(Spacing::S16)),
    )
}

/// The status line on the left, the readout on the right.
fn status(model: &ShellModel) -> Element<ShellMsg> {
    let (icon, tone, text): (Icon, Tone, &str) = match &model.status {
        StatusLine::Loading => (Icon::Clock, Tone::Muted, "Loading"),
        StatusLine::Clean => (Icon::Check, Tone::Muted, "No issues"),
        StatusLine::Warning(text) | StatusLine::Recovery(text) => {
            (Icon::Warning, Tone::Warning, text.as_str())
        }
        StatusLine::Error(text) => (Icon::Error, Tone::Danger, text.as_str()),
    };
    let start = vec![
        icon_box::<ShellMsg>(icon, ControlSize::Sm, StateSpec::tone(tone)),
        label_text::<ShellMsg>(text, TypeRole::Caption, StateSpec::tone(tone))
            .lines(1)
            .ellipsis(Ellipsis::End)
            .min_width(Spacing::S0),
    ];
    let mut end = Vec::new();
    if matches!(model.status, StatusLine::Recovery(_)) {
        end.push(
            button("Restore", ButtonVariant::Secondary, ShellMsg::Restore).key("recover_restore"),
        );
        end.push(button("Dismiss", ButtonVariant::Ghost, ShellMsg::Dismiss).key("recover_dismiss"));
    } else {
        end.push(caption::<ShellMsg>(model.readout.as_str()).lines(1));
    }
    status_bar(start, end).min_height(Spacing::S8)
}

/// Clamps the user's panel sizes (logical pixels) to a `width` x `height`
/// logical window, with the same rules the hand-computed layout had: the
/// canvas keeps at least [`size::MIN_CANVAS`] in both directions, a side
/// panel takes at most about a quarter of the window, and the default
/// timeline at most 42 % of the height between the bars.
#[must_use]
pub(crate) fn clamp_sizes(width: f32, height: f32, sizes: PanelSizes) -> PanelSizes {
    let middle = (height - TOP_BAR - STATUS_BAR).max(0.0);
    let default_cap = if (sizes.timeline - size::TIMELINE).abs() < f32::EPSILON {
        (middle * 0.42).round()
    } else {
        f32::INFINITY
    };
    let timeline = clamp(
        sizes.timeline.min(default_cap),
        size::TRANSPORT + size::RULER + size::ROW,
        middle - size::MIN_CANVAS,
    );
    let side_room = (width - size::MIN_CANVAS).max(0.0);
    let left = clamp(
        sizes.left,
        180.0,
        (side_room * 0.5).min((width * 0.22).round()),
    );
    let right = clamp(
        sizes.right,
        220.0,
        (side_room * 0.5).min((width * 0.24).round()),
    );
    PanelSizes {
        left,
        right,
        timeline,
    }
}

fn clamp(requested: f32, min: f32, max: f32) -> f32 {
    requested.max(min).min(max.max(0.0)).max(0.0)
}

/// The shell's rectangles, in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ShellRects {
    pub window: Rect,
    pub top_bar: Rect,
    pub status_bar: Rect,
    pub layers: Rect,
    pub canvas: Rect,
    pub inspector: Rect,
    pub timeline: Rect,
    pub split_left: Rect,
    pub split_right: Rect,
    pub split_timeline: Rect,
}

impl ShellRects {
    /// Reads the shell's keyed nodes from a laid-out `ui`, scaled to physical
    /// pixels. A node that is not in the tree reads as an empty
    /// rectangle.
    #[must_use]
    pub(crate) fn read(ui: &Ui<ShellMsg>, scale: f32) -> Self {
        let rect = |key: &str| -> Rect {
            ui.tree().find_key(key).map_or_else(Rect::default, |id| {
                let r = ui.layout().rect(id);
                Rect::new(r.x * scale, r.y * scale, r.width * scale, r.height * scale)
            })
        };
        Self {
            window: rect("shell"),
            top_bar: rect("top_bar"),
            status_bar: rect("status_bar"),
            layers: rect("layers"),
            canvas: rect("canvas"),
            inspector: rect("inspector"),
            timeline: rect("timeline"),
            split_left: rect("split_left"),
            split_right: rect("split_right"),
            split_timeline: rect("split_timeline"),
        }
    }
}

/// The editor layout for a `width` x `height` physical window, laid out
/// headless (tests, and the first frame before the surface exists).
#[must_use]
pub(crate) fn headless_layout(
    width: f32,
    height: f32,
    scale: f32,
    model: &ShellModel,
) -> crate::Layout {
    let logical = (width / scale, height / scale);
    let mut model = model.clone();
    model.sizes = clamp_sizes(logical.0, logical.1, model.sizes);
    let ui = crate::gui::headless(&view(&model), crate::theme::ui_theme(), logical, scale);
    crate::Layout::from_shell(&ShellRects::read(&ui, scale), scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> ShellModel {
        ShellModel {
            file_name: "reel.motioner".to_owned(),
            pills: Some([
                "1920 \u{00d7} 1080".to_owned(),
                "60 fps".to_owned(),
                "5.0 s".to_owned(),
            ]),
            overrides: Some((3, false)),
            zoom: "100%".to_owned(),
            status: StatusLine::Clean,
            readout: "Eval 0.42 ms   \u{00b7}   UI 60 fps   \u{00b7}   Dropped 0".to_owned(),
            sizes: PanelSizes::default(),
            ..ShellModel::default()
        }
    }

    const WINDOWS: [(f32, f32); 6] = [
        (1024.0, 768.0),
        (1280.0, 720.0),
        (1280.0, 800.0),
        (1600.0, 900.0),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
    ];
    const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

    fn each(mut check: impl FnMut((f32, f32), f32, &ShellModel)) {
        let mut recovery = model();
        recovery.status =
            StatusLine::Recovery("Crash detected: backup reel.bak (2 min ago) is newer".to_owned());
        let mut error = model();
        error.file_state = FileState::Error;
        error.status = StatusLine::Error("line 3: unknown property `opacty`".to_owned());
        for variant in [model(), recovery, error] {
            for (w, h) in WINDOWS {
                for scale in SCALES {
                    if w / scale < 800.0 || h / scale < 540.0 {
                        continue;
                    }
                    check((w, h), scale, &variant);
                }
            }
        }
    }

    #[test]
    fn the_shell_is_lint_clean_at_every_window_and_scale() {
        let mut report = Vec::new();
        each(|(w, h), scale, model| {
            let mut model = model.clone();
            model.sizes = clamp_sizes(w / scale, h / scale, model.sizes);
            let ui = crate::gui::headless(
                &view(&model),
                crate::theme::ui_theme(),
                (w / scale, h / scale),
                scale,
            );
            for finding in guimaker::lint::lint(&ui) {
                report.push(format!("{w}x{h}@{scale} {:?}: {finding:?}", model.status));
            }
        });
        report.sort();
        report.dedup();
        assert!(
            report.is_empty(),
            "{} findings:\n{}",
            report.len(),
            report.join("\n")
        );
    }

    #[test]
    fn an_open_menu_hangs_below_its_button_lint_clean() {
        for open in [OpenMenu::File, OpenMenu::View] {
            let mut model = model();
            model.open_menu = open;
            let ui = crate::gui::headless(
                &view(&model),
                crate::theme::ui_theme(),
                (1600.0, 900.0),
                1.0,
            );
            let (button, items) = match open {
                OpenMenu::File => ("file_menu", "file_menu_items"),
                _ => ("view_menu", "view_menu_items"),
            };
            let button = ui
                .layout()
                .rect(ui.tree().find_key(button).expect("button"));
            let items = ui.layout().rect(ui.tree().find_key(items).expect("menu"));
            assert!(items.y >= button.bottom(), "{items:?} below {button:?}");
            assert!(
                (items.x - button.x).abs() < 1.0,
                "{items:?} aligned with {button:?}"
            );
            let findings = guimaker::lint::lint(&ui);
            assert!(findings.is_empty(), "{open:?}: {findings:#?}");
        }
    }

    #[test]
    fn the_chrome_controls_emit_their_messages() {
        let mut model = model();
        model.status = StatusLine::Recovery("Crash detected".to_owned());
        let view = view(&model);
        for (key, message) in [
            ("file_menu", ShellMsg::ToggleFileMenu),
            ("view_menu", ShellMsg::ToggleViewMenu),
            ("snap", ShellMsg::Snap),
            ("safe_area", ShellMsg::SafeArea),
            ("zoom", ShellMsg::ZoomFit),
            ("overrides", ShellMsg::Overrides),
            ("recover_restore", ShellMsg::Restore),
            ("recover_dismiss", ShellMsg::Dismiss),
        ] {
            let got = crate::gui::click_key(&view, crate::theme::ui_theme(), (1600.0, 900.0), key);
            assert_eq!(got, vec![message], "{key}");
        }
    }

    #[test]
    fn the_bars_resolve_to_the_heights_the_clamp_assumes() {
        let ui = crate::gui::headless(
            &view(&model()),
            crate::theme::ui_theme(),
            (1600.0, 900.0),
            1.0,
        );
        let rects = ShellRects::read(&ui, 1.0);
        assert!(
            (rects.top_bar.h - TOP_BAR).abs() < 0.5,
            "{:?}",
            rects.top_bar
        );
        assert!(
            (rects.status_bar.h - STATUS_BAR).abs() < 0.5,
            "{:?}",
            rects.status_bar
        );
    }

    #[test]
    fn every_area_is_inside_the_window_and_the_canvas_keeps_its_minimum() {
        each(|(w, h), scale, model| {
            let layout = headless_layout(w, h, scale, model);
            let window = layout.window;
            for (name, rect) in [
                ("top bar", layout.top_bar),
                ("status", layout.status_bar),
                ("layers", layout.layers.rect),
                ("inspector", layout.inspector.rect),
                ("canvas", layout.canvas),
                ("timeline", layout.timeline.rect),
            ] {
                assert!(
                    rect.x >= window.x - 0.5
                        && rect.y >= window.y - 0.5
                        && rect.right() <= window.right() + 0.5
                        && rect.bottom() <= window.bottom() + 0.5,
                    "{name} {rect:?} leaves {window:?} at {w}x{h}@{scale}"
                );
            }
            let min = size::MIN_CANVAS * scale;
            assert!(
                layout.canvas.w >= min - 1.0 && layout.canvas.h >= min - 1.0,
                "canvas {:?} below {min} at {w}x{h}@{scale}",
                layout.canvas
            );
            assert!(layout.top_bar.bottom() <= layout.canvas.y + 0.5);
            assert!(layout.canvas.bottom() <= layout.timeline.rect.y + 0.5);
            assert!(layout.timeline.rect.bottom() <= layout.status_bar.y + 0.5);
            assert!(layout.layers.rect.right() <= layout.canvas.x + 0.5);
            assert!(layout.canvas.right() <= layout.inspector.rect.x + 0.5);
        });
    }

    #[test]
    fn the_chrome_controls_are_laid_out_in_the_bars() {
        let ui = crate::gui::headless(
            &view(&model()),
            crate::theme::ui_theme(),
            (1600.0, 900.0),
            1.0,
        );
        let rect = |key: &str| ui.layout().rect(ui.tree().find_key(key).expect(key));
        let top_bar = rect("top_bar");
        for key in [
            "file_menu",
            "view_menu",
            "snap",
            "safe_area",
            "zoom",
            "overrides",
        ] {
            let r = rect(key);
            assert!(r.width > 0.0 && r.height > 0.0, "{key} is empty");
            assert!(
                r.x >= top_bar.x
                    && r.right() <= top_bar.right()
                    && r.y >= top_bar.y
                    && r.bottom() <= top_bar.bottom(),
                "{key} {r:?} is outside the top bar {top_bar:?}"
            );
        }
        assert!(rect("file_menu").right() <= rect("view_menu").x);
        assert!(rect("snap").right() <= rect("safe_area").x);
        assert!(rect("safe_area").right() <= rect("zoom").x);
    }

    #[test]
    fn a_dragged_panel_keeps_its_size_when_it_fits_and_is_clamped_when_not() {
        let sizes = PanelSizes {
            left: 300.0,
            right: 340.0,
            timeline: 260.0,
        };
        let fits = clamp_sizes(1920.0, 1080.0, sizes);
        assert_eq!(fits, sizes);
        let tight = clamp_sizes(1024.0, 700.0, sizes);
        assert!(tight.left <= 1024.0 * 0.22 + 0.5);
        assert!(tight.right <= 1024.0 * 0.24 + 0.5);
        assert!(tight.timeline <= 700.0 - TOP_BAR - STATUS_BAR - size::MIN_CANVAS + 0.5);
    }
}
