//! Project-level actions of the window: the start screen, opening and
//! closing projects, saving copies and the File menu.
//!
//! All file-system work goes through [`crate::ProjectHost`]; this module only
//! swaps sessions and keeps the painter caches honest.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ferrous_engine::{AppContext, KeyCode, MouseButton};

use super::PreviewApp;
use crate::command::Command;
use crate::editor::{EditMode, Editor};
use crate::layout::MenuAction;
use crate::start::{NewProjectRequest, StartAction, StartMode, StartMsg, StartScreen};
use crate::PreviewSession;

impl PreviewApp {
    /// The window title: the project name, or "Motioner" on the start screen,
    /// with a dot while a write is pending.
    #[must_use]
    pub(crate) fn window_title(&self) -> String {
        if self.start.is_some() {
            return "Motioner".to_owned();
        }
        let path = self.editor.session().path();
        let name = crate::project_display_name(path);
        if self.editor.session().is_dirty() {
            format!("• {name} — Motioner")
        } else {
            format!("{name} — Motioner")
        }
    }

    /// The project host, when the application supplied one.
    pub(crate) fn host(&self) -> Option<std::rc::Rc<dyn crate::ProjectHost>> {
        self.host.clone()
    }

    fn metrics(&self) -> Arc<dyn motioner_core::TextMetrics> {
        self.options
            .text_metrics
            .clone()
            .unwrap_or_else(|| Arc::new(motioner_core::NoTextMetrics))
    }

    /// Opens `path` (folder, manifest or program) as the current project.
    pub(crate) fn open_composition(&mut self, path: &Path) {
        if let Some(host) = self.host() {
            host.audio_stop();
        }
        self.audio_started = false;
        self.audio_aligned = false;
        self.last_scrub_audio = None;
        let Some(host) = self.host() else {
            self.report("opening a project needs the desktop application");
            return;
        };
        let composition = match host.open_project(path) {
            Ok(composition) => composition,
            Err(message) => {
                self.report(&message);
                return;
            }
        };
        // Prompt 17 S2: the document's faces (and the measurer that parses
        // them lazily) exist only once a document is open.
        let fonts = host.fonts(&composition);
        let metrics: Arc<dyn motioner_core::TextMetrics> =
            Arc::new(motioner_render::CpuTextMetrics::new(fonts.clone()));
        let mut session = PreviewSession::new(&composition);
        session.set_text_metrics(Arc::clone(&metrics));
        session.set_image_resolver(host.images(&composition));
        if let Some(videos) = host.videos(&composition) {
            session.set_video_resolver(videos);
        }
        session.set_asset_resolver(host.asset_resolver(&composition));
        let _ = session.reload();
        let mut families: Vec<String> =
            fonts.faces().map(|(family, _)| family.to_owned()).collect();
        families.sort();
        families.dedup();
        if let Err(error) = self.editor.replace_session(session) {
            self.report(&error.message);
            return;
        }
        self.editor.set_font_families(families);
        self.editor.set_edit_mode(if host.edit_mode(&composition) {
            EditMode::Overrides
        } else {
            EditMode::Code
        });
        // Offer the one-time conversion when the file already has overrides.
        self.bake_offer = !self.editor.session().overrides().is_empty();
        self.fonts = Some(fonts.clone());
        if let Some(painter) = self.painter.as_mut() {
            painter.set_fonts(fonts.clone());
        }
        self.blur.set_fonts(fonts);
        self.painter_generation = None;
        self.blur_generation = None;
        self.last_bounds = None;
        if let Some(painter) = self.painter.as_mut() {
            painter.clear_cache();
        }
        self.start = None;
        self.menu_open = false;
        // Prompt 17 S5: open the audio device while the first composition
        // frame is prepared; the first play does not wait for cpal.
        if let Some(document) = self.editor.session().document() {
            host.audio_prewarm(&composition, document);
        }
        // Prompt 17 S2: bake the new document's faces now; the first paint
        // uploads whatever is ready and registers the rest.
        self.start_font_bakes();
        // Prompt 18 P1: the watcher follows the newly opened program.
        self.start_watch_worker();
        if let Some(host) = self.host() {
            self.recovery = host.recovery(&composition);
            host.begin_session(&composition);
        }
        self.last_heartbeat = Instant::now();
        self.last_snapshot = Instant::now();
        self.refresh_assets();
        self.retitle();
    }

    /// Records one committed edit as a local trace when the project allows it.
    ///
    /// Called after the undo entry is pushed, so the write never delays the
    /// commit; a failed trace write becomes a status message, never an error.
    pub(crate) fn record_trace(&mut self, command: &str) {
        let Some(host) = self.host() else {
            return;
        };
        let path = self.editor.session().path().to_path_buf();
        if path.as_os_str().is_empty() || !host.traces_enabled(&path) {
            return;
        }
        let Some((before, after)) = self.editor.last_program_change() else {
            return;
        };
        let Some(report) = self.editor.last_commit() else {
            return;
        };
        let strategy = if report.code {
            report
                .strategies
                .iter()
                .map(|strategy| strategy.name())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            "fallback".to_owned()
        };
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("program.motion")
            .to_owned();
        let diff = self.editor.last_diff();
        let frame = self.editor.frame();
        let selection = self.editor.selected_identity();
        let result = {
            let trace = crate::TraceInput {
                file: &file,
                before,
                after,
                command,
                strategy: &strategy,
                diff: &diff,
                frame,
                selection: selection.as_deref(),
            };
            host.record_trace(&path, &trace)
        };
        if let Err(message) = result {
            self.report(&message);
        }
    }

    /// Persists the project's edit-mode setting through the host.
    pub(crate) fn save_edit_mode(&mut self, overrides: bool) {
        let path = self.editor.session().path().to_path_buf();
        if path.as_os_str().is_empty() {
            return;
        }
        let Some(host) = self.host() else {
            return;
        };
        if let Err(message) = host.set_edit_mode(&path, overrides) {
            self.report(&message);
        }
    }

    /// Closes the project and shows the start screen.
    pub(crate) fn close_project(&mut self) {
        if let Some(host) = self.host() {
            host.audio_stop();
            self.editor
                .session_mut()
                .flush_overrides(Instant::now() + std::time::Duration::from_secs(1));
            host.end_session(self.editor.session().path());
        }
        self.audio_started = false;
        self.audio_aligned = false;
        self.last_scrub_audio = None;
        self.recovery = None;
        let (recents, examples) = self.host().map_or_else(
            || (Vec::new(), Vec::new()),
            |host| (host.recents(), host.examples()),
        );
        self.start = Some(StartScreen::new(recents, examples));
        self.menu_open = false;
        self.font_bakes = None;
        self.watch_worker = None;
        self.editor = Editor::blank(self.metrics());
        self.asset_generation = self.asset_generation.saturating_add(1);
        self.assets.set_entries(Vec::new(), self.asset_generation);
        self.painter_generation = None;
        self.blur_generation = None;
        self.last_bounds = None;
        if let Some(painter) = self.painter.as_mut() {
            painter.clear_cache();
        }
        self.retitle();
    }

    /// Creates a project through the host and opens it.
    pub(crate) fn create_project(&mut self, request: &NewProjectRequest) {
        let Some(host) = self.host() else {
            self.report("creating a project needs the desktop application");
            return;
        };
        match host.create_project(request) {
            Ok(root) => {
                self.open_composition(&root);
                if let Some(start) = self.start.as_mut() {
                    start.mode = Some(StartMode::Home);
                    start.focused = None;
                }
            }
            Err(message) => {
                if let Some(start) = self.start.as_mut() {
                    start.error = Some(message);
                } else {
                    self.report(&message);
                }
            }
        }
    }

    /// Saves a copy of the project under `destination` (picked when absent).
    pub(crate) fn save_as(&mut self, destination: Option<PathBuf>) {
        let Some(host) = self.host() else {
            return;
        };
        let destination = destination.or_else(|| {
            host.pick_folder(
                "Save a copy of the project in",
                self.editor.session().path().parent(),
            )
        });
        let Some(destination) = destination else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        match host.save_as(&composition, &destination) {
            Ok(copy) => {
                self.open_composition(&copy);
            }
            Err(message) => self.report(&message),
        }
    }

    /// Shows a message in the status bar (or the start screen error line).
    pub(crate) fn report(&mut self, message: &str) {
        if let Some(start) = self.start.as_mut() {
            start.error = Some(message.to_owned());
        } else {
            self.toast = Some((message.to_owned(), Instant::now()));
        }
    }

    /// Updates the native window title when it changed.
    pub(crate) fn retitle(&mut self) {
        let title = self.window_title();
        if title != self.last_title {
            self.last_title = title;
            self.title_dirty = true;
        }
    }

    // ---- start screen ------------------------------------------------------

    pub(crate) fn update_start(&mut self, ctx: &mut AppContext<'_>) {
        let Some(mut screen) = self.start.take() else {
            return;
        };
        let modifiers = super::modifiers(ctx);
        let typing = screen.focused.is_some();

        if ctx.input.just_pressed(KeyCode::Escape) {
            if screen.mode() == StartMode::New {
                screen.mode = Some(StartMode::Home);
                screen.focused = None;
                screen.error = None;
            } else {
                self.quit = true;
            }
        }
        if ctx.input.just_pressed(KeyCode::Enter) && screen.mode() == StartMode::New {
            self.start = Some(screen);
            self.handle_start_action(StartAction::Create, ctx);
            return;
        }
        if modifiers.ctrl && ctx.input.just_pressed(KeyCode::KeyN) {
            screen.mode = Some(StartMode::New);
            screen.focus(crate::FormField::Name);
        }
        if modifiers.ctrl && ctx.input.just_pressed(KeyCode::KeyO) {
            self.start = Some(screen);
            self.handle_start_action(StartAction::OpenProject, ctx);
            return;
        }
        if screen.mode() == StartMode::New && ctx.input.just_pressed(KeyCode::Tab) {
            screen.cycle_focus(!modifiers.shift);
        } else if typing {
            let shift = modifiers.shift;
            let key = [
                (KeyCode::Backspace, crate::EditKey::Backspace),
                (KeyCode::Delete, crate::EditKey::Delete),
                (KeyCode::ArrowLeft, crate::EditKey::Left),
                (KeyCode::ArrowRight, crate::EditKey::Right),
                (KeyCode::Home, crate::EditKey::Home),
                (KeyCode::End, crate::EditKey::End),
            ]
            .into_iter()
            .find(|(code, _)| ctx.input.just_pressed(*code))
            .map(|(_, key)| key);
            if let Some(key) = key {
                screen.edit_key(key, shift);
            }
            if modifiers.ctrl && ctx.input.just_pressed(KeyCode::KeyA) {
                screen.edit_key(crate::EditKey::SelectAll, false);
            }
            for ch in ctx.input.typed_chars() {
                screen.type_char(*ch);
            }
        }

        // T-GUI-0002: lay out and paint the `GUIMaker` view, routing this
        // frame's pointer input. A message changes the model, so the view is
        // painted once more with the new state before the frame is drawn.
        let scale = self.scale(ctx);
        let surface = self
            .start_ui
            .get_or_insert_with(|| Box::new(crate::gui::GuiSurface::new(crate::theme::ui_theme())));
        surface.resize(ctx.window_size, scale);
        let messages = surface.paint(&crate::start::view(&screen), ctx);
        self.start = Some(screen);
        if messages.is_empty() {
            self.retitle();
            return;
        }
        for message in messages {
            match message {
                StartMsg::Focus(field) => {
                    if let Some(screen) = self.start.as_mut() {
                        if screen.focused != Some(field) {
                            screen.focus(field);
                        }
                    }
                }
                StartMsg::Action(action) => self.handle_start_action(action, ctx),
            }
            if self.start.is_none() {
                // The action opened a project: the editor takes the window.
                self.start_ui = None;
                return;
            }
        }
        if let (Some(screen), Some(surface)) = (self.start.as_ref(), self.start_ui.as_mut()) {
            let _ = surface.paint(&crate::start::view(screen), ctx);
        }
        self.retitle();
    }

    /// Runs one start-screen action.
    pub(crate) fn handle_start_action(&mut self, action: StartAction, ctx: &mut AppContext<'_>) {
        let Some(mut screen) = self.start.take() else {
            return;
        };
        match action {
            StartAction::NewProject => {
                screen.mode = Some(StartMode::New);
                screen.error = None;
                screen.focused = Some(crate::FormField::Name);
                self.start = Some(screen);
            }
            StartAction::OpenProject => {
                self.start = Some(screen);
                if let Some(host) = self.host() {
                    if let Some(folder) = host.pick_folder("Open a Motioner project", None) {
                        self.open_composition(&folder);
                    }
                }
            }
            StartAction::Browse => {
                if let Some(host) = self.host() {
                    if let Some(folder) =
                        host.pick_folder("Choose where to create the project", None)
                    {
                        screen
                            .form
                            .location
                            .set_text(crate::project_path_text(&folder));
                    }
                }
                self.start = Some(screen);
            }
            StartAction::Create => match screen.form.request() {
                Ok(request) => {
                    self.start = Some(screen);
                    self.create_project(&request);
                }
                Err(message) => {
                    screen.error = Some(message);
                    self.start = Some(screen);
                }
            },
            StartAction::Cancel => {
                screen.mode = Some(StartMode::Home);
                screen.focused = None;
                screen.error = None;
                self.start = Some(screen);
            }
            StartAction::OpenRecent(index) => {
                let Some(entry) = screen.recents.get(index).cloned() else {
                    self.start = Some(screen);
                    return;
                };
                self.start = Some(screen);
                self.open_composition(&entry.path);
            }
            StartAction::ForgetRecent(index) => {
                if let Some(entry) = screen.recents.get(index).cloned() {
                    if let Some(host) = self.host() {
                        host.forget_recent(&entry.path);
                    }
                    screen.recents.remove(index);
                }
                self.start = Some(screen);
            }
            StartAction::OpenExample(index) => {
                let Some(entry) = screen.examples.get(index).cloned() else {
                    self.start = Some(screen);
                    return;
                };
                self.start = Some(screen);
                self.open_composition(&entry.path);
            }
            StartAction::Quit => ctx.request_exit(),
        }
    }

    /// Draws the start screen's `GUIMaker` frame.
    pub(crate) fn draw_start(&mut self, dc: &mut ferrous_engine::DrawContext<'_, '_>) {
        if let Some(surface) = self.start_ui.as_mut() {
            surface.draw(dc);
        }
    }

    // ---- assets ------------------------------------------------------------

    /// Rebuilds the asset panel from the project registry.
    pub(crate) fn refresh_assets(&mut self) {
        self.asset_generation = self.asset_generation.saturating_add(1);
        let entries = self
            .host()
            .map_or_else(Vec::new, |host| host.assets(self.editor.session().path()));
        self.assets.set_entries(entries, self.asset_generation);
    }

    /// Installs enriched asset metadata (video durations and thumbnails) when
    /// the background worker finishes. Cheap when nothing is pending.
    ///
    /// Returns whether the worker is still running, so the caller can
    /// schedule a short wake in on-demand mode.
    pub(crate) fn poll_assets(&mut self) -> bool {
        let Some(host) = self.host() else {
            return false;
        };
        let path = self.editor.session().path().to_path_buf();
        if let Some(entries) = host.poll_assets(&path) {
            self.asset_generation = self.asset_generation.saturating_add(1);
            self.assets.set_entries(entries, self.asset_generation);
        }
        host.assets_pending(&path)
    }

    /// Imports one file, or every file the picker returns when `path` is
    /// empty.
    pub(crate) fn import_assets(&mut self, path: &str) {
        let Some(host) = self.host() else {
            self.report("importing needs the desktop application");
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        let sources = if path.is_empty() {
            host.pick_files("Import media into the project")
        } else {
            vec![PathBuf::from(path)]
        };
        if sources.is_empty() {
            return;
        }
        let mut imported = 0_usize;
        let mut failure = None;
        let mut last_key = None;
        for source in sources {
            match host.import_asset(&composition, &source) {
                Ok(summary) => {
                    imported += 1;
                    last_key = Some(summary.key);
                }
                Err(message) => failure = Some(message),
            }
        }
        self.last_imported = last_key;
        if let Some(message) = failure {
            self.report(&message);
        } else if imported > 0 {
            self.toast = Some((format!("imported {imported} asset(s)"), Instant::now()));
        }
        let fonts = host.fonts(&composition);
        let mut families: Vec<String> =
            fonts.faces().map(|(family, _)| family.to_owned()).collect();
        families.sort();
        families.dedup();
        self.editor.set_font_families(families);
        self.fonts = Some(fonts);
        self.refresh_assets();
    }

    /// Removes one asset and its blob.
    pub(crate) fn remove_asset(&mut self, key: &str) {
        let Some(host) = self.host() else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        match host.remove_asset(&composition, key) {
            Ok(()) => {
                self.toast = Some((format!("removed {key}"), Instant::now()));
                self.refresh_assets();
            }
            Err(message) => self.report(&message),
        }
    }

    /// Renames one asset key.
    pub(crate) fn rename_asset(&mut self, key: &str, name: &str) {
        let Some(host) = self.host() else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        match host.rename_asset(&composition, key, name) {
            Ok(()) => self.refresh_assets(),
            Err(message) => self.report(&message),
        }
    }

    /// Appends the layer for an asset and reloads the program.
    pub(crate) fn place_asset(&mut self, key: &str, frame: Option<i64>, pos: Option<(f64, f64)>) {
        let Some(host) = self.host() else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        match host.place_asset(&composition, key, frame, pos) {
            Ok(()) => {
                self.toast = Some((format!("placed {key}"), Instant::now()));
                self.run(&Command::Reload);
                self.refresh_assets();
            }
            Err(message) => self.report(&message),
        }
    }

    /// Removes every asset no composition references.
    pub(crate) fn remove_unused_assets(&mut self) {
        let Some(host) = self.host() else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        match host.remove_unused_assets(&composition) {
            Ok(count) => {
                self.toast = Some((format!("removed {count} unused asset(s)"), Instant::now()));
                self.refresh_assets();
            }
            Err(message) => self.report(&message),
        }
    }

    /// Restores the backup offered after a crash and reloads.
    pub(crate) fn restore_backup(&mut self) {
        let Some(host) = self.host() else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        match host.restore(&composition) {
            Ok(()) => {
                self.recovery = None;
                self.toast = Some(("restored the backup".to_owned(), Instant::now()));
                self.run(&Command::Reload);
            }
            Err(message) => self.report(&message),
        }
    }

    /// Refreshes the session lock heartbeat and takes a periodic snapshot.
    pub(crate) fn tick_session(&mut self) {
        let Some(host) = self.host() else {
            return;
        };
        let composition = self.editor.session().path().to_path_buf();
        if self.editor.session().document().is_none() {
            return;
        }
        if self.last_heartbeat.elapsed() >= std::time::Duration::from_secs(30) {
            host.heartbeat(&composition);
            self.last_heartbeat = Instant::now();
        }
        if self.last_snapshot.elapsed() >= std::time::Duration::from_mins(2) {
            if let Err(message) = host.snapshot(&composition) {
                self.report(&message);
            }
            self.last_snapshot = Instant::now();
        }
    }

    /// Runs a File-menu action.
    pub(crate) fn dispatch_menu(&mut self, action: MenuAction) {
        self.menu_open = false;
        match action {
            MenuAction::New => {
                let (recents, examples) = self.host().map_or_else(
                    || (Vec::new(), Vec::new()),
                    |host| (host.recents(), host.examples()),
                );
                let mut screen = StartScreen::new(recents, examples);
                screen.mode = Some(StartMode::New);
                screen.focused = Some(crate::FormField::Name);
                self.start = Some(screen);
            }
            MenuAction::Open => {
                if let Some(host) = self.host() {
                    if let Some(folder) = host.pick_folder("Open a Motioner project", None) {
                        self.open_composition(&folder);
                    }
                }
            }
            MenuAction::Save => {
                self.run(&Command::Save);
                if let Some(host) = self.host() {
                    let composition = self.editor.session().path().to_path_buf();
                    if let Err(message) = host.save_project(&composition) {
                        self.report(&message);
                    }
                }
            }
            MenuAction::SaveAs => self.save_as(None),
            MenuAction::Import => {
                self.run(&Command::ImportAsset {
                    path: String::new(),
                });
            }
            MenuAction::Reveal => {
                if let Some(host) = self.host() {
                    host.reveal(self.editor.session().path());
                }
            }
            MenuAction::Close => {
                self.run(&Command::CloseProject);
            }
        }
    }

    /// Handles File-menu clicks before the editor's own hit testing.
    ///
    /// Returns `true` when the click was consumed by the menu.
    pub(crate) fn menu_click(&mut self, ctx: &AppContext<'_>, layout: &crate::Layout) -> bool {
        if !ctx.input.button_just_pressed(MouseButton::Left) {
            return false;
        }
        let (mx, my) = ctx.input.mouse_pos_f32();
        if layout.file_button.contains(mx, my) {
            self.menu_open = !self.menu_open;
            self.add_menu_open = false;
            self.view_menu_open = false;
            return true;
        }
        if layout.view_button.contains(mx, my) {
            self.view_menu_open = !self.view_menu_open;
            self.menu_open = false;
            self.add_menu_open = false;
            return true;
        }
        if layout.add_button().contains(mx, my) {
            self.add_menu_open = !self.add_menu_open;
            self.menu_open = false;
            self.view_menu_open = false;
            return true;
        }
        if self.view_menu_open {
            if let Some(action) = layout.view_menu_hit(mx, my) {
                self.dispatch_view(action);
                return true;
            }
        }
        if self.add_menu_open {
            if let Some(index) = layout.add_menu_hit(mx, my) {
                self.add_menu_open = false;
                if let Some(kind) = crate::AddKind::at(index) {
                    let after = self
                        .editor
                        .selected()
                        .map(|node| self.editor.node_identity(node));
                    let command = kind.command(after);
                    self.run(&command);
                }
                return true;
            }
        }
        if self.overrides_chip_clicked(layout, mx, my) {
            return true;
        }
        if self.overrides_open && self.overrides_clicked(layout, mx, my) {
            return true;
        }
        if self.code_open && layout.code_close().contains(mx, my) {
            self.code_open = false;
            return true;
        }
        if self.bake_offer {
            if layout.bake_convert().contains(mx, my) {
                self.bake_offer = false;
                self.run(&Command::Bake(Vec::new()));
                return true;
            }
            if layout.bake_dismiss().contains(mx, my) {
                self.bake_offer = false;
                return true;
            }
        }
        if !self.menu_open {
            self.add_menu_open = false;
            self.view_menu_open = false;
            return false;
        }
        if let Some(action) = layout.menu_hit(mx, my) {
            self.dispatch_menu(action);
            return true;
        }
        self.menu_open = false;
        false
    }

    /// Handles the View menu.
    pub(crate) fn dispatch_view(&mut self, action: crate::layout::ViewAction) {
        self.view_menu_open = false;
        match action {
            crate::layout::ViewAction::Code => self.code_open = !self.code_open,
            crate::layout::ViewAction::EditMode => {
                let overrides = self.editor.edit_mode() != EditMode::Overrides;
                self.run(&Command::SetEditMode { overrides });
            }
            crate::layout::ViewAction::Traces => {
                let path = self.editor.session().path().to_path_buf();
                if path.as_os_str().is_empty() {
                    return;
                }
                let Some(host) = self.host() else {
                    return;
                };
                let on = !host.traces_setting(&path);
                if let Err(message) = host.set_traces(&path, on) {
                    self.report(&message);
                }
            }
        }
    }

    /// The overrides chip toggles the pending list.
    fn overrides_chip_clicked(&mut self, layout: &crate::Layout, mx: f32, my: f32) -> bool {
        if self.editor.session().overrides().is_empty() || !layout.overrides_chip.contains(mx, my) {
            return false;
        }
        self.overrides_open = !self.overrides_open;
        true
    }

    /// Clicks inside the pending-overrides list.
    fn overrides_clicked(&mut self, layout: &crate::Layout, mx: f32, my: f32) -> bool {
        let list = layout.overrides_list();
        if !list.contains(mx, my) {
            self.overrides_open = false;
            return false;
        }
        if layout.overrides_close().contains(mx, my) {
            self.overrides_open = false;
            return true;
        }
        if layout.overrides_convert_all().contains(mx, my) {
            let ids: Vec<String> = self
                .editor
                .session()
                .overrides()
                .entries()
                .iter()
                .map(|entry| entry.id.clone())
                .collect();
            let mut ids = ids;
            ids.sort();
            ids.dedup();
            self.run(&Command::Bake(ids));
            self.overrides_open = !self.editor.session().overrides().is_empty();
            return true;
        }
        let rows = self.editor.override_rows();
        for (index, _row) in rows.iter().enumerate() {
            if layout
                .overrides_convert(layout.overrides_row(index))
                .contains(mx, my)
            {
                let entry = self
                    .editor
                    .session()
                    .overrides()
                    .entries()
                    .get(index)
                    .cloned();
                if let Some(entry) = entry {
                    match self.editor.convert_override(&entry) {
                        Ok(Ok(())) => {
                            let command =
                                format!("convert_override({:?}, {:?})", entry.id, entry.property);
                            self.record_trace(&command);
                        }
                        Ok(Err(reason)) => self.report(&reason),
                        Err(error) => self.report(&error.message),
                    }
                }
                return true;
            }
        }
        true
    }
}
