//! The start screen: recent projects, examples and the New project dialog.
//!
//! This module is pure state plus a `GUIMaker` view: it never reads the file
//! system. The application fills [`StartScreen::recents`] and `examples`,
//! paints [`view`] through a `GUIMaker` surface and handles the
//! [`StartAction`]s its messages carry with the [`crate::ProjectHost`]
//! (folder picker, project creation, open).
//!
//! The screen is `GUIMaker`'s launcher recipe (`recipe::start_screen`) and the
//! New project dialog is the `recipes::new_item_dialog` recipe, filled with
//! Motioner's content (T-GUI-0002). Nothing here names a position or a size:
//! the layout comes from `GUIMaker`'s rows, columns and tokens.

use std::path::PathBuf;

use guimaker::components::StateSpec;
use guimaker::components::{
    brand, button, callout, caption, dialog, form_row, icon_box, kbd, list, list_item, list_row,
    paragraph, section_heading, ButtonVariant, DialogSize,
};
use guimaker::icons::Icon;
use guimaker::prelude::{
    resp, Align, ColorRole, ControlSize, Direction, Element, Justify, ScrollAxes, SizeSpec,
    Spacing, Status, Tone, TypeRole,
};
use guimaker::style::{Cursor, Lines, Priority, Split};
use guimaker::theme::Duration;

use crate::text_field::{EditKey, TextEdit};
/// One recent project or example shown on the start screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartEntry {
    /// Project folder or example program.
    pub path: PathBuf,
    /// Display name.
    pub name: String,
    /// Secondary line: last opened, asset count or a one-line summary.
    pub detail: String,
    /// Whether the folder is gone (shown greyed with "remove").
    pub missing: bool,
    /// Hover tooltip, such as the full local opened date.
    pub tooltip: Option<String>,
}

impl StartEntry {
    /// A recent project entry.
    #[must_use]
    pub fn recent(path: PathBuf, name: String, detail: String, missing: bool) -> Self {
        Self {
            path,
            name,
            detail,
            missing,
            tooltip: None,
        }
    }

    /// Attaches a hover tooltip to the entry.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

/// Whether the start screen shows the home list or the New project dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    /// Recent projects and examples.
    Home,
    /// The New project form.
    New,
}

/// One editable field of the New project dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormField {
    /// Project name.
    Name,
    /// Parent folder.
    Location,
    /// Composition width.
    Width,
    /// Composition height.
    Height,
    /// Frame rate.
    Fps,
    /// Length in frames.
    Duration,
    /// Background colour.
    Background,
}

impl FormField {
    /// Every field in draw order.
    pub const ALL: [Self; 7] = [
        Self::Name,
        Self::Location,
        Self::Width,
        Self::Height,
        Self::Fps,
        Self::Duration,
        Self::Background,
    ];

    /// The field label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Location => "Location",
            Self::Width => "Width",
            Self::Height => "Height",
            Self::Fps => "FPS",
            Self::Duration => "Frames",
            Self::Background => "Background",
        }
    }
}

/// What the New project dialog asks the application to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProjectRequest {
    /// Project name.
    pub name: String,
    /// Parent folder where `<name>.motioner/` is created.
    pub location: PathBuf,
    /// Composition width.
    pub width: u32,
    /// Composition height.
    pub height: u32,
    /// Frame rate.
    pub fps: u32,
    /// Length in frames.
    pub duration: i64,
    /// Background colour as `#rrggbb`.
    pub background: String,
}

/// What a click or key on the start screen asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartAction {
    /// Show the New project dialog.
    NewProject,
    /// Ask the application for a folder, then open it.
    OpenProject,
    /// Ask the application for a parent folder for the form.
    Browse,
    /// Create the project described by the form.
    Create,
    /// Return to the home list.
    Cancel,
    /// Open a recent project.
    OpenRecent(usize),
    /// Forget a recent project.
    ForgetRecent(usize),
    /// Open an example program.
    OpenExample(usize),
    /// Close the window.
    Quit,
}

/// The editable New project form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProjectForm {
    /// Project name.
    pub name: TextEdit,
    /// Parent folder.
    pub location: TextEdit,
    /// Width in pixels.
    pub width: TextEdit,
    /// Height in pixels.
    pub height: TextEdit,
    /// Frame rate.
    pub fps: TextEdit,
    /// Length in frames.
    pub duration: TextEdit,
    /// Background colour.
    pub background: TextEdit,
}

impl Default for NewProjectForm {
    fn default() -> Self {
        Self {
            name: TextEdit::new("Untitled"),
            location: TextEdit::new(String::new()),
            width: TextEdit::new("1920"),
            height: TextEdit::new("1080"),
            fps: TextEdit::new("60"),
            duration: TextEdit::new("300"),
            background: TextEdit::new("#000000"),
        }
    }
}

impl NewProjectForm {
    /// The editable text of `field`.
    #[must_use]
    pub fn field(&self, field: FormField) -> &TextEdit {
        match field {
            FormField::Name => &self.name,
            FormField::Location => &self.location,
            FormField::Width => &self.width,
            FormField::Height => &self.height,
            FormField::Fps => &self.fps,
            FormField::Duration => &self.duration,
            FormField::Background => &self.background,
        }
    }

    fn field_mut(&mut self, field: FormField) -> &mut TextEdit {
        match field {
            FormField::Name => &mut self.name,
            FormField::Location => &mut self.location,
            FormField::Width => &mut self.width,
            FormField::Height => &mut self.height,
            FormField::Fps => &mut self.fps,
            FormField::Duration => &mut self.duration,
            FormField::Background => &mut self.background,
        }
    }

    /// Parses the form into a request, naming the first invalid field.
    ///
    /// # Errors
    ///
    /// Returns a human-readable message for an empty name, an empty location,
    /// a non-positive size, rate or length, or an invalid colour.
    pub fn request(&self) -> Result<NewProjectRequest, String> {
        let name = self.name.text().trim().to_owned();
        if name.is_empty() {
            return Err("the project needs a name".to_owned());
        }
        let location = self.location.text().trim();
        if location.is_empty() {
            return Err("choose a location for the project".to_owned());
        }
        let width = positive_u32(self.width.text(), "width")?;
        let height = positive_u32(self.height.text(), "height")?;
        let fps = positive_u32(self.fps.text(), "frame rate")?;
        let duration = self
            .duration
            .text()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| "frames must be a positive whole number".to_owned())?;
        let background = self.background.text().trim().to_owned();
        if !valid_hex_color(&background) {
            return Err("background must be #rrggbb".to_owned());
        }
        Ok(NewProjectRequest {
            name,
            location: PathBuf::from(location),
            width,
            height,
            fps,
            duration,
            background,
        })
    }
}

fn positive_u32(text: &str, what: &str) -> Result<u32, String> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("{what} must be a positive whole number"))
}

/// Whether `text` is `#rrggbb`.
#[must_use]
pub fn valid_hex_color(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The start screen state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartScreen {
    /// Recent projects, most recent first.
    pub recents: Vec<StartEntry>,
    /// Shipped examples.
    pub examples: Vec<StartEntry>,
    /// Home list or New project dialog.
    pub mode: Option<StartMode>,
    /// The New project form (kept while the dialog is closed).
    pub form: NewProjectForm,
    /// Focused form field.
    pub focused: Option<FormField>,
    /// Last creation error.
    pub error: Option<String>,
}

impl StartScreen {
    /// A start screen with `recents` and `examples`.
    #[must_use]
    pub fn new(recents: Vec<StartEntry>, examples: Vec<StartEntry>) -> Self {
        Self {
            recents,
            examples,
            mode: Some(StartMode::Home),
            form: NewProjectForm::default(),
            focused: None,
            error: None,
        }
    }

    /// The current mode (`Home` when unset).
    #[must_use]
    pub fn mode(&self) -> StartMode {
        self.mode.unwrap_or(StartMode::Home)
    }

    /// Makes `field` the focused one and selects its text.
    pub fn focus(&mut self, field: FormField) {
        self.focused = Some(field);
        self.form.field_mut(field).select_all_in_place();
    }

    /// Applies one editing key to the focused field.
    ///
    /// Returns `true` when the key changed the field.
    pub fn edit_key(&mut self, key: EditKey, shift: bool) -> bool {
        let Some(field) = self.focused else {
            return false;
        };
        self.form.field_mut(field).key(key, shift);
        true
    }

    /// Inserts typed text into the focused field.
    pub fn type_char(&mut self, ch: char) {
        let Some(field) = self.focused else {
            return;
        };
        if ch.is_control() {
            return;
        }
        self.form.field_mut(field).insert_char(ch);
        self.error = None;
    }

    /// Moves the focus to the next field (`forward`) or the previous one,
    /// wrapping, and selects its text.
    pub fn cycle_focus(&mut self, forward: bool) {
        let count = FormField::ALL.len();
        let index = self
            .focused
            .and_then(|field| FormField::ALL.iter().position(|item| *item == field));
        let next = match (index, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
        };
        self.focus(FormField::ALL[next]);
    }
}

/// What the start screen's `GUIMaker` view emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMsg {
    /// Run a start-screen action.
    Action(StartAction),
    /// Focus a form field (a click on it).
    Focus(FormField),
}

/// The start screen as a `GUIMaker` view: the home list, and the New project
/// dialog over it while the form is open.
#[must_use]
pub fn view(screen: &StartScreen) -> Element<StartMsg> {
    let home = home(screen);
    if screen.mode() == StartMode::Home {
        return home;
    }
    Element::stack()
        .key("start_stack")
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .child(home)
        .child(new_project_dialog(screen))
}

/// The launcher: a brand header with the two primary actions, recent projects
/// and examples side by side (stacked on a narrow window), and a shortcut
/// footer.
fn home(screen: &StartScreen) -> Element<StartMsg> {
    let actions = Element::row()
        .key("start_actions")
        .gap(Spacing::S2)
        .align(Align::Center)
        .child(
            button(
                "Open project",
                ButtonVariant::Secondary,
                StartMsg::Action(StartAction::OpenProject),
            )
            .key("open_project"),
        )
        .child(
            button(
                "New project",
                ButtonVariant::Primary,
                StartMsg::Action(StartAction::NewProject),
            )
            .key("new_project"),
        );
    let header = Element::row()
        .key("header")
        .gap(resp![Xs: Spacing::S3, Md: Spacing::S4])
        // Stretch, not centre: the brand and the action row then share both
        // edges instead of sitting two pixels apart.
        .align(Align::Stretch)
        .justify(Justify::SpaceBetween)
        .flow_wrap()
        .child(brand("Motioner", "Program-first motion graphics and video"))
        .child(actions);

    let root = Element::column()
        .key("start")
        .align(Align::Stretch)
        .width(SizeSpec::Fill)
        .height(SizeSpec::Fill)
        .bg(ColorRole::Bg)
        .pad(resp![Xs: Spacing::S4, Md: Spacing::S6, Lg: Spacing::S8])
        .gap(resp![Xs: Spacing::S4, Lg: Spacing::S6])
        .child(header);
    // Each column scrolls on its own, side by side (Lg and up) or stacked,
    // and the footer stays on screen.
    let body = Element::row()
        .key("body")
        .align(Align::Stretch)
        .gap(resp![Xs: Spacing::S6, Lg: Spacing::S8])
        .direction(resp![Xs: Direction::Column, Lg: Direction::Row])
        .min_height(Spacing::S0)
        .grow()
        .child(slot(recents(screen), Split::LEADING))
        .child(slot(examples(screen), Split::TRAILING));
    root.child(Element::divider()).child(body).child(footer())
}

/// One body column: full width when stacked, a fraction of the row when side
/// by side, and always its own vertical scroll.
///
/// Scrolling drops the automatic minimum height, so the column always fits
/// the body: side by side it takes the row's height, stacked it shares the
/// body's height with the other column. Nothing here depends on a second
/// node's breakpoint, so there is no window size at which the body and its
/// columns disagree about the arrangement.
fn slot(content: Element<StartMsg>, fraction: f32) -> Element<StartMsg> {
    Element::column()
        .align(Align::Stretch)
        .width(resp![Xs: SizeSpec::Fill, Lg: SizeSpec::Fraction(fraction)])
        .scroll_axes(ScrollAxes::Vertical)
        .child(content)
}

/// The recent projects: one keyed list row each, a missing folder greyed with
/// a remove action instead of opening.
fn recents(screen: &StartScreen) -> Element<StartMsg> {
    let column = Element::column()
        .key("recent")
        .align(Align::Stretch)
        .gap(Spacing::S3)
        .width(SizeSpec::Fill)
        .child(section_heading::<StartMsg>("Recent projects"));
    // An open that failed (a moved folder, an unreadable project) is reported
    // above the list it came from.
    let column = match (&screen.error, screen.mode()) {
        (Some(error), StartMode::Home) => column.child(
            callout(
                Status::Danger,
                "That did not work",
                error,
                std::iter::empty(),
            )
            .key("start_error"),
        ),
        _ => column,
    };
    if screen.recents.is_empty() {
        return column.child(
            paragraph::<StartMsg>(
                "No recent projects yet. Create one to get started.",
                TypeRole::Body,
                Tone::Muted,
                Lines::TWO,
            )
            .key("recent_empty"),
        );
    }
    let rows = screen.recents.iter().enumerate().map(|(index, entry)| {
        // The recipe's card row: name, then where it lives, then when it was
        // last opened. A missing folder still opens (and reports why it
        // cannot); its trailing action forgets it.
        let row = if entry.missing {
            list_row::<StartMsg>(entry.name.as_str(), entry.detail.as_str(), "Missing").child(
                button(
                    "Remove",
                    ButtonVariant::Ghost,
                    StartMsg::Action(StartAction::ForgetRecent(index)),
                )
                .key("forget"),
            )
        } else {
            list_row::<StartMsg>(
                entry.name.as_str(),
                crate::project_path_text(&entry.path),
                entry.detail.as_str(),
            )
        };
        let row = row
            .key_id(index as u64)
            .hover_bg(ColorRole::SurfaceRaised)
            .cursor(Cursor::Pointer)
            .transition(Duration::Fast)
            .on_click(StartMsg::Action(StartAction::OpenRecent(index)));
        match &entry.tooltip {
            Some(tooltip) => row.tooltip(tooltip.as_str()),
            None => row,
        }
    });
    column.child(
        Element::column()
            .key("recent_list")
            .align(Align::Stretch)
            .gap(Spacing::S2)
            .children(rows),
    )
}

/// The shipped examples as a keyed list.
fn examples(screen: &StartScreen) -> Element<StartMsg> {
    let column = Element::column()
        .key("examples")
        .align(Align::Stretch)
        .gap(Spacing::S3)
        .width(SizeSpec::Fill)
        .child(section_heading::<StartMsg>("Examples"));
    if screen.examples.is_empty() {
        return column.child(
            paragraph::<StartMsg>(
                "No examples were found next to the application.",
                TypeRole::Body,
                Tone::Muted,
                Lines::TWO,
            )
            .key("examples_empty"),
        );
    }
    let rows = screen.examples.iter().enumerate().map(|(index, entry)| {
        list_item(
            Some(entry_icon(Icon::Play)),
            &entry.name,
            Some(&entry.detail),
            None,
            false,
            StartMsg::Action(StartAction::OpenExample(index)),
        )
        .key_id(index as u64)
    });
    column.child(list(rows).key("example_list"))
}

/// A list row's leading icon in the faint tone.
fn entry_icon(icon: Icon) -> Element<StartMsg> {
    icon_box(icon, ControlSize::Md, StateSpec::tone(Tone::Faint))
}

/// The keyboard shortcuts as key caps.
fn footer() -> Element<StartMsg> {
    let hint = |keys: &'static str, label: &'static str| {
        Element::row()
            .gap(Spacing::S2)
            .align(Align::Center)
            .child(kbd::<StartMsg>(keys))
            .child(caption::<StartMsg>(label).priority(Priority::SHRINK))
    };
    Element::row()
        .key("footer")
        .gap(Spacing::S4)
        .align(Align::Center)
        .justify(Justify::Center)
        .flow_wrap()
        .child(hint("Ctrl+N", "New project").key("hint_new"))
        .child(hint("Ctrl+O", "Open project").key("hint_open"))
        .child(hint("Esc", "Close").key("hint_close"))
}

/// The New project dialog: the `new_item_dialog` recipe with Motioner's form.
fn new_project_dialog(screen: &StartScreen) -> Element<StartMsg> {
    let form = &screen.form;
    let field = |which: FormField| {
        form.field(which)
            .view(screen.focused == Some(which), StartMsg::Focus(which))
            .key(field_key(which))
    };
    let size = Element::row()
        .key("size")
        .gap(Spacing::S2)
        .align(Align::Center)
        .width(SizeSpec::Fill)
        .child(field(FormField::Width).width(SizeSpec::Fill))
        .child(caption::<StartMsg>("×"))
        .child(field(FormField::Height).width(SizeSpec::Fill));
    let location = Element::row()
        .key("location")
        .gap(Spacing::S2)
        .align(Align::Center)
        .width(SizeSpec::Fill)
        .child(field(FormField::Location).width(SizeSpec::Fill))
        .child(
            button(
                "Browse…",
                ButtonVariant::Secondary,
                StartMsg::Action(StartAction::Browse),
            )
            .key("browse"),
        );
    let body = Element::column()
        .key("new_project_form")
        .align(Align::Stretch)
        .gap(Spacing::S4)
        .child(form_row("Name", field(FormField::Name), None, true))
        .child(form_row("Location", location, Some("Parent folder"), true))
        .child(form_row("Size", size, Some("In pixels"), true))
        .child(form_row(
            "Frame rate",
            field(FormField::Fps),
            Some("Per second"),
            true,
        ))
        .child(form_row(
            "Duration",
            field(FormField::Duration),
            Some("In frames"),
            true,
        ))
        .child(form_row(
            "Background",
            field(FormField::Background),
            Some("Hex colour"),
            true,
        ));
    // The error sits after the form, not among its rows, so the rows stay
    // one family with one radius.
    let mut content = Element::column()
        .key("new_project_content")
        .align(Align::Stretch)
        .gap(Spacing::S4)
        .child(body);
    if let Some(error) = &screen.error {
        content = content.child(
            callout(Status::Danger, "Check the form", error, std::iter::empty()).key("form_error"),
        );
    }
    dialog(
        "New project",
        content,
        [
            button(
                "Cancel",
                ButtonVariant::Secondary,
                StartMsg::Action(StartAction::Cancel),
            )
            .key("cancel"),
            button(
                "Create",
                ButtonVariant::Primary,
                StartMsg::Action(StartAction::Create),
            )
            .key("create"),
        ],
        DialogSize::Md,
    )
}

/// A stable key per form field, so focus and hover survive a rebuild.
const fn field_key(field: FormField) -> &'static str {
    match field {
        FormField::Name => "name",
        FormField::Location => "location_field",
        FormField::Width => "width",
        FormField::Height => "height",
        FormField::Fps => "fps",
        FormField::Duration => "duration",
        FormField::Background => "background",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(recents: usize, examples: usize) -> StartScreen {
        let entry = |index: usize, missing: bool| StartEntry {
            path: PathBuf::from(format!("C:/work/p{index}.motioner")),
            name: format!("Project {index}"),
            detail: if missing {
                format!("missing: C:/work/p{index}.motioner")
            } else {
                "last opened Nov 18".to_owned()
            },
            missing,
            tooltip: None,
        };
        StartScreen::new(
            (0..recents).map(|index| entry(index, index == 1)).collect(),
            (0..examples)
                .map(|index| StartEntry {
                    detail: "example program".to_owned(),
                    ..entry(index, false)
                })
                .collect(),
        )
    }

    /// Every size and scale the captures use, as (physical size, scale).
    const SIZES: [((f32, f32), f32); 4] = [
        ((1280.0, 800.0), 1.0),
        ((1280.0, 800.0), 1.5),
        ((1920.0, 1080.0), 1.0),
        ((1920.0, 1080.0), 1.5),
    ];

    fn findings(view: &Element<StartMsg>) -> Vec<String> {
        let mut out = Vec::new();
        for ((width, height), scale) in SIZES {
            let ui = crate::gui::headless(
                view,
                crate::theme::ui_theme(),
                (width / scale, height / scale),
                scale,
            );
            for finding in guimaker::lint::lint(&ui) {
                out.push(format!("{width}x{height}@{scale}: {finding:?}"));
            }
        }
        out
    }

    #[test]
    fn the_home_screen_is_lint_clean_at_every_capture_size() {
        for (recents, examples) in [(0, 0), (8, 6), (20, 6)] {
            let found = findings(&view(&screen(recents, examples)));
            assert!(found.is_empty(), "{recents}/{examples}: {found:#?}");
        }
        let mut failed = screen(8, 6);
        failed.error = Some("the project folder is gone".to_owned());
        let found = findings(&view(&failed));
        assert!(found.is_empty(), "with an error: {found:#?}");
    }

    #[test]
    fn every_form_label_sits_beside_its_field_without_overlap() {
        let mut screen = screen(8, 6);
        screen.mode = Some(StartMode::New);
        let view = view(&screen);
        for ((width, height), scale) in SIZES {
            let ui = crate::gui::headless(
                &view,
                crate::theme::ui_theme(),
                (width / scale, height / scale),
                scale,
            );
            let form = ui.tree().find_key("new_project_form").expect("form");
            let rows = ui.tree().nodes[form.index()].children.clone();
            assert_eq!(
                rows.len(),
                FormField::ALL.len() - 1,
                "size holds two fields"
            );
            for row in rows {
                let children = &ui.tree().nodes[row.index()].children;
                let label = ui.layout().rect(children[0]);
                let control = ui.layout().rect(children[1]);
                assert!(
                    label.right() <= control.x,
                    "label {label:?} overlaps control {control:?} at {width}x{height}@{scale}"
                );
            }
        }
    }

    #[test]
    fn the_new_project_dialog_is_lint_clean_at_every_capture_size() {
        let mut screen = screen(8, 6);
        screen.mode = Some(StartMode::New);
        screen.focus(FormField::Name);
        let found = findings(&view(&screen));
        assert!(found.is_empty(), "{found:#?}");
        screen.error = Some("choose a location for the project".to_owned());
        let found = findings(&view(&screen));
        assert!(found.is_empty(), "{found:#?}");
    }

    /// Clicks the centre of the first node keyed `key` at 1280x800 and
    /// returns the messages.
    fn click(view: &Element<StartMsg>, key: &str) -> Vec<StartMsg> {
        crate::gui::click_key(view, crate::theme::ui_theme(), (1280.0, 800.0), key)
    }

    #[test]
    fn clicking_a_form_field_focuses_it_and_keeps_the_dialog_open() {
        let mut screen = screen(2, 1);
        screen.mode = Some(StartMode::New);
        let view = view(&screen);
        for (key, field) in [
            ("name", FormField::Name),
            ("location_field", FormField::Location),
            ("width", FormField::Width),
            ("background", FormField::Background),
        ] {
            assert_eq!(click(&view, key), vec![StartMsg::Focus(field)], "{key}");
        }
        assert_eq!(
            click(&view, "create"),
            vec![StartMsg::Action(StartAction::Create)]
        );
        assert_eq!(
            click(&view, "cancel"),
            vec![StartMsg::Action(StartAction::Cancel)]
        );
        assert_eq!(
            click(&view, "browse"),
            vec![StartMsg::Action(StartAction::Browse)]
        );
    }

    #[test]
    fn home_actions_and_rows_emit_their_actions() {
        let view = view(&screen(3, 2));
        assert_eq!(
            click(&view, "new_project"),
            vec![StartMsg::Action(StartAction::NewProject)]
        );
        assert_eq!(
            click(&view, "open_project"),
            vec![StartMsg::Action(StartAction::OpenProject)]
        );
        // Recent 1 is missing: its Remove action wins over the row.
        assert_eq!(
            click(&view, "forget"),
            vec![StartMsg::Action(StartAction::ForgetRecent(1))]
        );
    }

    #[test]
    fn the_new_project_card_is_opaque_and_holds_its_actions() {
        let mut screen = screen(8, 6);
        screen.mode = Some(StartMode::New);
        screen.error = Some("choose a location for the project".to_owned());
        let view = view(&screen);
        for ((width, height), scale) in SIZES {
            let ui = crate::gui::headless(
                &view,
                crate::theme::ui_theme(),
                (width / scale, height / scale),
                scale,
            );
            let card_id = ui.tree().find_key("dialog_card").expect("card");
            let card = ui.layout().rect(card_id);
            assert_eq!(
                ui.tree().nodes[card_id.index()].style.bg,
                Some(ColorRole::SurfaceRaised),
                "the card draws a surface"
            );
            for key in ["create", "cancel"] {
                let rect = ui.layout().rect(ui.tree().find_key(key).expect(key));
                assert!(
                    rect.x >= card.x
                        && rect.right() <= card.right()
                        && rect.y >= card.y
                        && rect.bottom() <= card.bottom(),
                    "{key} {rect:?} inside card {card:?} at {width}x{height}@{scale}"
                );
            }
        }
    }

    #[test]
    fn a_form_parses_into_a_request_and_names_the_bad_field() {
        let mut form = NewProjectForm {
            location: TextEdit::new("C:/work"),
            ..NewProjectForm::default()
        };
        let request = form.request().unwrap();
        assert_eq!(request.name, "Untitled");
        assert_eq!((request.width, request.height), (1920, 1080));
        form.fps = TextEdit::new("0");
        assert!(form.request().unwrap_err().contains("frame rate"));
        form.fps = TextEdit::new("60");
        form.background = TextEdit::new("black");
        assert!(form.request().unwrap_err().contains("background"));
    }

    #[test]
    fn typing_goes_to_the_focused_field() {
        let mut screen = StartScreen::new(Vec::new(), Vec::new());
        screen.mode = Some(StartMode::New);
        screen.focus(FormField::Name);
        assert!(screen.edit_key(EditKey::Backspace, false));
        screen.type_char('D');
        assert_eq!(screen.form.name.text(), "D");
    }

    #[test]
    fn tab_cycles_the_focus_through_every_field() {
        let mut screen = StartScreen::new(Vec::new(), Vec::new());
        screen.cycle_focus(true);
        assert_eq!(screen.focused, Some(FormField::Name));
        screen.cycle_focus(false);
        assert_eq!(screen.focused, Some(FormField::Background));
        screen.cycle_focus(true);
        assert_eq!(screen.focused, Some(FormField::Name));
    }
}

#[cfg(test)]
mod resize_tests {
    use super::*;
    use guimaker::{Frame, Ui};
    use guimaker_ferrous::FerrousTextSystem;

    fn screen() -> StartScreen {
        let entry = |index: usize| StartEntry {
            path: PathBuf::from(format!("C:/work/p{index}.motioner")),
            name: format!("Project {index}"),
            detail: "last opened Nov 18".to_owned(),
            missing: false,
            tooltip: None,
        };
        StartScreen::new((0..12).map(entry).collect(), (0..14).map(entry).collect())
    }

    fn commands(ui: &mut Ui<StartMsg>, screen: &StartScreen) -> Vec<String> {
        let mut frame = Frame::new();
        let mut text = FerrousTextSystem::new();
        ui.paint(&view(screen), &mut frame, &mut text);
        frame
            .display_list
            .commands
            .iter()
            .map(|command| format!("{command:?}"))
            .collect()
    }

    /// Maximising the window paints what opening it maximised paints.
    #[test]
    fn a_maximised_start_screen_matches_a_fresh_one() {
        let screen = screen();
        let size = |w: f32, h: f32| guimaker::geom::Size::new(w, h);
        let mut resized = Ui::new(crate::theme::ui_theme());
        resized.set_viewport(size(1600.0, 900.0), 1.0);
        let _ = commands(&mut resized, &screen);
        resized.set_viewport(size(1920.0, 1080.0), 1.0);
        let after = commands(&mut resized, &screen);

        let mut fresh = Ui::new(crate::theme::ui_theme());
        fresh.set_viewport(size(1920.0, 1080.0), 1.0);
        assert!(after == commands(&mut fresh, &screen));
    }
}

#[cfg(test)]
mod hit_sweep {
    use super::*;
    use guimaker::{Frame, Ui};
    use guimaker_ferrous::FerrousTextSystem;

    fn screen(new: bool) -> StartScreen {
        let entry = |index: usize| StartEntry {
            path: PathBuf::from(format!("C:/work/p{index}.motioner")),
            name: format!("Project {index}"),
            detail: if index == 1 {
                format!("missing: C:/work/p{index}.motioner")
            } else {
                "last opened Nov 18".to_owned()
            },
            missing: index == 1,
            tooltip: None,
        };
        let mut screen =
            StartScreen::new((0..12).map(entry).collect(), (0..14).map(entry).collect());
        if new {
            screen.mode = Some(StartMode::New);
        }
        screen
    }

    #[test]
    fn every_interactive_centre_hits_its_node() {
        let mut report = Vec::new();
        for new in [false, true] {
            for ((w, h), scale) in [
                ((1280.0, 800.0), 1.0),
                ((1280.0, 800.0), 1.5),
                ((1920.0, 1080.0), 1.0),
                ((1920.0, 1080.0), 1.5),
            ] {
                let screen = screen(new);
                let mut ui = Ui::new(crate::theme::ui_theme());
                ui.set_viewport(guimaker::geom::Size::new(w / scale, h / scale), scale);
                let mut frame = Frame::new();
                let mut text = FerrousTextSystem::new();
                ui.paint(&view(&screen), &mut frame, &mut text);
                let nodes: Vec<_> = ui
                    .tree()
                    .nodes
                    .iter()
                    .filter(|node| node.interactive)
                    .map(|node| (node.id, node.key.clone()))
                    .collect();
                let visible: Vec<_> = ui.hit_index().nodes.clone();
                for (id, key) in nodes {
                    let Some((_, rect)) = visible.iter().find(|(node, _)| *node == id) else {
                        continue;
                    };
                    let centre = ferrous_core::glam::Vec2::new(
                        rect.x + rect.width / 2.0,
                        rect.y + rect.height / 2.0,
                    );
                    let generation = ui.hit_index().generation();
                    let hit = ui.hit_index_mut().pick(centre, generation);
                    // A hit on the node itself or on a child drawn over it is
                    // right; a hit on one of its ancestors means the node
                    // can never be clicked.
                    let is_ancestor = hit.is_some_and(|hit| {
                        let mut parent = ui.tree().node(id).and_then(|node| node.parent);
                        while let Some(current) = parent {
                            if current == hit {
                                return true;
                            }
                            parent = ui.tree().node(current).and_then(|node| node.parent);
                        }
                        false
                    });
                    if hit.is_none() || is_ancestor {
                        let hit_key = hit
                            .and_then(|hit| ui.tree().node(hit))
                            .map(|node| node.key.clone());
                        report.push(format!(
                            "new={new} {w}x{h}@{scale}: {key:?} centre {centre:?} hit {hit_key:?}"
                        ));
                    }
                }
            }
        }
        assert!(report.is_empty(), "{}", report.join("\n"));
    }
}

#[cfg(test)]
mod layout_sweep {
    use super::*;

    const WINDOWS: [(f32, f32); 7] = [
        (800.0, 600.0),
        (1024.0, 768.0),
        (1280.0, 720.0),
        (1366.0, 768.0),
        (1600.0, 900.0),
        (2560.0, 1440.0),
        (3840.0, 2160.0),
    ];
    const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

    fn screen(new: bool, recents: usize) -> StartScreen {
        let entry = |index: usize| StartEntry {
            path: PathBuf::from(format!(
                "C:/Users/someone/projects/client/p{index}.motioner"
            )),
            name: format!("Project number {index}"),
            detail: if index == 1 {
                format!("missing: C:/Users/someone/projects/client/p{index}.motioner")
            } else {
                "last opened Nov 18".to_owned()
            },
            missing: index == 1,
            tooltip: None,
        };
        let mut screen = StartScreen::new(
            (0..recents).map(entry).collect(),
            (0..14).map(entry).collect(),
        );
        if new {
            screen.mode = Some(StartMode::New);
            screen.focus(FormField::Name);
        }
        screen
    }

    #[test]
    fn the_start_screen_lays_out_cleanly_at_every_window_and_scale() {
        let mut report = Vec::new();
        for new in [false, true] {
            for recents in [0, 3, 30] {
                let view = view(&screen(new, recents));
                for (w, h) in WINDOWS {
                    for scale in SCALES {
                        let logical = (w / scale, h / scale);
                        if logical.0 < 480.0 || logical.1 < 360.0 {
                            continue;
                        }
                        let ui =
                            crate::gui::headless(&view, crate::theme::ui_theme(), logical, scale);
                        for finding in guimaker::lint::lint(&ui) {
                            report.push(format!(
                                "new={new} r={recents} {w}x{h}@{scale}: {finding:?}"
                            ));
                        }
                    }
                }
            }
        }
        report.sort();
        report.dedup();
        assert!(
            report.is_empty(),
            "{} findings:\n{}",
            report.len(),
            report.join("\n")
        );
    }
}

#[cfg(test)]
mod input_cost {
    use super::*;
    use guimaker::input::{InputEvent, PointerButton, ScrollKind};
    use guimaker::{Frame, Ui};
    use guimaker_ferrous::FerrousTextSystem;
    use std::time::Instant;

    /// Prints the cost of routing pointer input on a busy start screen.
    /// Run in release: `cargo test --release -p motioner_ui input_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn pointer_input_costs() {
        let entry = |index: usize| StartEntry {
            path: PathBuf::from(format!("C:/work/p{index}.motioner")),
            name: format!("Project {index}"),
            detail: "last opened Nov 18".to_owned(),
            missing: false,
            tooltip: None,
        };
        let screen = StartScreen::new((0..30).map(entry).collect(), (0..14).map(entry).collect());
        let view_tree = view(&screen);
        let mut ui = Ui::new(crate::theme::ui_theme());
        ui.set_viewport(guimaker::geom::Size::new(1920.0, 1080.0), 1.0);
        let mut frame = Frame::new();
        let mut text = FerrousTextSystem::new();
        ui.paint(&view_tree, &mut frame, &mut text);
        let pos = |i: usize| {
            ferrous_core::glam::Vec2::new(100.0 + (i % 700) as f32, 150.0 + (i % 800) as f32)
        };

        let n = 20_000;
        let start = Instant::now();
        let mut changes = 0;
        for i in 0..n {
            if ui.event_can_change_paint(&InputEvent::PointerMoved { position: pos(i) }) {
                changes += 1;
            }
        }
        let predict = start.elapsed().as_nanos() as f64 / n as f64;

        let n2 = 2_000;
        let start = Instant::now();
        for i in 0..n2 {
            ui.push_event(InputEvent::PointerMoved {
                position: pos(i * 7),
            });
            ui.paint(&view_tree, &mut frame, &mut text);
        }
        let hover_frame = start.elapsed().as_nanos() as f64 / n2 as f64;

        let start = Instant::now();
        for i in 0..n2 {
            let position = pos(i * 3);
            ui.push_event(InputEvent::PointerDown {
                position,
                button: PointerButton::Primary,
            });
            ui.push_event(InputEvent::PointerUp {
                position,
                button: PointerButton::Primary,
            });
            ui.paint(&view_tree, &mut frame, &mut text);
        }
        let click_frame = start.elapsed().as_nanos() as f64 / n2 as f64;

        let start = Instant::now();
        for i in 0..n2 {
            let delta = if (i / 50) % 2 == 0 { -1.0 } else { 1.0 };
            ui.push_event(InputEvent::Wheel {
                position: ferrous_core::glam::Vec2::new(300.0, 400.0),
                delta: ferrous_core::glam::Vec2::new(0.0, delta),
                kind: ScrollKind::Line,
            });
            ui.paint(&view_tree, &mut frame, &mut text);
        }
        let wheel_frame = start.elapsed().as_nanos() as f64 / n2 as f64;

        let start = Instant::now();
        for _ in 0..n2 {
            ui.paint(&view_tree, &mut frame, &mut text);
        }
        let idle_frame = start.elapsed().as_nanos() as f64 / n2 as f64;
        let start = Instant::now();
        for _ in 0..n2 {
            let fresh = view(&screen);
            ui.paint(&fresh, &mut frame, &mut text);
        }
        let rebuild_frame = start.elapsed().as_nanos() as f64 / n2 as f64;
        println!(
            "nodes {} | predict move {predict:.0} ns ({changes}/{n} need a frame) | hover+paint {:.1} us | click+paint {:.1} us | wheel+paint {:.1} us | idle paint {:.1} us | view()+paint {:.1} us",
            ui.tree().nodes.len(),
            hover_frame / 1000.0,
            click_frame / 1000.0,
            wheel_frame / 1000.0,
            idle_frame / 1000.0,
            rebuild_frame / 1000.0,
        );
    }
}
