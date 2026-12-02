//! A `GUIMaker` view hosted inside the editor window (T-GUI-0002).
//!
//! The editor is one `FerrousApp`; the screens rebuilt on `GUIMaker` are views
//! inside it, not separate apps. A [`GuiSurface`] owns one `GUIMaker`
//! [`Ui`], its last [`Frame`] and the text system, and gives the app the
//! three calls a host needs:
//!
//! - [`GuiSurface::event`] translates a window event into `GUIMaker` input and
//!   says whether it can change what is drawn (so a pointer move that changes
//!   nothing asks for no frame);
//! - [`GuiSurface::paint`] lays out and paints a view and returns the messages
//!   the routed input produced;
//! - [`GuiSurface::draw`] encodes the painted display list into the engine's
//!   GUI batch.
//!
//! Keyboard input stays with the screen's model: the model owns its text
//! fields (`GUIMaker`'s `TextEditor`) and its shortcuts, exactly as `GUIMaker`'s
//! controlled `TextFieldModel` expects. The surface routes pointer, wheel,
//! modifier and focus events.

use ferrous_engine::winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use ferrous_engine::{AppContext, DrawContext};
use guimaker::geom::Size;
use guimaker::input::{InputEvent, Modifiers, PointerButton, ScrollKind};
use guimaker::view::Element;
use guimaker::{Frame, Ui};
use guimaker_ferrous::FerrousTextSystem;
use guimaker_ferrous::GuiMakerRenderer;

/// One `GUIMaker` view tree hosted by the editor window.
pub(crate) struct GuiSurface<Msg: Clone> {
    ui: Ui<Msg>,
    frame: Frame<Msg>,
    text: FerrousTextSystem,
    renderer: GuiMakerRenderer,
    viewport: Size,
    scale: f32,
    pointer: ferrous_core::glam::Vec2,
    started: std::time::Instant,
}

impl<Msg: Clone> GuiSurface<Msg> {
    /// A surface painting with `theme`.
    pub(crate) fn new(theme: guimaker::theme::Theme) -> Self {
        let mut text = FerrousTextSystem::new();
        text.set_fallback_chain(theme.font_fallbacks.clone());
        // Every dialog here sits over the editor's own chrome, which the
        // engine's backdrop blur cannot see (it reads the scene below the GUI
        // pass): paint those cards as solid surfaces.
        let mut renderer = GuiMakerRenderer::new();
        renderer.set_opaque_backdrops(true);
        Self {
            ui: Ui::new(theme),
            frame: Frame::new(),
            text,
            renderer,
            viewport: Size::ZERO,
            scale: 1.0,
            pointer: ferrous_core::glam::Vec2::ZERO,
            started: std::time::Instant::now(),
        }
    }

    /// The laid-out `GUIMaker` UI (read after [`Self::paint`]).
    pub(crate) fn ui(&self) -> &Ui<Msg> {
        &self.ui
    }

    /// Sets the window size in physical pixels and the chrome scale.
    pub(crate) fn resize(&mut self, physical: (u32, u32), scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let viewport = Size::new(physical.0 as f32 / scale, physical.1 as f32 / scale);
        if viewport != self.viewport || (scale - self.scale).abs() > f32::EPSILON {
            self.viewport = viewport;
            self.scale = scale;
            self.ui.set_viewport(viewport, scale);
        }
    }

    /// Translates one window event, pushes it, and says whether it can
    /// change the painted frame.
    ///
    /// Only pointer moves can be proved to change nothing: every event the
    /// surface does not translate (a resize, a scale change, a key the
    /// screen's model handles) asks for a frame, as the window always did.
    pub(crate) fn event(&mut self, event: &WindowEvent) -> bool {
        let Some(input) = self.translate(event) else {
            return true;
        };
        let changes = self.ui.event_can_change_paint(&input);
        self.ui.push_event(input);
        changes
    }

    fn translate(&mut self, event: &WindowEvent) -> Option<InputEvent> {
        Some(match event {
            WindowEvent::CursorMoved { position, .. } => {
                let point = self.logical(position.x, position.y);
                self.pointer = point;
                InputEvent::PointerMoved { position: point }
            }
            WindowEvent::CursorLeft { .. } => InputEvent::PointerLeft,
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => return None,
                };
                let position = self.pointer;
                match state {
                    ElementState::Pressed => InputEvent::PointerDown { position, button },
                    ElementState::Released => InputEvent::PointerUp { position, button },
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (delta, kind) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (ferrous_core::glam::Vec2::new(*x, *y), ScrollKind::Line)
                    }
                    MouseScrollDelta::PixelDelta(position) => {
                        (self.logical(position.x, position.y), ScrollKind::Pixel)
                    }
                };
                InputEvent::Wheel {
                    position: self.pointer,
                    delta,
                    kind,
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                InputEvent::Modifiers(Modifiers {
                    shift: state.shift_key(),
                    control: state.control_key(),
                    alt: state.alt_key(),
                    super_key: state.super_key(),
                })
            }
            WindowEvent::Focused(false) => InputEvent::FocusLost,
            _ => return None,
        })
    }

    fn logical(&self, x: f64, y: f64) -> ferrous_core::glam::Vec2 {
        let scale = f64::from(self.scale);
        ferrous_core::glam::Vec2::new((x / scale) as f32, (y / scale) as f32)
    }

    /// Lays out and paints `view`, routing the queued input, and returns the
    /// messages it produced. Asks the engine for the glyphs the frame shows
    /// and for the next frame while a transition runs.
    pub(crate) fn paint(&mut self, view: &Element<Msg>, ctx: &mut AppContext<'_>) -> Vec<Msg> {
        let now_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        let _ = self.ui.set_time_ms(now_ms);
        self.ui.paint(view, &mut self.frame, &mut self.text);
        for command in &self.frame.display_list.commands {
            if let guimaker::display_list::DrawCommand::Text { run, .. } = command {
                ctx.request_glyphs(&run.text);
            }
        }
        if self.ui.animating() {
            ctx.request_redraw();
        } else if let Some(next_ms) = self.ui.next_wake_ms(now_ms) {
            let delay = std::time::Duration::from_secs_f64((next_ms - now_ms).max(1.0) / 1000.0);
            ctx.redraw_at(std::time::Instant::now() + delay);
        }
        std::mem::take(&mut self.frame.messages)
    }

    /// Encodes the last painted frame into the window's GUI batch.
    pub(crate) fn draw(&mut self, dc: &mut DrawContext<'_, '_>) {
        self.draw_into(dc.gui, dc.font);
    }

    /// Encodes the last painted frame into `gui`, for a host that holds the
    /// draw context's other fields borrowed.
    #[allow(dead_code)] // reason: the start screen draws whole frames through `draw`
    pub(crate) fn draw_into(
        &mut self,
        gui: &mut ferrous_ui_render::GuiBatch,
        font: &ferrous_font::Font,
    ) {
        self.renderer.encode(
            &self.frame.display_list,
            self.viewport,
            self.scale,
            gui,
            font,
        );
    }

    /// Encodes everything except the anchored overlays (menus, popovers).
    ///
    /// A host that paints its own content between the surface's base and its
    /// overlays calls this, draws, then calls [`Self::draw_overlays`], so an
    /// open menu stays above the host's panels.
    pub(crate) fn draw_base(
        &mut self,
        gui: &mut ferrous_ui_render::GuiBatch,
        font: &ferrous_font::Font,
    ) {
        let (base, _) = self.split_overlays();
        let commands = &self.frame.display_list.commands;
        for range in base {
            self.renderer
                .encode_commands(&commands[range], self.viewport, self.scale, gui, font);
        }
    }

    /// Encodes only the anchored overlays; see [`Self::draw_base`].
    pub(crate) fn draw_overlays(
        &mut self,
        gui: &mut ferrous_ui_render::GuiBatch,
        font: &ferrous_font::Font,
    ) {
        let (_, overlays) = self.split_overlays();
        let commands = &self.frame.display_list.commands;
        for range in overlays {
            self.renderer
                .encode_commands(&commands[range], self.viewport, self.scale, gui, font);
        }
    }

    /// The command ranges outside and inside the anchored overlays' paint
    /// layers. `GUIMaker` wraps each in-window anchored overlay in a
    /// `LayerPush` / `LayerPop` pair owned by the overlay's node.
    fn split_overlays(&self) -> (Vec<std::ops::Range<usize>>, Vec<std::ops::Range<usize>>) {
        use guimaker::display_list::DrawCommand;
        let commands = &self.frame.display_list.commands;
        let tree = self.ui.tree();
        let mut base = Vec::new();
        let mut overlays = Vec::new();
        let mut start = 0;
        let mut index = 0;
        while index < commands.len() {
            let anchored = matches!(
                &commands[index],
                DrawCommand::LayerPush { node, .. }
                    if tree.node(*node).is_some_and(|node| node.style.anchor.is_some())
            );
            if !anchored {
                index += 1;
                continue;
            }
            if start < index {
                base.push(start..index);
            }
            let mut depth = 0usize;
            let mut end = index;
            while end < commands.len() {
                match &commands[end] {
                    DrawCommand::LayerPush { .. } => depth += 1,
                    DrawCommand::LayerPop { .. } => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            let end = (end + 1).min(commands.len());
            overlays.push(index..end);
            index = end;
            start = end;
        }
        if start < commands.len() {
            base.push(start..commands.len());
        }
        (base, overlays)
    }

    /// Whether `(x, y)` (physical pixels) is over one of the surface's own
    /// controls, not over an empty slot a host paints into.
    pub(crate) fn control_at(&mut self, x: f32, y: f32) -> bool {
        let point = self.logical(f64::from(x), f64::from(y));
        let generation = self.ui.hit_index().generation();
        let Some(hit) = self.ui.hit_index_mut().pick(point, generation) else {
            return false;
        };
        self.ui
            .tree()
            .node(hit)
            .is_some_and(|node| node.kind != guimaker::view::NodeKind::Canvas)
    }
}

/// Lays `view` out headless at a logical size and scale and returns the UI:
/// the lint and layout tests, and the editor's first-frame layout.
pub(crate) fn headless<Msg: Clone>(
    view: &Element<Msg>,
    theme: guimaker::theme::Theme,
    logical: (f32, f32),
    scale: f32,
) -> Ui<Msg> {
    let mut ui = Ui::new(theme);
    ui.set_viewport(Size::new(logical.0, logical.1), scale);
    let mut frame = Frame::new();
    let mut text = FerrousTextSystem::new();
    ui.paint(view, &mut frame, &mut text);
    ui
}

/// Lays `view` out headless at a logical size, clicks the centre of the first
/// node keyed `key`, and returns the messages the click produced.
#[cfg(test)]
pub(crate) fn click_key<Msg: Clone>(
    view: &Element<Msg>,
    theme: guimaker::theme::Theme,
    logical: (f32, f32),
    key: &str,
) -> Vec<Msg> {
    let ui = headless(view, theme.clone(), logical, 1.0);
    let id = ui.tree().find_key(key).expect("a node with that key");
    let rect = ui.layout().rect(id);
    let position =
        ferrous_core::glam::Vec2::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    click_at(view, theme, logical, position)
}

/// Lays `view` out headless at a logical size, clicks `position` (logical
/// pixels), and returns the messages the click produced.
#[cfg(test)]
pub(crate) fn click_at<Msg: Clone>(
    view: &Element<Msg>,
    theme: guimaker::theme::Theme,
    logical: (f32, f32),
    position: ferrous_core::glam::Vec2,
) -> Vec<Msg> {
    let mut ui = Ui::new(theme);
    ui.set_viewport(Size::new(logical.0, logical.1), 1.0);
    let mut frame = Frame::new();
    let mut text = FerrousTextSystem::new();
    ui.paint(view, &mut frame, &mut text);
    ui.push_event(InputEvent::PointerMoved { position });
    ui.push_event(InputEvent::PointerDown {
        position,
        button: PointerButton::Primary,
    });
    ui.push_event(InputEvent::PointerUp {
        position,
        button: PointerButton::Primary,
    });
    ui.paint(view, &mut frame, &mut text);
    std::mem::take(&mut frame.messages)
}
