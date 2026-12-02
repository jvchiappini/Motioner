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
    badge, button, caption, icon_box, icon_button, label_text, menu, status_bar, tabs, toast_stack,
    ButtonVariant, MenuItem, StateSpec, Toast,
};
use guimaker::icons::Icon;
use guimaker::prelude::{
    Align, ColorRole, ControlSize, Element, Radius, SizeSpec, Spacing, Status, Tone, TypeRole,
};
use guimaker::text::Ellipsis;
use guimaker::Ui;

use crate::add::AddKind;
use crate::assets::AssetView;
use crate::layout::{LeftTab, MenuAction, PanelSizes, Rect, ViewAction};
use crate::text_field::TextEdit;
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
    /// Show the left panel's layers or assets.
    LeftTab(LeftTab),
    /// Open or close the Add Layer menu.
    ToggleAddMenu,
    /// An Add Layer menu item.
    Add(AddKind),
    /// Show or hide the shy layers.
    ShowShy,
    /// Start editing the layer filter.
    FocusFilter,
    /// Import media into the project.
    Import,
    /// Show the assets as a list or a grid.
    AssetView(AssetView),
    /// Remove the assets no layer uses.
    RemoveUnused,
    /// Close the toast.
    DismissToast,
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
    /// The reload pulse around the file dot: `1` right after a reload,
    /// falling to `0`.
    pub reload_pulse: f32,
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
    /// The left panel's header.
    pub left: LeftHeader,
    /// The transient message over the bottom-right corner, if any.
    pub toast: Option<(String, ToastTone)>,
    /// The inspector's model and state.
    pub inspector: crate::inspector_view::InspectorState,
}

/// What a toast reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastTone {
    /// An action finished (an import, a restore, a bake summary).
    Done,
    /// An action failed; the message says why.
    Failed,
}

/// The left panel's header: the Layers / Assets tabs and the tab's tools.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LeftHeader {
    /// The tab that is shown.
    pub tab: LeftTab,
    /// The Add Layer menu is open.
    pub add_menu_open: bool,
    /// Shy layers are shown.
    pub show_shy: bool,
    /// The layer filter: the live edit while focused, else the applied text.
    pub filter: TextEdit,
    /// The filter has the keyboard.
    pub filter_focused: bool,
    /// The layer count beside the filter, once a document is loaded.
    pub count: Option<String>,
    /// List or grid for the assets.
    pub asset_view: AssetView,
}

impl Default for LeftHeader {
    fn default() -> Self {
        Self {
            tab: LeftTab::Layers,
            add_menu_open: false,
            show_shy: false,
            filter: TextEdit::new(""),
            filter_focused: false,
            count: None,
            asset_view: AssetView::List,
        }
    }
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
        .child(left_panel(model))
        .child(Element::divider().key("split_left"))
        .child(slot("canvas").grow().min_width(Spacing::S0))
        .child(Element::divider().key("split_right"))
        .child(
            crate::inspector_view::view(&model.inspector)
                .width(SizeSpec::Resized(model.sizes.right))
                .shrink(0.0)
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
    let shell = Element::column()
        .key("shell")
        .align(Align::Stretch)
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        // No surface on the root: the composition renders under the GUI pass
        // and shows through the canvas slot.
        .child(top_bar(model))
        .child(body)
        .child(status(model));
    // A later layer of the root stack is a window overlay: the host draws it
    // after its own panels (`GuiSurface::draw_overlays`).
    let mut root = Element::stack()
        .key("shell_root")
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .child(shell);
    if let Some(toast) = &model.toast {
        root = root.child(toast_layer(toast));
    }
    root
}

/// The toast in the bottom-right corner, above the status bar.
fn toast_layer((message, tone): &(String, ToastTone)) -> Element<ShellMsg> {
    let status = match tone {
        ToastTone::Done => Status::Success,
        ToastTone::Failed => Status::Danger,
    };
    Element::column()
        .key("toast_layer")
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .align(Align::End)
        .justify(guimaker::prelude::Justify::End)
        .pad(Spacing::S4)
        .child(toast_stack([Toast::new(message.as_str(), status)], |_| {
            ShellMsg::DismissToast
        }))
        // The status bar's height, so the toast never covers it.
        .child(Element::row().height(SizeSpec::Token(Spacing::S8)))
}

/// The left panel: the `GUIMaker` header over the Motioner-painted list.
fn left_panel(model: &ShellModel) -> Element<ShellMsg> {
    Element::column()
        .key("layers")
        .align(Align::Stretch)
        .width(SizeSpec::Resized(model.sizes.left))
        .shrink(0.0)
        .bg(ColorRole::Surface)
        .child(left_header(&model.left))
        .child(Element::divider())
        .child(slot("layers_body").grow().min_height(Spacing::S0))
}

/// The tabs, then the shown tab's tools on a row of their own, so both fit
/// the panel's minimum width without truncating a label.
fn left_header(left: &LeftHeader) -> Element<ShellMsg> {
    let selected = LeftTab::ALL
        .iter()
        .position(|tab| *tab == left.tab)
        .unwrap_or(0);
    let mut tab_row = Element::row()
        .key("left_tab_row")
        .align(Align::Center)
        .gap(Spacing::S2)
        .child(
            tabs(
                LeftTab::ALL.map(|tab| (tab.label(), ShellMsg::LeftTab(tab))),
                selected,
            )
            .key("left_tabs"),
        );
    if let (LeftTab::Layers, Some(count)) = (left.tab, &left.count) {
        tab_row = tab_row.child(
            caption::<ShellMsg>(count.as_str())
                .key("layer_count")
                .lines(1),
        );
    }
    let tools = match left.tab {
        LeftTab::Layers => layer_tools(left),
        LeftTab::Assets => asset_tools(left),
    };
    Element::column()
        .key("left_header")
        .align(Align::Stretch)
        .gap(Spacing::S2)
        .pad_x(Spacing::S2)
        .pad_y(Spacing::S2)
        .child(tab_row)
        .child(tools)
}

/// The filter, the shy switch and Add Layer.
fn layer_tools(left: &LeftHeader) -> Element<ShellMsg> {
    let row = Element::row()
        .key("layer_tools")
        .align(Align::Center)
        .gap(Spacing::S2)
        .child(
            left.filter
                .view(left.filter_focused, ShellMsg::FocusFilter)
                .key("layer_filter")
                .width(SizeSpec::Fill)
                .min_width(Spacing::S0),
        );
    let shy = icon_button(
        Icon::Filter,
        "Show shy layers",
        ButtonVariant::Ghost,
        ControlSize::Sm,
        ShellMsg::ShowShy,
    )
    .key("show_shy")
    .selected(left.show_shy);
    let add = icon_button(
        Icon::Plus,
        "Add layer",
        ButtonVariant::Ghost,
        ControlSize::Sm,
        ShellMsg::ToggleAddMenu,
    )
    .key("add_layer")
    .selected(left.add_menu_open);
    // Always inside the overlay (one tree path, open or closed).
    let add = if left.add_menu_open {
        let items: Vec<MenuItem<ShellMsg>> = AddKind::ALL
            .into_iter()
            .map(|kind| MenuItem::item(kind.label(), ShellMsg::Add(kind)))
            .collect();
        Element::overlay()
            .child(add)
            .child(menu(&items, None).key("add_menu_items").overlay_on(
                0,
                guimaker::overlay::Side::Bottom,
                Spacing::S1.px(),
            ))
    } else {
        Element::overlay().child(add)
    };
    row.child(shy).child(add)
}

/// Import, the list / grid switch and Remove unused.
fn asset_tools(left: &LeftHeader) -> Element<ShellMsg> {
    let view = |icon: Icon, label: &'static str, which: AssetView, key: &'static str| {
        icon_button(
            icon,
            label,
            ButtonVariant::Ghost,
            ControlSize::Sm,
            ShellMsg::AssetView(which),
        )
        .key(key)
        .selected(left.asset_view == which)
    };
    Element::row()
        .key("asset_tools")
        .align(Align::Center)
        .gap(Spacing::S1)
        .child(button("Import", ButtonVariant::Secondary, ShellMsg::Import).key("asset_import"))
        .child(Element::spacer())
        .child(view(Icon::List, "List view", AssetView::List, "asset_list"))
        .child(view(Icon::Grid, "Grid view", AssetView::Grid, "asset_grid"))
        .child(
            icon_button(
                Icon::Clean,
                "Remove assets no layer uses",
                ButtonVariant::Ghost,
                ControlSize::Sm,
                ShellMsg::RemoveUnused,
            )
            .key("asset_unused"),
        )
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
    let dot = file_state_dot(model);
    // No gap: the dot's cell already leaves the dot a gap's width of room.
    let file = Element::row()
        .key("file")
        .align(Align::Center)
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

/// The file's state dot in a fixed cell three dots wide, so the reload halo
/// grows from the dot to the cell without moving anything around it.
fn file_state_dot(model: &ShellModel) -> Element<ShellMsg> {
    let centred = |child: Element<ShellMsg>| {
        Element::row()
            .width(SizeSpec::Fill)
            .height(SizeSpec::Fill)
            .align(Align::Center)
            .justify(guimaker::prelude::Justify::Center)
            .child(child)
    };
    let dot = Element::row()
        .key("file_state")
        .width(SizeSpec::Token(Spacing::S2))
        .height(SizeSpec::Token(Spacing::S2))
        .radius(Radius::Full)
        .bg(match model.file_state {
            FileState::Ok => ColorRole::Success,
            FileState::Error => ColorRole::Danger,
        });
    let mut cell = Element::stack()
        .key("file_state_cell")
        .width(SizeSpec::Token(Spacing::S6))
        .height(SizeSpec::Token(Spacing::S6));
    if model.reload_pulse > 0.0 && model.file_state == FileState::Ok {
        // The halo starts at the dot (a third of the cell) and grows to the
        // whole cell as it fades.
        let pulse = model.reload_pulse.min(1.0);
        let side = (1.0 + 2.0 * (1.0 - pulse)) / 3.0;
        cell = cell.child(
            centred(
                Element::row()
                    .key("file_state_halo")
                    .width(SizeSpec::Fraction(side))
                    .height(SizeSpec::Fraction(side))
                    .radius(Radius::Full)
                    .bg(ColorRole::Success),
            )
            .opacity(0.25 * pulse),
        );
    }
    cell.child(centred(dot))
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
    // Always inside the overlay, open or not: the button keeps one tree path,
    // so its hover and press state never stay behind on a path it left.
    let anchor = Element::overlay().child(button);
    if !open {
        return anchor;
    }
    anchor.child(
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
    pub layers_body: Rect,
    pub canvas: Rect,
    pub inspector: Rect,
    pub inspector_body: Rect,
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
            layers_body: rect("layers_body"),
            canvas: rect("canvas"),
            inspector: rect("inspector"),
            inspector_body: rect(crate::inspector_view::BODY_KEY),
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
            left: LeftHeader {
                filter: TextEdit::new("").with_placeholder("Filter"),
                count: Some("12".to_owned()),
                ..LeftHeader::default()
            },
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
        // The left header: the assets tab; the open Add Layer menu over a
        // focused filter with text; both at the panel's minimum width.
        let mut assets = model();
        assets.left.tab = LeftTab::Assets;
        let mut adding = model();
        adding.left.add_menu_open = true;
        adding.left.show_shy = true;
        adding.left.filter = TextEdit::new("dot").with_placeholder("Filter");
        adding.left.filter_focused = true;
        let mut narrow_layers = adding.clone();
        narrow_layers.sizes.left = 180.0;
        let mut narrow_assets = assets.clone();
        narrow_assets.sizes.left = 180.0;
        // Halfway through the reload pulse, the halo between dot and cell.
        let mut pulsing = model();
        pulsing.reload_pulse = 0.5;
        // A short success toast and a long failure that wraps.
        let mut done = model();
        done.toast = Some(("imported 2 asset(s)".to_owned(), ToastTone::Done));
        let mut failed = model();
        failed.toast = Some((
            "write-through failed: the program changed on disk while the edit was in \
             flight; reload and try again"
                .to_owned(),
            ToastTone::Failed,
        ));
        for variant in [
            model(),
            recovery,
            error,
            assets,
            adding,
            narrow_layers,
            narrow_assets,
            pulsing,
            done,
            failed,
        ] {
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
            ("show_shy", ShellMsg::ShowShy),
            ("add_layer", ShellMsg::ToggleAddMenu),
            ("layer_filter", ShellMsg::FocusFilter),
        ] {
            let got = crate::gui::click_key(&view, crate::theme::ui_theme(), (1600.0, 900.0), key);
            assert_eq!(got, vec![message], "{key}");
        }
        model.left.tab = LeftTab::Assets;
        let view = super::view(&model);
        for (key, message) in [
            ("asset_import", ShellMsg::Import),
            ("asset_list", ShellMsg::AssetView(AssetView::List)),
            ("asset_grid", ShellMsg::AssetView(AssetView::Grid)),
            ("asset_unused", ShellMsg::RemoveUnused),
        ] {
            let got = crate::gui::click_key(&view, crate::theme::ui_theme(), (1600.0, 900.0), key);
            assert_eq!(got, vec![message], "{key}");
        }
    }

    #[test]
    fn the_add_layer_menu_hangs_below_its_button_and_adds_each_kind() {
        let mut model = model();
        model.left.add_menu_open = true;
        let view = view(&model);
        let ui = crate::gui::headless(&view, crate::theme::ui_theme(), (1600.0, 900.0), 1.0);
        let rect = |key: &str| ui.layout().rect(ui.tree().find_key(key).expect(key));
        let (button, items) = (rect("add_layer"), rect("add_menu_items"));
        assert!(items.y >= button.bottom(), "{items:?} below {button:?}");
        let rows =
            &ui.tree().nodes[ui.tree().find_key("add_menu_items").expect("menu").index()].children;
        assert_eq!(rows.len(), AddKind::ALL.len());
        for (row, kind) in rows.iter().zip(AddKind::ALL) {
            let r = ui.layout().rect(*row);
            let position = ferrous_core::glam::Vec2::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
            let got =
                crate::gui::click_at(&view, crate::theme::ui_theme(), (1600.0, 900.0), position);
            assert_eq!(got, vec![ShellMsg::Add(kind)], "{kind:?}");
        }
    }

    #[test]
    fn the_file_and_view_items_dispatch_on_click() {
        for (open, key, expected) in [
            (
                OpenMenu::File,
                "file_menu_items",
                MenuAction::ALL.map(ShellMsg::File).to_vec(),
            ),
            (
                OpenMenu::View,
                "view_menu_items",
                ViewAction::ALL.map(ShellMsg::View).to_vec(),
            ),
        ] {
            let mut model = model();
            model.open_menu = open;
            let view = view(&model);
            let ui = crate::gui::headless(&view, crate::theme::ui_theme(), (1600.0, 900.0), 1.0);
            let rows: Vec<_> = ui.tree().nodes[ui.tree().find_key(key).expect(key).index()]
                .children
                .iter()
                .filter(|row| ui.tree().nodes[row.index()].interactive)
                .copied()
                .collect();
            assert_eq!(rows.len(), expected.len(), "{key}");
            for (row, message) in rows.into_iter().zip(expected) {
                let r = ui.layout().rect(row);
                let position =
                    ferrous_core::glam::Vec2::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
                let got = crate::gui::click_at(
                    &view,
                    crate::theme::ui_theme(),
                    (1600.0, 900.0),
                    position,
                );
                assert_eq!(got, vec![message], "{key}");
            }
        }
    }

    #[test]
    fn the_left_tabs_switch_the_panel() {
        let view = view(&model());
        let ui = crate::gui::headless(&view, crate::theme::ui_theme(), (1600.0, 900.0), 1.0);
        let tabs =
            &ui.tree().nodes[ui.tree().find_key("left_tabs").expect("tabs").index()].children;
        for (tab, which) in tabs.iter().zip(LeftTab::ALL) {
            let r = ui.layout().rect(*tab);
            let position = ferrous_core::glam::Vec2::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
            let got =
                crate::gui::click_at(&view, crate::theme::ui_theme(), (1600.0, 900.0), position);
            assert_eq!(got, vec![ShellMsg::LeftTab(which)], "{which:?}");
        }
    }

    #[test]
    fn the_reload_halo_grows_from_the_dot_to_its_cell() {
        let rect = |pulse: f32, key: &str| {
            let mut model = model();
            model.reload_pulse = pulse;
            let ui = crate::gui::headless(
                &view(&model),
                crate::theme::ui_theme(),
                (1600.0, 900.0),
                1.0,
            );
            ui.tree().find_key(key).map(|id| ui.layout().rect(id))
        };
        assert!(rect(0.0, "file_state_halo").is_none(), "no halo at rest");
        let cell = rect(1.0, "file_state_cell").expect("cell");
        let dot = rect(1.0, "file_state").expect("dot");
        let start = rect(1.0, "file_state_halo").expect("halo");
        assert!(
            (start.width - dot.width).abs() < 0.5,
            "{start:?} starts at the dot {dot:?}"
        );
        let late = rect(0.01, "file_state_halo").expect("halo");
        assert!(
            (late.width - cell.width).abs() < 0.5,
            "{late:?} ends at the cell {cell:?}"
        );
        assert!(
            (late.x + late.width / 2.0 - (dot.x + dot.width / 2.0)).abs() < 0.5,
            "the halo stays centred on the dot"
        );
    }

    #[test]
    fn the_toast_sits_above_the_status_bar_and_closes() {
        let mut model = model();
        model.toast = Some(("restored the backup".to_owned(), ToastTone::Done));
        let view = view(&model);
        let ui = crate::gui::headless(&view, crate::theme::ui_theme(), (1600.0, 900.0), 1.0);
        let rect = |key: &str| ui.layout().rect(ui.tree().find_key(key).expect(key));
        let (toast, status) = (rect("toast_stack"), rect("status_bar"));
        assert!(
            toast.bottom() <= status.y,
            "{toast:?} over the status bar {status:?}"
        );
        assert!(
            toast.right() <= status.right(),
            "{toast:?} inside the window"
        );
        // The close button is the only control in the toast.
        let close = ui
            .tree()
            .nodes
            .iter()
            .filter(|node| node.interactive)
            .map(|node| ui.layout().rect(node.id))
            .find(|r| {
                r.x >= toast.x
                    && r.right() <= toast.right()
                    && r.y >= toast.y
                    && r.bottom() <= toast.bottom()
            })
            .expect("a close button");
        let position = ferrous_core::glam::Vec2::new(
            close.x + close.width / 2.0,
            close.y + close.height / 2.0,
        );
        let got = crate::gui::click_at(&view, crate::theme::ui_theme(), (1600.0, 900.0), position);
        assert_eq!(got, vec![ShellMsg::DismissToast]);
    }

    #[test]
    fn a_menu_button_keeps_its_tree_path_open_or_closed() {
        // A button that moved to another path when its menu opened left its
        // hover and press state on the old one: closing the menu brought the
        // pressed look back and it stayed.
        let path = |model: &ShellModel, key: &str| {
            let ui =
                crate::gui::headless(&view(model), crate::theme::ui_theme(), (1600.0, 900.0), 1.0);
            let id = ui.tree().find_key(key).expect(key);
            ui.tree().nodes[id.index()].path_hash
        };
        let closed = model();
        for (key, open) in [("file_menu", OpenMenu::File), ("view_menu", OpenMenu::View)] {
            let mut opened = model();
            opened.open_menu = open;
            assert_eq!(path(&closed, key), path(&opened, key), "{key}");
        }
        let mut adding = model();
        adding.left.add_menu_open = true;
        assert_eq!(path(&closed, "add_layer"), path(&adding, "add_layer"));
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
